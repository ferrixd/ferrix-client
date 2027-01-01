//! Calls through a real server, with made-up sound and pictures.

use ferrix_core::CallAct;
use ferrix_core::calls::{Frame, FromNet, Media, Mode, Source, Status, ToNet};

use super::{Client, Command, Duration, Instant, Notice, PATIENCE, Server};

const CALLS: &str = "[calls]\nenabled = true\ngroup_calls = true";

impl Client {
    fn call(&self, act: CallAct) {
        self.engine.send(Command::Call { network: self.networks[0].id, act });
    }

    fn media(&mut self) -> Ear {
        Ear(self.engine.take_media().unwrap())
    }

    fn connected(&self, others: usize) -> bool {
        self.calls.active.as_ref().is_some_and(|call| call.status == Status::Connected)
            && self.calls.participants.len() == others
            && self.calls.participants.iter().all(|other| other.connected)
    }
}

struct Ear(Media);

impl Ear {
    /// Speaks (`word`) until all `words` of others were heard from `source`.
    #[track_caller]
    fn exchange(&mut self, source: Source, word: u8, others: &mut [&mut Self], words: &[u8]) {
        let start = Instant::now();
        let mut left = words.to_vec();
        let mut step = 0;
        while !left.is_empty() {
            assert!(start.elapsed() < PATIENCE, "nothing heard of {left:?} for {word}");
            step += 1;
            let frame = |word: u8| Frame {
                source,
                data: if source.is_video() {
                    vec![0x10, 0, 0, 0x9d, 0x01, 0x2a, 64, 0, 64, 0, word]
                } else {
                    vec![0xfc, word, 1]
                },
                time: step * 1800,
            };
            for (other, word) in others.iter_mut().zip(words) {
                let _ = other.0.send.try_send(ToNet::Frame(frame(*word)));
            }
            let _ = self.0.send.try_send(ToNet::Frame(frame(word)));
            while let Ok(media) = self.0.receive.try_recv() {
                if let FromNet::Frame { frame, .. } = media
                    && frame.source == source
                {
                    left.retain(|word| !frame.data[1..].contains(word));
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Lets `a` and `b` hear each other.
#[track_caller]
fn talk(source: Source, a: &mut Ear, b: &mut Ear) {
    a.exchange(source, 101, &mut [b], &[102]);
    b.exchange(source, 102, &mut [a], &[101]);
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn two_people_call_each_other() {
    let server = Server::start(CALLS);
    let mut alice = Client::online(&server, "alice", &[]);
    let mut bob = Client::online(&server, "bob", &[]);
    let (mut a, mut b) = (alice.media(), bob.media());
    alice.until("calls", |c| c.calls.available);
    bob.until("calls", |c| c.calls.available);

    alice.call(CallAct::Place { nick: "bob".into(), video: false });
    bob.until("the ringing", |c| !c.calls.ringing.is_empty());
    assert_eq!(bob.calls.ringing[0].from, "alice");
    alice.until("that it rings there", |c| c.calls.active.as_ref().is_some_and(|call| call.rings));
    bob.call(CallAct::Accept { id: bob.calls.ringing[0].id.clone(), video: false });
    alice.until("the call", |c| c.connected(1));
    bob.until("the call", |c| c.connected(1));
    let (one, two) = (alice.calls.active.clone().unwrap(), bob.calls.active.clone().unwrap());
    assert!(one.encrypted && two.encrypted);
    assert!(one.code.is_some(), "{one:?}");
    assert_eq!(one.code, two.code);
    talk(Source::Microphone, &mut a, &mut b);

    // Pictures come later.
    alice.call(CallAct::Video(true));
    bob.call(CallAct::Screen(true));
    bob.until("the camera", |c| c.calls.participants[0].video);
    alice.until("the screen", |c| c.calls.participants[0].screen);
    b.exchange(Source::Camera, 0, &mut [&mut a], &[101]);
    a.exchange(Source::Screen, 0, &mut [&mut b], &[102]);

    bob.call(CallAct::HangUp);
    alice.until("the end", |c| c.calls.active.is_none());
    assert!(matches!(alice.notices.last(), Some(Notice::CallEnded { peer, .. }) if peer == "bob"));

    // Nobody answers, and the other one gives up.
    alice.call(CallAct::Place { nick: "bob".into(), video: true });
    bob.until("the second call", |c| !c.calls.ringing.is_empty());
    assert!(bob.calls.ringing[0].video);
    alice.call(CallAct::HangUp);
    bob.until("silence", |c| c.calls.ringing.is_empty());

    alice.call(CallAct::Place { nick: "bob".into(), video: false });
    bob.until("the third call", |c| !c.calls.ringing.is_empty());
    bob.call(CallAct::Reject { id: bob.calls.ringing[0].id.clone() });
    alice.until("the refusal", |c| c.calls.active.is_none());
    assert!(
        matches!(alice.notices.last(), Some(Notice::CallEnded { reason, .. }) if reason == "rejected"),
        "{:?}",
        alice.notices
    );
}

/// Three people in the call of a channel, one of them an operator.
fn a_channel_talks(server: &Server, mode: Mode, encrypted: bool) {
    let mut alice = Client::online(server, "alice", &["#test"]);
    let mut bob = Client::online(server, "bob", &["#test"]);
    let (mut a, mut b) = (alice.media(), bob.media());
    alice.until("calls", |c| c.calls.available);
    alice.call(CallAct::Start { channel: "#test".into(), video: false });
    alice.until("the start", |c| c.calls.active.as_ref().is_some_and(|call| !call.id.is_empty()));
    bob.until("the call of the channel", |c| !c.calls.channels.is_empty());
    bob.call(CallAct::Join { id: bob.calls.channels[0].id.clone(), video: false });
    alice.until("bob", |c| c.connected(1));
    bob.until("alice", |c| c.connected(1));
    let call = bob.calls.active.clone().unwrap();
    assert_eq!((call.mode, call.encrypted), (mode, encrypted));
    talk(Source::Microphone, &mut a, &mut b);

    // Somebody comes later.
    let mut carol = Client::new(ferrix_settings::Settings::default());
    let config = ferrix_core::NetworkConfig {
        host: "localhost".into(),
        port: server.tls,
        nick: "carol".into(),
        account: "carol".into(),
        method: super::Method::Plain,
        pin: {
            bob.until("the pin", |c| c.networks[0].config.pin.is_some());
            bob.networks[0].config.pin
        },
        ..Default::default()
    };
    carol.add_config(config, "correct horse", &["#test"]);
    let mut c = carol.media();
    carol.until("the call", |c| !c.calls.channels.is_empty());
    carol.call(CallAct::Join { id: carol.calls.channels[0].id.clone(), video: false });
    carol.until("both", |c| c.connected(2));
    alice.until("carol", |c| c.connected(2));
    bob.until("carol", |c| c.connected(2));
    c.exchange(Source::Microphone, 103, &mut [&mut a, &mut b], &[101, 102]);
    a.exchange(Source::Microphone, 101, &mut [&mut b, &mut c], &[102, 103]);

    carol.call(CallAct::Hand(true));
    alice.until("the hand", |c| c.calls.participants.iter().any(|p| p.hand && p.nick == "carol"));
    alice.call(CallAct::Moderate { action: "MUTE", nick: "bob".into() });
    bob.until("that alice muted bob", |c| c.calls.local.muted);
    alice.call(CallAct::Moderate { action: "KICK", nick: "carol".into() });
    carol.until("the end for carol", |c| c.calls.active.is_none());
    alice.until("that carol is gone", |c| c.calls.participants.len() == 1);
    alice.call(CallAct::Moderate { action: "END", nick: String::new() });
    bob.until("the end", |c| c.calls.active.is_none() && c.calls.channels.is_empty());
}

#[test]
#[ignore = "needs FERRIXD_BIN"]
fn a_channel_talks_without_a_media_server() {
    a_channel_talks(&Server::start(CALLS), Mode::Mesh, true);
}

/// Needs `LIVEKIT_BIN` too, a `livekit-server`.
#[test]
#[ignore = "needs FERRIXD_BIN"]
fn a_channel_talks_through_a_media_server() {
    let Some(binary) = std::env::var_os("LIVEKIT_BIN") else {
        eprintln!("LIVEKIT_BIN is not set: nothing tested");
        return;
    };
    let (port, tcp, udp) = (super::free_port(), super::free_port(), super::free_port());
    let secret = "a secret that is long enough for it";
    let config = format!(
        "port: {port}\nbind_addresses: ['127.0.0.1']\nrtc:\n  tcp_port: {tcp}\n  udp_port: {udp}\n  \
         use_external_ip: false\n  enable_loopback_candidate: true\nkeys:\n  key: {secret}\n"
    );
    let mut sfu = std::process::Command::new(binary)
        .args(["--config-body", &config])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() && start.elapsed() < PATIENCE {
        std::thread::sleep(Duration::from_millis(50));
    }
    let server = Server::start(&format!(
        "{CALLS}\n[calls.sfu]\nurl = \"ws://127.0.0.1:{port}\"\napi_url = \"http://127.0.0.1:{port}\"\n\
         api_key = \"key\"\napi_secret_env = \"FERRIX_TEST_SFU\""
    ));
    let done = std::panic::catch_unwind(|| a_channel_talks(&server, Mode::Server, true));
    let _ = sfu.kill();
    let _ = sfu.wait();
    done.unwrap();
}
