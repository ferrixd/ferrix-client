//! Lists the devices, and speaks with itself for a few seconds: what the
//! microphone records comes from the loudspeakers half a second later.

use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use ferrix_audio::{Devices, Heard, Spoken, Talk};

fn main() {
    println!("{:#?}", Devices::list());
    let (tell, events) = channel();
    let talk = Talk::start("me", String::new(), String::new(), move |event| {
        let _ = tell.send(event);
    });
    talk.microphone(true);
    talk.computer(std::env::args().any(|argument| argument == "--computer"));
    let start = Instant::now();
    let (mut packets, mut computer) = (0, 0);
    while start.elapsed() < Duration::from_secs(5) {
        match events.recv_timeout(Duration::from_millis(100)) {
            Ok(Heard::Spoken(Spoken::Microphone { packet, time })) => {
                packets += 1;
                talk.hear("echo".into(), packet, time);
            }
            Ok(Heard::Spoken(Spoken::Computer { .. })) => computer += 1,
            Ok(Heard::Level(_)) | Err(_) => {}
            Ok(other) => println!("{:?} {other:?}", start.elapsed()),
        }
    }
    println!("{packets} packets of the microphone, {computer} of the computer");
}
