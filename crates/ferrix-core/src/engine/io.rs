//! Reading from and writing to one connection.

use std::collections::VecDeque;
use std::time::Duration;

use ferrix_network::{Endpoint, LineReader, TlsInfo, connect};
use tokio::io::{AsyncWrite, AsyncWriteExt as _};
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep, timeout};

use crate::config::Problem;
use crate::session::Outgoing;

/// How many lines may be sent at once, and how many more each second.
/// Servers end connections that send faster than they allow.
const BURST: f32 = 15.0;
const PER_SECOND: f32 = 5.0;

/// A silent connection is asked for a sign of life, and then given up.
const QUIET: Duration = Duration::from_secs(90);
const DEAD: Duration = Duration::from_secs(120);
/// How long an answer may take when there is a reason to doubt.
const PROBE: Duration = Duration::from_secs(10);

const WRITE_LIMIT: Duration = Duration::from_secs(30);

pub(super) struct Event {
    pub(super) network: i64,
    pub(super) generation: u64,
    pub(super) what: What,
}

pub(super) enum What {
    Connected(Option<TlsInfo>),
    Lines(Vec<Vec<u8>>),
    Closed(Problem),
}

/// Who the events are from, and where they go.
pub(super) struct Source {
    pub(super) network: i64,
    pub(super) generation: u64,
    pub(super) events: mpsc::Sender<Event>,
}

impl Source {
    async fn send(&self, what: What) {
        let event = Event { network: self.network, generation: self.generation, what };
        let _ = self.events.send(event).await;
    }
}

/// Connects and carries lines until the connection ends, or until `lines` is
/// closed and everything in it is sent.
pub(super) async fn run(
    source: Source,
    endpoint: Endpoint,
    limit: Duration,
    lines: mpsc::UnboundedReceiver<Outgoing>,
) {
    let connection = match connect(&endpoint, limit).await {
        Ok(connection) => connection,
        Err(error) => {
            source.send(What::Closed(error.into())).await;
            return;
        }
    };
    source.send(What::Connected(connection.tls)).await;
    let (reader, mut writer) = tokio::io::split(connection.stream);
    let problem = carry(&source, LineReader::new(reader), &mut writer, lines).await;
    let _ = timeout(Duration::from_secs(1), writer.shutdown()).await;
    if let Err(problem) = problem {
        source.send(What::Closed(problem)).await;
    }
}

async fn carry<R: tokio::io::AsyncRead + Unpin, W: AsyncWrite + Unpin>(
    source: &Source,
    mut reader: LineReader<R>,
    writer: &mut W,
    mut lines: mpsc::UnboundedReceiver<Outgoing>,
) -> Result<(), Problem> {
    let mut queue: VecDeque<Outgoing> = VecDeque::new();
    let mut patient: VecDeque<Outgoing> = VecDeque::new();
    let mut open = true;
    let mut tokens = BURST;
    let mut refilled = Instant::now();
    let mut heard = Instant::now();
    let mut asked = false;
    let mut doubt: Option<Instant> = None;
    loop {
        let now = Instant::now();
        tokens = (tokens + (now - refilled).as_secs_f32() * PER_SECOND).min(BURST);
        refilled = now;
        let mut batch = String::new();
        while let Some(next) =
            if queue.is_empty() { &mut patient } else { &mut queue }.pop_front_if(|next| next.cost <= tokens)
        {
            tokens -= next.cost;
            batch.push_str(&next.line);
        }
        if !batch.is_empty() {
            write(writer, &batch).await?;
        }
        if !open && queue.is_empty() {
            return Ok(());
        }
        let wait = match queue.front().or(patient.front()) {
            Some(next) => Duration::from_secs_f32(((next.cost - tokens) / PER_SECOND).max(0.01)),
            None if asked => DEAD.saturating_sub(heard.elapsed()),
            None => QUIET.saturating_sub(heard.elapsed()),
        };
        let wait = doubt.map_or(wait, |until| wait.min(until.saturating_duration_since(now)));
        tokio::select! {
            line = reader.next() => {
                let line = line.map_err(|error| Problem::Lost(error.to_string()))?;
                let Some(line) = line else { return Err(Problem::Lost(String::new())) };
                let mut received = vec![line];
                while let Some(line) = reader.buffered() {
                    received.push(line);
                }
                heard = Instant::now();
                asked = false;
                doubt = None;
                source.send(What::Lines(received)).await;
            }
            next = lines.recv(), if open => match next {
                Some(line) if line.probe => {
                    doubt = Some(Instant::now() + PROBE);
                    write(writer, &line.line).await?;
                }
                Some(line) if line.patient => patient.push_back(line),
                Some(line) => queue.push_back(line),
                None => open = false,
            },
            () = sleep(wait) => {
                if heard.elapsed() >= DEAD || doubt.is_some_and(|until| until <= Instant::now()) {
                    return Err(Problem::Timeout);
                }
                if heard.elapsed() >= QUIET && !asked {
                    asked = true;
                    write(writer, "PING ferrix\r\n").await?;
                }
            }
        }
    }
}

async fn write<W: AsyncWrite + Unpin>(writer: &mut W, text: &str) -> Result<(), Problem> {
    let write = async {
        writer.write_all(text.as_bytes()).await?;
        writer.flush().await
    };
    match timeout(WRITE_LIMIT, write).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(Problem::Lost(error.to_string())),
        Err(_) => Err(Problem::Timeout),
    }
}
