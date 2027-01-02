//! What happens for each line of a server.

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use ferrix_irc::{Message, format};

const LINE: &[u8] = b"@time=2027-01-01T12:00:00.000Z;msgid=0123456789abcdef;account=alice;+draft/reply=fedcba :alice!a@example.org PRIVMSG #ferrix :Look at https://example.org/a?b=c, \x02this\x02 works & is \x0304,01red\x03 now\r\n";

fn lines(bench: &mut Criterion) {
    bench.bench_function("line/parse", |it| it.iter(|| Message::parse(black_box(LINE))));
    let Ok(message) = Message::parse(LINE) else { return };
    bench.bench_function("line/rich", |it| it.iter(|| format::to_rich(black_box(message.last()))));
    bench.bench_function("line/mentions", |it| {
        it.iter(|| format::mentions(black_box(message.last()), black_box("bob")));
    });
}

criterion_group!(benches, lines);
criterion_main!(benches);
