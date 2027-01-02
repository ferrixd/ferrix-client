//! How fast the database is with very many messages:
//! `cargo run --release -p ferrix-storage --example measure [<messages>]`.
//! The targets are in `docs/development/performance.md`.

use std::error::Error;
use std::time::Instant;

use ferrix_storage::{ChatMessage, Key, Query, Searched, Store};
use zeroize::Zeroizing;

const CHANNELS: i64 = 50;
const WORDS: [&str; 24] = [
    "server",
    "kernel",
    "coffee",
    "release",
    "morning",
    "update",
    "config",
    "network",
    "question",
    "answer",
    "really",
    "tomorrow",
    "weather",
    "certificate",
    "channel",
    "nobody",
    "works",
    "broken",
    "fixed",
    "maybe",
    "thanks",
    "later",
    "version",
    "build",
];

/// The same numbers each time, but without a pattern.
fn mixed(number: i64) -> usize {
    usize::try_from((number.unsigned_abs().wrapping_mul(0x9E37_79B9_7F4A_7C15)) >> 40).unwrap_or(0)
}

fn message(id: i64) -> ChatMessage {
    let mut text = String::new();
    for place in 0..(4 + mixed(id) % 12) {
        text.push_str(WORDS[mixed(id * 31 + i64::try_from(place).unwrap_or(0)) % WORDS.len()]);
        text.push(' ');
    }
    if id % 100_000 == 7 {
        text.push_str("needle");
    }
    ChatMessage {
        id,
        msgid: Some(format!("{id:032x}")),
        time: id * 1000,
        nick: format!("nick{}", mixed(id) % 300),
        text,
        ..ChatMessage::default()
    }
}

/// The median and the slowest of a few runs, in milliseconds.
fn time<T, E>(name: &str, mut what: impl FnMut() -> Result<Vec<T>, E>) -> Result<(), E> {
    let mut found = 0;
    let mut times = Vec::new();
    for _ in 0..21 {
        let start = Instant::now();
        found = what()?.len();
        times.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(f64::total_cmp);
    println!("{name:<44} {:>8.1} ms {:>8.1} ms  ({found} found)", times[10], times[20]);
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let count: i64 = std::env::args().nth(1).map_or(Ok(1_000_000), |count| count.parse())?;
    let path = std::env::temp_dir().join(format!("ferrix-measure-{}.db", std::process::id()));
    let key = Key::Raw(Zeroizing::new([7; 32]));
    let mut store = Store::open(&path, &key)?;
    let network = store.add_network(&"config", "")?;
    let channel = |id: i64| format!("#channel{}", id % CHANNELS);

    let start = Instant::now();
    for first in (0..count).step_by(20_000) {
        let some: Vec<_> =
            (first..(first + 20_000).min(count)).map(|id| (channel(id), message(id))).collect();
        store.save_messages(network, some.iter().map(|(channel, message)| (channel.as_str(), message)))?;
    }
    let seconds = start.elapsed().as_secs_f64();
    println!("{count} messages saved in {seconds:.1} s");
    drop(store);

    let start = Instant::now();
    let store = Store::open(&path, &key)?;
    println!(
        "opened in {:.1} ms\n\n{:<44} {:>11} {:>11}",
        start.elapsed().as_secs_f64() * 1000.0,
        "",
        "median",
        "slowest"
    );

    let networks = [Searched { id: network, name: "config".into(), nick: "me".into() }];
    let middle = (count / 2 * 1000, count / 2);
    time("the newest 100 of a channel", || store.messages(network, "#channel3", None, 100))?;
    time("100 from the middle of a channel", || store.messages(network, "#channel3", Some(middle), 100))?;
    for (name, text) in [
        ("search: a rare word", "needle"),
        ("search: a word in half of the messages", "coffee"),
        ("search: the start of a word", "cert"),
        ("search: two frequent words", "coffee server"),
        ("search: a word that is not there", "zebra"),
        ("search: a word from one person", "coffee from:nick7"),
        ("search: a word in one channel", "coffee in:#channel3"),
        ("search: a rare word in one channel", "needle in:#channel7"),
    ] {
        time(name, || store.search(&Query::parse(text), &networks, |_| true, 50))?;
    }
    drop(store);
    for end in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{end}", path.display()));
    }
    Ok(())
}
