//! Calls: what a session has to do with them.

use ferrix_calls::{Output, Privacy, View};
use ferrix_irc::Message;

use super::{Changes, Notice, Phase, Session};

pub(super) const CAP: &str = "ferrix.chat/calls";

/// What the person does with a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallAct {
    /// Calls somebody.
    Place {
        nick: String,
        video: bool,
    },
    /// Takes a call that rings.
    Accept {
        id: String,
        video: bool,
    },
    Reject {
        id: String,
    },
    /// Starts a call in a channel.
    Start {
        channel: String,
        video: bool,
    },
    /// Joins a call by its id.
    Join {
        id: String,
        video: bool,
    },
    HangUp,
    Audio(bool),
    Video(bool),
    Screen(bool),
    Hand(bool),
    Invite {
        nick: String,
    },
    /// `MUTE`, `UNMUTE`, `KICK` or `BAN` for somebody, or `END`.
    Moderate {
        action: &'static str,
        nick: String,
    },
    /// This device is in another network now.
    Restart,
}

impl CallAct {
    /// Whether this starts a call, so that any other has to end.
    #[must_use]
    pub const fn begins(&self) -> bool {
        matches!(self, Self::Place { .. } | Self::Accept { .. } | Self::Start { .. } | Self::Join { .. })
    }
}

impl Session {
    /// Does something with a call.
    pub fn call(&mut self, act: CallAct) {
        let calls = &mut self.calls;
        match act {
            CallAct::Place { nick, video } => calls.place(&nick, video),
            CallAct::Accept { id, video } => calls.accept(&id, video),
            CallAct::Reject { id } => calls.reject(&id),
            CallAct::Start { channel, video } => calls.start(&channel, video),
            CallAct::Join { id, video } => calls.join(&id, video),
            CallAct::HangUp => calls.hang_up("hangup"),
            CallAct::Audio(on) => calls.set_audio(on),
            CallAct::Video(on) => calls.set_video(on),
            CallAct::Screen(on) => calls.set_screen(on),
            CallAct::Hand(up) => calls.set_hand(up),
            CallAct::Invite { nick } => calls.invite(&nick),
            CallAct::Moderate { action, nick } => calls.moderate(action, &nick),
            CallAct::Restart => calls.restart(),
        }
        self.changes.calls = true;
    }

    /// Says what came from the transport.
    pub fn call_event(&mut self, event: ferrix_calls::Event) {
        self.calls.event(event);
        self.changes.calls = true;
    }

    /// Whether a call goes on in another network.
    pub const fn set_busy(&mut self, busy: bool) {
        self.calls.busy = busy;
    }

    #[must_use]
    pub const fn in_call(&self) -> bool {
        self.calls.is_active()
    }

    #[must_use]
    pub fn calls(&self) -> View {
        self.calls.view()
    }

    /// Takes over the settings for calls.
    pub(super) fn set_call_options(&mut self, privacy: Privacy, prefer_encrypted: bool) {
        self.calls.prefer_encrypted = prefer_encrypted;
        if self.calls.view().privacy != privacy {
            self.calls.set_privacy(privacy);
        }
    }

    /// The server has calls, or not any more.
    pub(super) fn check_calls(&mut self) {
        let available = self.phase == Phase::Online && self.link.caps.has(CAP);
        if available != self.link.calls {
            self.link.calls = available;
            self.calls.set_names(&self.nick, self.link.isupport.casemapping());
            self.calls.connected(available);
            self.changes.calls = true;
        }
    }

    /// Lets the calls read a line. Returns whether nobody else needs it.
    pub(super) fn call_line(&mut self, message: &Message) -> bool {
        match message.command.as_str() {
            "TAGMSG" | "CALL" | "JOIN" | "PART" | "KICK" | "NICK" | "FAIL" | "401" if self.link.calls => {}
            _ => return message.command == "CALL",
        }
        self.calls.set_names(&self.nick, self.link.isupport.casemapping());
        self.changes.calls = true;
        if message.command == "401" {
            return self.calls.nobody(message.param(1));
        }
        if message.command == "FAIL" {
            return self.calls.refused(message);
        }
        let (ignored, mapping) = (&self.ignored, self.link.isupport.casemapping());
        let account = message.tag("account");
        self.calls.line(message, |nick| ignored.has(mapping, nick, account));
        message.command == "CALL"
    }

    /// Passes on what the calls have to say.
    pub(super) fn drain_calls(&mut self, changes: &mut Changes) {
        for output in self.calls.take_output() {
            match output {
                Output::Send(message) => self.send(&message),
                Output::Order(order) => changes.orders.push(order),
                Output::Ended { peer, reason } => {
                    changes.notices.push(Notice::CallEnded { peer, reason });
                }
                Output::Problem(code) => changes.notices.push(Notice::Call { code }),
            }
        }
    }
}

/// The names a setting has.
pub(super) const fn privacy(callers: ferrix_settings::Callers) -> Privacy {
    use ferrix_settings::Callers;
    match callers {
        Callers::All => Privacy::All,
        Callers::Accounts => Privacy::Accounts,
        Callers::Channels => Privacy::Channels,
        Callers::Nobody => Privacy::Nobody,
    }
}
