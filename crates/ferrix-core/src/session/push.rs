//! Telling the server where to push messages to (`draft/webpush`).

use ferrix_irc::Message;

use super::{Phase, Session};

/// Where messages go while this device is not connected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subscription {
    /// The address at the push service.
    pub endpoint: String,
    /// The public keys, as the server wants them.
    pub keys: String,
}

#[derive(Debug, Default)]
pub(super) struct Push {
    wanted: Option<Subscription>,
    /// Addresses the server has to forget.
    gone: Vec<String>,
}

impl Session {
    /// The key with which the server signs what it pushes, if it does that
    /// for this person.
    #[must_use]
    pub fn push_key(&self) -> Option<&str> {
        let caps = &self.link.caps;
        let can = caps.has("draft/webpush") || caps.has("soju.im/webpush");
        let may = can && self.account.is_some() && self.phase == Phase::Online;
        self.link.isupport.get("VAPID").filter(|key| may && !key.is_empty())
    }

    /// Changes where the server pushes to, or ends it.
    pub fn set_push(&mut self, wanted: Option<Subscription>) {
        if self.push.wanted == wanted {
            return;
        }
        if let Some(old) = std::mem::replace(&mut self.push.wanted, wanted)
            && self.push.wanted.as_ref().is_none_or(|new| new.endpoint != old.endpoint)
        {
            self.push.gone.push(old.endpoint);
        }
        self.link.pushes = None;
        self.link.push_agreed = false;
        self.changes.network = true;
        self.sync_push();
    }

    /// Whether the server pushes to this device.
    #[must_use]
    pub fn is_pushed(&self) -> bool {
        self.link.push_agreed && self.push_key().is_some()
    }

    pub(super) fn on_push(&mut self, what: &str, endpoint: &str) {
        if what == "REGISTER" && self.link.pushes.as_deref() == Some(endpoint) {
            self.link.push_agreed = true;
            self.changes.network = true;
        }
    }

    /// Says it once in each connection: the server forgets what was not
    /// renewed for some time.
    pub(super) fn sync_push(&mut self) {
        if self.push_key().is_none() {
            return;
        }
        for endpoint in std::mem::take(&mut self.push.gone) {
            self.send(&Message::new("WEBPUSH", ["UNREGISTER".to_owned(), endpoint]));
        }
        if let Some(Subscription { endpoint, keys }) = self.push.wanted.clone()
            && self.link.pushes.as_ref() != Some(&endpoint)
        {
            self.send(&Message::new("WEBPUSH", ["REGISTER".to_owned(), endpoint.clone(), keys]));
            self.link.pushes = Some(endpoint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{online, receive, sent};
    use super::*;

    fn to(endpoint: &str) -> Option<Subscription> {
        Some(Subscription { endpoint: endpoint.into(), keys: "p256dh=a;auth=b".into() })
    }

    #[test]
    fn says_where_to_push_to_and_when_to_stop() {
        let mut session = online();
        session.set_push(to("https://push.example/1"));
        assert_eq!(session.push_key(), None);
        assert!(sent(&mut session).is_empty(), "the server cannot do it");

        receive(&mut session, &[":s CAP me NEW :draft/webpush soju.im/webpush"]);
        assert_eq!(sent(&mut session), ["CAP REQ draft/webpush"]);
        receive(&mut session, &[":s CAP me ACK :draft/webpush", ":s 005 me VAPID=key :are supported"]);
        assert!(sent(&mut session).is_empty(), "a guest gets none");
        receive(
            &mut session,
            &[":s 900 me me!u@h me :You are logged in", ":s 005 me VAPID=key :are supported"],
        );
        assert_eq!(session.push_key(), Some("key"));
        let register = |n| format!("WEBPUSH REGISTER https://push.example/{n} p256dh=a;auth=b");
        assert_eq!(sent(&mut session), [register(1)]);
        assert!(!session.is_pushed());
        receive(&mut session, &[":s WEBPUSH REGISTER https://push.example/1"]);
        assert!(session.is_pushed());
        session.set_push(to("https://push.example/1"));
        assert!(sent(&mut session).is_empty());

        session.set_push(to("https://push.example/2"));
        assert_eq!(sent(&mut session), ["WEBPUSH UNREGISTER https://push.example/1".to_owned(), register(2)]);
        session.set_push(None);
        assert_eq!(sent(&mut session), ["WEBPUSH UNREGISTER https://push.example/2"]);
    }
}
