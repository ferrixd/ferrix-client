//! Calls that only a relay lets through.
//!
//! `TURN_BIN` names a `turnserver` (coturn). Without it there is nothing to
//! test against.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::TcpListener;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use ferrix_calls::{
    Control, Event, Frame, FromNet, Ice, IceServer, LinkState, Local, Order, SignalKind, Source, ToNet,
};
use tokio::time::{sleep, timeout};

struct Relay(Child);

impl Drop for Relay {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn relay() -> Option<(Relay, u16)> {
    let Some(binary) = std::env::var_os("TURN_BIN") else {
        eprintln!("TURN_BIN is not set: nothing tested");
        return None;
    };
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let child = Command::new(binary)
        .args(["-n", "--lt-cred-mech", "--user=ferrix:secret", "--realm=test", "--allow-loopback-peers"])
        .args(["--listening-ip=127.0.0.1", "--relay-ip=127.0.0.1", "--no-tls", "--no-dtls", "--no-cli"])
        .args([&format!("--listening-port={port}"), "--pidfile=/dev/null", "--log-file=stdout"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let relay = Relay(child);
    for _ in 0..100 {
        if tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            return Some((relay, port));
        }
        sleep(Duration::from_millis(50)).await;
    }
    panic!("the relay does not start");
}

async fn talk(port: u16, transport: &str) {
    let ice = Ice {
        servers: vec![IceServer {
            urls: vec![format!("turn:127.0.0.1:{port}?transport={transport}")],
            username: "ferrix".into(),
            credential: "secret".into(),
        }],
        policy: "relay".into(),
        max_bitrate_kbps: None,
    };
    let ((mut a, a_media), (mut b, mut b_media)) = (ferrix_calls::start(), ferrix_calls::start());
    let order = |to: &mut Control, order| to.order(order);
    for side in [&mut a, &mut b] {
        order(side, Order::Begin { ice: ice.clone(), encrypted: false });
        order(side, Order::Send(Local { audio: true, ..Local::default() }));
    }
    order(&mut a, Order::Connect { link: "b".into(), polite: false });
    order(&mut a, Order::Plain { link: "b".into() });
    let (mut answered, mut connected) = (false, 0);
    while connected < 2 {
        let (event, from_a) = tokio::select! {
            Some(event) = a.next() => (event, true),
            Some(event) = b.next() => (event, false),
        };
        match event {
            Event::Signal { kind, payload, .. } => {
                // Nobody learns an address.
                let text = payload.to_string();
                assert!(!text.contains("typ host") && !text.contains("typ srflx"), "{text}");
                if kind == SignalKind::Offer && !answered {
                    answered = true;
                    order(&mut b, Order::Answer { link: "a".into(), offer: payload });
                    order(&mut b, Order::Plain { link: "a".into() });
                } else if from_a {
                    order(&mut b, Order::Signal { link: "a".into(), payload });
                } else {
                    order(&mut a, Order::Signal { link: "b".into(), payload });
                }
            }
            Event::Link { state: LinkState::Connected, .. } => connected += 1,
            other => panic!("{other:?}"),
        }
    }
    let send = a_media.send.clone();
    tokio::spawn(async move {
        for step in 0..10_000_u64 {
            let frame = Frame { source: Source::Microphone, data: vec![0xfc, 1, 2, 3], time: step * 960 };
            let _ = send.send(ToNet::Frame(frame)).await;
            sleep(Duration::from_millis(20)).await;
        }
    });
    while !matches!(b_media.receive.recv().await, Some(FromNet::Frame { frame, .. }) if frame.data == [0xfc, 1, 2, 3])
    {
    }
}

#[tokio::test]
async fn a_relay_carries_a_call() {
    let Some((_relay, port)) = relay().await else { return };
    for transport in ["udp", "tcp"] {
        timeout(Duration::from_secs(20), talk(port, transport)).await.expect(transport);
    }
}
