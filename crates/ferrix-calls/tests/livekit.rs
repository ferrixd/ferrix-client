//! Calls through a real media server.
//!
//! `LIVEKIT_BIN` names a `livekit-server`. Without it there is nothing to test
//! against.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::net::{TcpListener, UdpSocket};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use aws_lc_rs::hmac;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ferrix_calls::{Event, Frame, FromNet, Ice, LinkState, Local, Media, Order, Source, ToNet};
use tokio::time::{sleep, timeout};
use zeroize::Zeroizing;

const SECRET: &str = "a secret that is long enough for it";

struct Server {
    child: Child,
    port: u16,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

async fn server() -> Option<Server> {
    let Some(binary) = std::env::var_os("LIVEKIT_BIN") else {
        eprintln!("LIVEKIT_BIN is not set: nothing tested");
        return None;
    };
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let tcp = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let udp = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let config = format!(
        "port: {port}\nbind_addresses: ['127.0.0.1']\nrtc:\n  tcp_port: {tcp}\n  udp_port: {udp}\n  \
         use_external_ip: false\n  enable_loopback_candidate: true\nkeys:\n  key: {SECRET}\n"
    );
    let child = Command::new(binary)
        .args(["--config-body", &config])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let server = Server { child, port };
    for _ in 0..100 {
        if tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            return Some(server);
        }
        sleep(Duration::from_millis(100)).await;
    }
    panic!("the media server does not start");
}

fn token(who: &str) -> String {
    let claims = format!(
        r#"{{"iss":"key","sub":"{who}","nbf":0,"exp":99999999999,"video":{{"room":"r","roomJoin":true}}}}"#
    );
    let body = format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(r#"{"alg":"HS256","typ":"JWT"}"#),
        URL_SAFE_NO_PAD.encode(claims)
    );
    let key = hmac::Key::new(hmac::HMAC_SHA256, SECRET.as_bytes());
    format!("{body}.{}", URL_SAFE_NO_PAD.encode(hmac::sign(&key, body.as_bytes())))
}

fn vp8() -> Vec<u8> {
    let mut data = vec![0x10, 0, 0, 0x9d, 0x01, 0x2a, 64, 0, 64, 0];
    data.resize(4000, 7);
    data
}

async fn expect(media: &mut Media, who: &str, source: Source) -> Frame {
    let wait = async {
        loop {
            if let Some(FromNet::Frame { who: from, frame, .. }) = media.receive.recv().await
                && (from.as_str(), frame.source) == (who, source)
            {
                return frame;
            }
        }
    };
    timeout(Duration::from_secs(15), wait).await.unwrap_or_else(|_| panic!("no {source:?} of {who}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn people_meet_on_a_media_server() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .try_init();
    let Some(server) = server().await else { return };
    let mut people = Vec::new();
    for (index, who) in ["a~1", "b~1"].into_iter().enumerate() {
        let (mut control, media) = ferrix_calls::start();
        let mut order = |order| control.order(order);
        let local = Local { audio: true, video: true, screen: index == 0, ..Local::default() };
        order(Order::Begin { ice: Ice::default(), encrypted: true });
        order(Order::Send(local));
        for (from, number) in [("a~1", 1_u8), ("b~1", 2)] {
            let key = Zeroizing::new([number; 32]);
            order(if from == who {
                Order::OurKey { key, index: 3 }
            } else {
                Order::TheirKey { who: from.into(), key, index: 3 }
            });
        }
        let url = format!("ws://127.0.0.1:{}", server.port);
        order(Order::Server { url, token: token(who) });
        let connected = async {
            while let Some(event) = control.next().await {
                if event == Event::Server(LinkState::Connected) {
                    return;
                }
            }
        };
        timeout(Duration::from_secs(20), connected).await.expect("connected");
        people.push((control, media));
    }
    for (index, (_, media)) in people.iter().enumerate() {
        let send = media.send.clone();
        tokio::spawn(async move {
            for step in 0..10_000_u64 {
                let sound = vec![0xfc, u8::try_from(index).unwrap(), 9, 9];
                let sound = Frame { source: Source::Microphone, data: sound, time: step * 960 };
                let _ = send.send(ToNet::Frame(sound)).await;
                if step % 5 == 0 {
                    for source in [Source::Camera, Source::Screen] {
                        let _ =
                            send.send(ToNet::Frame(Frame { source, data: vp8(), time: step * 1800 })).await;
                    }
                }
                sleep(Duration::from_millis(20)).await;
            }
        });
    }
    let (b, mut a) = (people.pop().unwrap(), people.pop().unwrap());
    let (mut a_media, mut b_media) = (a.1, b.1);
    assert_eq!(expect(&mut b_media, "a~1", Source::Microphone).await.data, [0xfc, 0, 9, 9]);
    assert_eq!(expect(&mut a_media, "b~1", Source::Microphone).await.data, [0xfc, 1, 9, 9]);
    assert_eq!(expect(&mut b_media, "a~1", Source::Camera).await.data, vp8());
    assert_eq!(expect(&mut b_media, "a~1", Source::Screen).await.data, vp8());

    // The camera goes off and on again, and somebody is muted in between.
    let mut order = |local| a.0.order(Order::Send(local));
    order(Local { muted: true, ..Local::default() });
    sleep(Duration::from_secs(1)).await;
    while b_media.receive.try_recv().is_ok() {}
    sleep(Duration::from_millis(300)).await;
    while let Ok(media) = b_media.receive.try_recv() {
        assert!(!matches!(media, FromNet::Frame { .. }), "{media:?}");
    }
    order(Local { audio: true, video: true, ..Local::default() });
    expect(&mut b_media, "a~1", Source::Microphone).await;
    expect(&mut b_media, "a~1", Source::Camera).await;

    // The connection is made anew.
    a.0.order(Order::Restart);
    sleep(Duration::from_secs(1)).await;
    while b_media.receive.try_recv().is_ok() {}
    expect(&mut b_media, "a~1", Source::Microphone).await;
}
