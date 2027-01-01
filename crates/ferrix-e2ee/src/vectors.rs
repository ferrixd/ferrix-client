//! The test vectors that ferrixd publishes for other clients.

#![allow(clippy::unwrap_used, clippy::panic)]

use serde_json::Value;

use crate::identity::{
    AccountKey, Credential, approval_code, approval_mac, code_matches, decode, encode, read_code,
    safety_number,
};
use crate::mls;
use crate::wire::{Content, MESSAGE_TAG, decode_letter, from_tag_value};

fn vectors() -> Value {
    serde_json::from_str(include_str!("../tests/message-encryption-vectors.json")).unwrap()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

#[test]
fn identities_hold() {
    let v = vectors();
    assert_eq!(v["tag"], MESSAGE_TAG);
    for it in v["credentials"].as_array().unwrap() {
        let credential: Credential = serde_json::from_value(it["credential"].clone()).unwrap();
        let owner = &v["accounts"][&credential.account];
        let key = AccountKey::from_secret(text(&owner["secret"])).unwrap();
        assert_eq!(owner["public"], key.public);
        let device_key = decode(text(&it["device_key"])).unwrap();
        let cert = key.certify(&credential.account, &credential.device, &device_key).unwrap();
        assert_eq!(cert, credential.cert);
        assert_eq!(encode(&credential.encode()), text(&it["identity"]));
        assert_eq!(Credential::read(&credential.encode(), &device_key), Some(credential.clone()));
        let other = Credential { account: "mallory".into(), ..credential };
        assert_eq!(Credential::read(&other.encode(), &device_key), None);
    }
    let public = |name: &str| text(&v["accounts"][name]["public"]).to_owned();
    let number = safety_number(("bob", &public("bob")), ("alice", &public("alice")));
    assert_eq!(number.as_deref(), v["safety_number"].as_str());
}

#[test]
fn approvals_hold() {
    let v = &vectors()["approval"];
    let device_key = text(&v["device_key"]);
    let code = approval_code(device_key, &decode(text(&v["secret"])).unwrap());
    assert_eq!(v["code"], code);
    assert!(code_matches(&code, device_key));
    assert!(!code_matches(&code.replacen('2', "3", 1), device_key));
    assert_eq!(read_code(&code.to_lowercase().replace(' ', "-").replace('0', "o")), code);
    assert_eq!(v["mac"], approval_mac(&code, text(&v["account_key"]), device_key));
}

#[test]
fn a_letter_and_messages_of_the_web_client_are_read() {
    let v = &vectors()["session"];
    let letter = decode_letter(text(&v["letter"])).unwrap();
    assert!(letter.message.is_none());
    let reference = text(&v["key_package_ref"]);
    assert_eq!(mls::addressees(&letter.welcome), [reference]);
    let (secret, key) = mls::foreign_secret(&decode(text(&v["private_keys"])).unwrap());
    let joined = mls::join(&letter.welcome, &secret, reference, &key).unwrap();
    assert_eq!(v["group"], joined.group);
    assert_eq!(v["from"], format!("{}/{}", joined.sender.account, joined.sender.device));
    let mut state = joined.state;
    for it in v["messages"].as_array().unwrap() {
        let message = from_tag_value(text(&it["tag"])).unwrap();
        assert_eq!(mls::group_of(&message).as_deref(), v["group"].as_str());
        let (next, plain) = mls::open(&state, &message).unwrap();
        state = next;
        assert_eq!(encode(&plain), text(&it["plaintext"]));
        let content = Content::decode(&plain).unwrap();
        assert_eq!(serde_json::to_value(&content).unwrap(), it["content"]);
        assert_eq!(content.encode(), *plain);
        assert!(mls::open(&state, &message).is_err(), "a key opens once");
    }
}
