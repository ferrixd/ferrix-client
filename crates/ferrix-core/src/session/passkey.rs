//! The passkeys of the account, and the login token that replaces them from
//! one connection to the next.

use ferrix_auth::Secret;
use ferrix_irc::{Message, format};

use super::Session;
use super::ask::{Asked, outcome};
use crate::answer::{Answer, Outcome};
use crate::passkey::{self, KeyProblem, Made};

impl Session {
    pub(super) fn has_passkeys(&self) -> bool {
        self.link.caps.value("sasl").is_some_and(passkey::offered)
    }

    pub(super) fn on_passkeys(&mut self, answer: &[Message]) {
        // Without the end, the list may be cut short.
        let whole = answer.iter().any(|m| m.command == "NOTE" && m.param(1) == "PASSKEY_END");
        let passkeys = whole.then(|| passkey::read_list(answer));
        self.link.passkeys = passkeys.iter().flatten().map(|key| key.id.clone()).collect();
        self.answer(Answer::Passkeys { passkeys });
    }

    pub(super) fn on_passkey_challenge(&mut self, name: String, pin: Secret, answer: &[Message]) {
        let note = answer.iter().find(|m| m.command == "NOTE" && m.param(1) == "PASSKEY_CHALLENGE");
        let exclude = self.link.passkeys.iter().filter_map(|id| passkey::decode(id)).collect();
        if let Some(make) = note.and_then(|note| passkey::to_make(note, exclude, pin)) {
            self.link.new_passkey = Some((name, make.client_data.clone()));
            self.changes.passkey = Some(make);
        } else if let Outcome::Refused { code, text } = outcome("ACCOUNT", answer) {
            self.passkey_refused(&code, text);
        } else {
            self.passkey_refused("NO_ANSWER", String::new());
        }
    }

    pub(super) fn passkey_refused(&mut self, code: &str, text: String) {
        let outcome = Outcome::Refused { code: code.to_owned(), text: format::to_plain(&text) };
        self.answer(Answer::Done { what: "passkey-added", outcome });
    }

    /// The device has made a passkey, or not.
    pub fn passkey_made(&mut self, result: Result<Made, KeyProblem>) {
        // The connection for which it was made may be gone.
        let Some((name, client_data)) = self.link.new_passkey.take() else {
            self.passkey_refused("NO_ANSWER", String::new());
            return;
        };
        match result {
            Ok(made) => {
                let data = passkey::attestation(&client_data, &made);
                for part in data.as_bytes().chunks(passkey::CHUNK) {
                    let part = String::from_utf8_lossy(part);
                    self.send(&Message::new("ACCOUNT", ["PASSKEY", "DATA", &part]));
                }
                let name = name.trim();
                let params = ["PASSKEY", "ADD"].into_iter().chain((!name.is_empty()).then_some(name));
                self.ask_account("passkey-added", Message::new("ACCOUNT", params), None);
            }
            Err(problem) => self.passkey_refused(problem.code, problem.text),
        }
    }

    // --- login tokens ---

    /// After the first login with a token: tokens end some time after they
    /// were made, so a new one takes the place of the old.
    pub(super) fn renew_login_once(&mut self) {
        if !self.renewed {
            self.renew_login();
        }
    }

    /// Asks for another login token, if this device uses one.
    pub(super) fn renew_login(&mut self) {
        let password = self.identity.credentials.as_ref().map(|it| it.password.clone());
        if let Some(old) = password.filter(passkey::is_token) {
            self.ask(Asked::LoginToken(old), Message::new("ACCOUNT", ["LOGINTOKEN"]));
        }
    }

    pub(super) fn on_login_token(&mut self, old: &Secret, answer: &[Message]) {
        let Some(token) = passkey::token(answer) else { return };
        self.renewed = true;
        // By now the person may have set a password.
        if self.identity.credentials.as_ref().is_some_and(|it| it.password.expose() == old.expose()) {
            self.changes.password = Some(token);
            self.ask(Asked::Nothing, Message::new("ACCOUNT", ["LOGINTOKEN", "REVOKE", old.expose()]));
        }
    }
}
