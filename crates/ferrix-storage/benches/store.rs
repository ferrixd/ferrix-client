//! What a click on a conversation and a search wait for. With very many
//! messages, see the example `measure`.

#![expect(clippy::expect_used, reason = "nobody waits for a measurement that cannot begin")]

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use ferrix_storage::{ChatMessage, Key, Query, Searched, Store};
use zeroize::Zeroizing;

const WORDS: [&str; 7] = ["server", "coffee", "morning", "release", "broken", "thanks", "tomorrow"];

fn message(id: i64) -> ChatMessage {
    let word = |place: i64| WORDS[usize::try_from((id * 31 + place * 7) % 7).unwrap_or(0)];
    ChatMessage {
        id,
        msgid: Some(format!("{id:032x}")),
        time: id * 1000,
        nick: format!("nick{}", id % 50),
        text: (0..8).map(word).collect::<Vec<_>>().join(" "),
        ..ChatMessage::default()
    }
}

fn store(bench: &mut Criterion) {
    let path = std::env::temp_dir().join(format!("ferrix-bench-{}.db", std::process::id()));
    let mut store = Store::open(&path, &Key::Raw(Zeroizing::new([7; 32]))).expect("a database");
    let network = store.add_network(&"bench", "").expect("a network");
    for first in (0..20_000).step_by(1000) {
        let all: Vec<ChatMessage> = (first..first + 1000).map(message).collect();
        store.save_messages(network, all.iter().map(|one| ("#a", one))).expect("messages");
    }
    bench.bench_function("store/page", |it| it.iter(|| store.messages(network, "#a", None, 100)));
    let mut next = 1_000_000;
    bench.bench_function("store/add", |it| {
        let batch = || {
            next += 1;
            message(next)
        };
        it.iter_batched(batch, |one| store.save_messages(network, [("#b", &one)]), BatchSize::SmallInput);
    });
    let everywhere = [Searched { id: network, name: "bench".into(), nick: "me".into() }];
    let query = Query::parse("coffee from:nick7");
    bench.bench_function("store/search", |it| it.iter(|| store.search(&query, &everywhere, |_| true, 50)));
    drop(store);
    for end in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{end}", path.display()));
    }
}

criterion_group!(benches, store);
criterion_main!(benches);
