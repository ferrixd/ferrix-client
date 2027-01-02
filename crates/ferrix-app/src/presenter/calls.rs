//! Calls: what the interface sees of them, and what it does with them.

use std::collections::{BTreeMap, BTreeSet};

use ferrix_audio::{Gate, Ringing};
use ferrix_core::calls::{Level, Policy, Status, View};
use ferrix_core::{BufferKind, CallAct, Command};
use ferrix_irc::format;
use ferrix_settings::Talk;
use serde_json::{Value, json};

use super::render::name_color;
use super::{Part, Presenter, Screen};
use crate::held::Held;
use crate::request::{Call, Id, Look};
use crate::studio::{Devices, Event, ME, Scene};

/// All calls, and what this person does for them.
#[derive(Default)]
pub(super) struct Calls {
    pub(super) views: Vec<(i64, View)>,
    speaking: BTreeSet<String>,
    /// What is shown of the screen, and whether with the sound.
    screen: Option<(String, bool)>,
    /// Somebody holds the key to talk.
    talking: bool,
    /// The desktop listens for that key.
    held: Option<Held>,
    volumes: BTreeMap<String, f32>,
    /// Whose shared sound is not wanted.
    hushed: BTreeSet<String>,
    /// The look before a call.
    look: Option<Look>,
    /// The call of a channel, and whether this person moderates there. This is
    /// only known while the channel is open.
    moderates: Option<(i64, String, bool)>,
}

#[cfg(test)]
impl Calls {
    pub(super) fn shares(&self) -> bool {
        self.screen.is_some()
    }
}

const fn level(level: Level) -> u8 {
    match level {
        Level::Member => 0,
        Level::Voice => 1,
        Level::Op => 2,
    }
}

impl<S: Screen> Presenter<S> {
    fn active(&self) -> Option<(i64, &View)> {
        let found = self.calls.views.iter().find(|(_, view)| view.active.is_some());
        found.map(|(network, view)| (*network, view))
    }

    pub(super) fn call(&mut self, network: i64, call: Call) {
        let (act, silent) = match call {
            Call::Hush { sid, on } => {
                if on {
                    self.calls.hushed.insert(sid);
                } else {
                    self.calls.hushed.remove(&sid);
                }
                self.set_scene();
                return;
            }
            Call::Talk { on } => {
                self.calls.talking = on;
                self.set_scene();
                return;
            }
            Call::Volume { sid, volume } => {
                self.calls.volumes.insert(sid, f32::from(volume.min(200)) / 100.0);
                self.set_scene();
                return;
            }
            Call::Place { nick, video, audio } => (CallAct::Place { nick, video }, !audio),
            Call::Accept { id, video, audio } => (CallAct::Accept { id, video }, !audio),
            Call::Start { channel, video, audio, encrypted } => {
                if encrypted != self.settings.calls.encrypted {
                    let mut settings = self.settings.clone();
                    settings.calls.encrypted = encrypted;
                    self.change_settings(settings);
                }
                (CallAct::Start { channel, video }, !audio)
            }
            Call::Join { id, video, audio } => (CallAct::Join { id, video }, !audio),
            Call::Reject { id } => (CallAct::Reject { id }, false),
            Call::HangUp => (CallAct::HangUp, false),
            Call::Audio { on } => (CallAct::Audio(on), false),
            Call::Video { on } => (CallAct::Video(on), false),
            Call::Hand { up } => (CallAct::Hand(up), false),
            Call::Invite { nick } => (CallAct::Invite { nick }, false),
            Call::Mute { nick, on } => {
                (CallAct::Moderate { action: if on { "MUTE" } else { "UNMUTE" }, nick }, false)
            }
            Call::Remove { nick, ban } => {
                (CallAct::Moderate { action: if ban { "BAN" } else { "KICK" }, nick }, false)
            }
            Call::End => (CallAct::Moderate { action: "END", nick: String::new() }, false),
            Call::Screen { surface, sound } => {
                let on = surface.is_some();
                self.calls.screen = surface.map(|id| (id, sound));
                (CallAct::Screen(on), false)
            }
        };
        if act.begins() {
            self.calls.look = None;
            self.calls.screen = None;
            self.calls.hushed.clear();
            self.calls.volumes.clear();
            self.calls.talking = false;
        }
        self.send(Command::Call { network, act });
        if silent {
            self.send(Command::Call { network, act: CallAct::Audio(false) });
        }
        self.set_scene();
    }

    pub(super) fn look(&mut self, look: Option<Look>) {
        self.calls.look = look;
        self.set_scene();
    }

    pub(super) fn calls_changed(&mut self, views: Vec<(i64, View)>) {
        self.calls.views = views;
        if self.active().is_none_or(|(_, view)| !view.local.screen) {
            // (Otherwise the next call would show it.)
            self.calls.screen = None;
        }
        self.set_scene();
        self.show_calls();
    }

    /// Opens and closes devices.
    pub(super) fn set_scene(&mut self) {
        if self.studio.is_none() {
            return;
        }
        let settings = self.settings.calls.clone();
        let devices = Devices {
            microphone: settings.microphone.clone(),
            speaker: settings.speaker.clone(),
            camera: settings.camera.clone(),
        };
        let volume = f32::from(settings.volume) / 100.0;
        let mut scene = Scene { devices, volume, ..Scene::default() };
        if let Some((_, view)) = self.active() {
            scene.on = true;
            scene.live = true;
            scene.microphone = view.local.audio && !view.local.muted;
            scene.gate = match settings.talk {
                Talk::Always => Gate::Open,
                Talk::Voice => Gate::Voice(f32::from(settings.sensitivity) / 100.0),
                Talk::Key if self.calls.talking => Gate::Open,
                Talk::Key => Gate::Closed,
            };
            scene.volumes.clone_from(&self.calls.volumes);
            scene.camera = view.local.video;
            if let (true, Some((id, sound))) = (view.local.screen, &self.calls.screen) {
                scene.screen = Some(id.clone());
                scene.sound = *sound;
            }
            let pictures = view.participants.iter().flat_map(|it| {
                let camera = it.video.then(|| (it.sid.clone(), false));
                camera.into_iter().chain(it.screen.then(|| (it.sid.clone(), true)))
            });
            scene.pictures = pictures.collect();
            scene.hushed.clone_from(&self.calls.hushed);
            let waits = view.active.as_ref().is_some_and(|it| it.status == Status::Outgoing && it.rings);
            scene.ringing = waits.then_some(Ringing::There);
        } else if let Some(look) = self.calls.look {
            scene.on = look.audio;
            scene.microphone = look.audio;
            scene.camera = look.video;
        }
        let caller = self.calls.views.iter().flat_map(|(_, view)| &view.ringing).next();
        let caller = caller.map(|it| {
            (format::clean(&it.from), it.channel.as_deref().map(format::clean).unwrap_or_default())
        });
        // Before the phone asks whether Ferrix may listen: that waits for the person.
        self.tell_ringing(caller);
        if !scene.microphone {
            self.microphone_off();
        } else if !self.may_listen() {
            scene.microphone = false;
        }
        let active = self
            .active()
            .and_then(|(_, view)| Some((format::clean(&view.active.as_ref()?.peer), view.local.video)));
        self.tell_call(active);
        let rings = self.calls.views.iter().any(|(_, view)| !view.ringing.is_empty());
        // Not in the middle of another call.
        if rings && self.active().is_none() && settings.ring {
            scene.ringing = Some(Ringing::Here);
        }
        if !scene.live || settings.talk != Talk::Key {
            self.calls.held = None;
        } else if self.calls.held.is_none() {
            let found = self.found.clone();
            self.calls.held = Some(Held::start("Talk in a call".into(), move |on| {
                let _ = found.send(json!({ "what": "talk", "on": on }));
            }));
        }
        if let Some(studio) = &mut self.studio {
            studio.set(scene);
        }
    }

    pub(super) fn studio_event(&mut self, event: Event) {
        match event {
            Event::Speaking(who) => {
                self.calls.speaking = who;
                self.show_calls();
            }
            Event::Level(level) => {
                self.screen.event(json!({ "what": "level", "level": level }).to_string());
            }
            Event::Trouble { device, why } => {
                let active = self.active().map(|(network, _)| network);
                let act = match device {
                    "camera" => Some(CallAct::Video(false)),
                    "screen" => {
                        self.calls.screen = None;
                        Some(CallAct::Screen(false))
                    }
                    _ => None,
                };
                if let (Some(network), Some(act)) = (active, act) {
                    self.send(Command::Call { network, act });
                }
                let event = json!({ "what": "device-trouble", "device": device, "detail": why });
                self.screen.event(event.to_string());
                self.set_scene();
            }
        }
    }

    /// The conversation of this name.
    fn place_of(&self, network: i64, name: &str) -> Option<String> {
        let mut buffers = self.buffers.iter();
        buffers.find(|b| b.id.network == network && self.mapping.eq(&b.name, name)).map(|b| Id::text(&b.id))
    }

    fn moderates(&mut self, network: i64, channel: &str, wanted: Level) -> bool {
        let open = self.buffers.iter().find(|b| {
            Some(&b.id) == self.open.as_ref()
                && b.id.network == network
                && b.kind == BufferKind::Channel
                && self.mapping.eq(&b.name, channel)
        });
        let nick = self.networks.iter().find(|it| it.id == network).map(|it| it.nick.clone());
        if let (Some(_), Some(nick)) = (open, nick)
            && let Some(me) = self.members.iter().find(|m| self.mapping.eq(&m.nick, &nick))
        {
            let have = if me.prefixes.contains(['~', '&', '@']) {
                2
            } else {
                // Half operators are below operators.
                u8::from(me.prefixes.contains(['%', '+']))
            };
            self.calls.moderates = Some((network, channel.to_owned(), have >= level(wanted)));
        }
        let known = self.calls.moderates.as_ref();
        known.is_some_and(|(at, name, moderates)| *at == network && name == channel && *moderates)
    }

    pub(super) fn show_calls(&mut self) {
        let active =
            self.active().and_then(|(network, view)| Some((network, view.active.clone()?, view.clone())));
        let active = active.map(|(network, active, view)| {
            let moderator = active.group && self.moderates(network, &active.peer, view.info.moderate_level);
            let people = view.participants.iter().map(|it| {
                json!({
                    "sid": it.sid, "nick": format::clean(&it.nick), "color": name_color(&it.nick), "audio": it.audio, "video": it.video,
                    "screen": it.screen, "muted": it.muted, "connected": it.connected, "hand": it.hand,
                    "speaking": self.calls.speaking.contains(&it.sid),
                })
            });
            json!({
                "network": network,
                "id": active.id,
                "peer": format::clean(&active.peer),
                "buffer": self.place_of(network, &active.peer),
                "group": active.group,
                "mode": match active.mode {
                    ferrix_core::calls::Mode::Direct => "direct",
                    ferrix_core::calls::Mode::Mesh => "mesh",
                    ferrix_core::calls::Mode::Server => "server",
                },
                "status": match active.status {
                    Status::Outgoing => "outgoing",
                    Status::Connecting => "connecting",
                    Status::Connected => "connected",
                    Status::Reconnecting => "reconnecting",
                },
                "rings": active.rings,
                "since": active.since,
                "encrypted": active.encrypted,
                "code": active.code,
                "participants": people.collect::<Vec<_>>(),
                "audio": view.local.audio,
                "video": view.local.video,
                "screen": view.local.screen,
                "muted": view.local.muted,
                "hand": view.local.hand,
                "speaking": self.calls.speaking.contains(ME),
                "nick": self.networks.iter().find(|it| it.id == network).map(|it| it.nick.as_str()),
                "screenShare": view.info.screen_share,
                "moderator": moderator,
            })
        });
        let mut ringing = Vec::new();
        let mut networks = serde_json::Map::new();
        for (network, view) in &self.calls.views {
            let name = self.networks.iter().find(|it| it.id == *network).map_or("", |it| it.name.as_str());
            ringing.extend(view.ringing.iter().map(|it| {
                json!({
                    "network": network, "networkName": name, "id": it.id, "from": format::clean(&it.from), "color": name_color(&it.from),
                    "channel": it.channel.as_deref().map(format::clean), "buffer": self.place_of(*network, it.channel.as_deref().unwrap_or(&it.from)), "video": it.video,
                })
            }));
            if !view.available {
                continue;
            }
            let channels = view.channels.iter().map(|it| {
                let buffer = self.buffers.iter().find(|b| {
                    b.id.network == *network && b.kind == BufferKind::Channel && self.mapping.eq(&b.name, &it.channel)
                });
                json!({
                    "id": it.id, "buffer": buffer.map(|b| Id::text(&b.id)), "channel": format::clean(&it.channel),
                    "video": it.video, "count": it.count, "by": format::clean(&it.by),
                })
            });
            networks.insert(
                network.to_string(),
                json!({
                    "group": view.info.group,
                    "encryption": match view.info.policy {
                        Policy::Off => "off",
                        Policy::Optional => "optional",
                        Policy::Required => "required",
                    },
                    "channels": channels.collect::<Vec<_>>(),
                }),
            );
        }
        let value: Value = json!({ "active": active, "ringing": ringing, "networks": networks });
        self.show_part(Part::Calls, &value);
    }

    /// Looks for devices, which can take a moment.
    pub(super) fn list_devices(&self) {
        let found = self.found.clone();
        std::thread::spawn(move || {
            let sound = ferrix_audio::Devices::list();
            let event = json!({
                "what": "devices", "microphones": sound.microphones, "speakers": sound.speakers,
                "cameras": ferrix_video::cameras(),
            });
            let _ = found.send(event);
        });
    }

    /// Looks for screens and windows to share.
    pub(super) fn list_surfaces(&self) {
        let (found, show) = (self.found.clone(), self.screen.pictures());
        std::thread::spawn(move || {
            let surfaces = ferrix_video::surfaces().into_iter().map(|surface| {
                let picture = surface.picture.is_some();
                show(format!("surface/{}", surface.id), surface.picture);
                json!({
                    "id": surface.id, "name": format::clean(&surface.name), "window": surface.window,
                    "picture": picture,
                })
            });
            let surfaces: Vec<_> = surfaces.collect();
            let _ = found.send(json!({ "what": "surfaces", "surfaces": surfaces }));
        });
    }
}
