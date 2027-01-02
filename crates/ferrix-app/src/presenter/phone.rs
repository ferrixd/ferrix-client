//! What only a phone needs: pushes, going on without a window, questions
//! before the microphone is used, and files for other apps.

use std::collections::BTreeMap;

use ferrix_core::{BufferId, Command, Subscription};
use ferrix_push::Shelf;
use serde_json::{Value, json};

use super::{Presenter, Screen, Stage};
use crate::request::Id;

/// What the phone was told last.
#[derive(Default)]
pub(super) struct Phone {
    /// The key of each server that the push service knows.
    registered: BTreeMap<i64, String>,
    stays: bool,
    call: Option<(bool, bool)>,
    rings: Option<String>,
    /// What the person said about the microphone, until it is wanted anew.
    microphone: Option<bool>,
    /// A conversation to open as soon as it is there.
    wanted: Option<BufferId>,
    /// The one that the core was asked for last, until it has answered.
    opening: Option<BufferId>,
}

#[cfg(test)]
impl Phone {
    pub(super) fn wants(&self, id: &BufferId) -> bool {
        self.wanted.as_ref() == Some(id)
    }
}

/// Not every system is a phone that answers.
const PHONE: bool = cfg!(any(target_os = "android", test));

impl<S: Screen> Presenter<S> {
    /// Opens a conversation, also if the database is not open yet.
    /// Whether it is there already.
    pub(super) fn open_soon(&mut self, id: BufferId) -> bool {
        let there = self.stage == Stage::Ready && self.has(&id);
        if there {
            self.phone.wanted = None;
            self.phone.opening = Some(id.clone());
            self.send(Command::Open(Some(id)));
        } else {
            self.phone.wanted = Some(id);
        }
        there
    }

    /// Opens what was asked for, if it is there now. Whether something is
    /// about to open.
    pub(super) fn open_wanted(&mut self) -> bool {
        self.phone.wanted.take().is_some_and(|id| self.open_soon(id))
            || self.phone.opening.as_ref().is_some_and(|id| self.has(id))
    }

    pub(super) fn opened(&mut self) {
        self.phone.opening = None;
    }

    fn has(&self, id: &BufferId) -> bool {
        self.buffers.iter().any(|b| b.id == *id)
    }

    /// The person sees the open conversation: its notification can go.
    pub(super) fn seen(&self) {
        if let Some(open) = self.open.as_ref().filter(|_| PHONE) {
            self.screen.system("seen", &json!({ "id": Id::text(open) }));
        }
    }

    /// Brings the phone in line with the settings and networks.
    pub(super) fn set_phone(&mut self) {
        if !PHONE || self.stage != Stage::Ready {
            return;
        }
        let stays = self.now.mobile.stay_connected && !self.networks.is_empty();
        if stays != self.phone.stays {
            self.phone.stays = stays;
            self.screen.system("stay", &json!({ "on": stays }));
        }
        if let Err(error) = self.set_pushes() {
            tracing::warn!("pushes: {error}");
        }
    }

    fn set_pushes(&mut self) -> std::io::Result<()> {
        let dir = self.paths.data.clone();
        let on = self.now.mobile.push;
        let mut shelf = Shelf::load(&dir);
        let mut changed = false;
        let gone: Vec<i64> =
            shelf.networks().filter(|id| !on || !self.networks.iter().any(|n| n.id == *id)).collect();
        for network in gone {
            self.send(Command::Push { network, to: None });
            self.screen.system("push-unregister", &json!({ "network": network }));
            self.phone.registered.remove(&network);
            shelf.remove(network);
            changed = true;
        }
        let show = self.now.general.notifications == ferrix_settings::Notifications::Text;
        if on && shelf.show != show {
            shelf.show = show;
            changed = true;
        }
        let mut register = Vec::new();
        for network in self.networks.iter().filter(|_| on) {
            // Nobody knows the key before the server has said it.
            let Some(key) = &network.push_key else { continue };
            if self.phone.registered.get(&network.id) == Some(key) {
                continue;
            }
            shelf.begin(network.id, &network.name, key).map_err(std::io::Error::other)?;
            changed = true;
            register.push((network.id, key.clone()));
        }
        // The receiver of Java needs the keys before the service answers.
        if changed {
            shelf.save(&dir)?;
        }
        for (network, key) in register {
            let asked = self.screen.system("push-register", &json!({ "network": network, "key": key }));
            if asked.as_deref() == Some("yes") {
                self.phone.registered.insert(network, key);
            }
            self.endpoint_changed(network);
        }
        Ok(())
    }

    /// Another push service was chosen: all begin anew.
    pub(super) fn push_anew(&mut self) {
        self.phone.registered.clear();
        self.set_phone();
    }

    /// Tells the server where the push service takes messages.
    pub(super) fn endpoint_changed(&self, network: i64) {
        let shelf = Shelf::load(&self.paths.data);
        let to = shelf.get(network).and_then(|entry| {
            Some(Subscription { endpoint: entry.endpoint.clone()?, keys: entry.keys.public().ok()? })
        });
        self.send(Command::Push { network, to });
    }

    /// A call goes on without a window, and with the headset.
    pub(super) fn tell_call(&mut self, active: Option<(String, bool)>) {
        if !PHONE {
            return;
        }
        let call = (active.is_some(), active.as_ref().is_some_and(|(_, video)| *video));
        if self.phone.call.unwrap_or_default() != call {
            self.phone.call = Some(call);
            let peer = active.map(|(peer, _)| peer);
            self.screen.system("call", &json!({ "on": call.0, "video": call.1, "peer": peer }));
        }
    }

    /// Lets the phone ring, or stops that.
    pub(super) fn tell_ringing(&mut self, caller: Option<(String, String)>) {
        if !PHONE {
            return;
        }
        let rings = caller.as_ref().map(|(who, _)| who.clone());
        if self.phone.rings != rings {
            self.phone.rings = rings;
            let (title, body) = caller.unwrap_or_default();
            let on = self.phone.rings.is_some();
            self.screen.system("ringing", &json!({ "on": on, "title": title, "body": body }));
        }
    }

    /// Whether Ferrix may use the microphone. Asks the person once each time
    /// it is wanted.
    pub(super) fn may_listen(&mut self) -> bool {
        if !PHONE {
            return true;
        }
        if let Some(known) = self.phone.microphone {
            return known;
        }
        let may = self.screen.system("may-listen", &json!({})).as_deref() == Some("yes");
        self.phone.microphone = Some(may);
        if !may {
            let event = json!({ "what": "device-trouble", "device": "microphone", "detail": "" });
            self.screen.event(event.to_string());
        }
        may
    }

    pub(super) const fn microphone_off(&mut self) {
        self.phone.microphone = None;
    }

    /// Moves a file that was written to where other apps find it. `event` is
    /// what the interface gets to know about it.
    pub(super) fn give(&self, mut event: Value) -> Value {
        let path = event["path"].as_str().filter(|_| PHONE && event["folder"].is_string());
        let Some(path) = path else { return event };
        if let Some(address) = self.screen.system("give", &json!({ "path": path })) {
            let name = std::path::Path::new(path).file_name().unwrap_or_default().to_string_lossy();
            event["path"] = json!(format!("Downloads/Ferrix/{name}"));
            event["folder"] = json!(address);
        }
        event
    }
}
