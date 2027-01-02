//! Ways for packets: a socket for each address of this device, what it looks
//! like from outside, and relays.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use aws_lc_rs::rand;
use ferrix_network::{Endpoint, MinimumTls, TlsPolicy};
use str0m::Candidate;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::{sleep, sleep_until, timeout};
use turn_client_proto::api::{Transmit, TurnConfig, TurnEvent, TurnPollRet, TurnRecvRet};
use turn_client_proto::prelude::{DelayedTransmitBuild as _, TurnClientApi};
use turn_client_proto::stun;
use turn_client_proto::tcp::TurnClientTcp;
use turn_client_proto::types::{TransportType, TurnCredentials};
use turn_client_proto::udp::TurnClientUdp;

use crate::model::{Ice, IceServer};

turn_client_proto::impl_client!(pub(crate) Client, (Udp, TurnClientUdp), (Tcp, TurnClientTcp));

/// The largest datagram that is ever read.
const DATAGRAM: usize = 2000;

/// How long a relay may take to be reached.
const PATIENCE: Duration = Duration::from_secs(10);

/// Packets that wait for somebody to take them. More are lost, as they would
/// be on the way.
const QUEUE: usize = 512;

/// What comes from the network.
#[derive(Debug)]
pub(crate) enum News {
    /// Another way to reach this device.
    Way(Candidate),
    Packet {
        to: SocketAddr,
        from: SocketAddr,
        data: Vec<u8>,
    },
}

/// Everything of one call that touches the network. It ends with this.
#[derive(Debug)]
pub(crate) struct Network {
    sockets: HashMap<SocketAddr, Arc<UdpSocket>>,
    relays: HashMap<SocketAddr, mpsc::Sender<(SocketAddr, Vec<u8>)>>,
    found: mpsc::Receiver<Found>,
    _tasks: JoinSet<()>,
}

enum Found {
    News(News),
    Relay { at: SocketAddr, local: SocketAddr, packets: mpsc::Sender<(SocketAddr, Vec<u8>)> },
}

/// The addresses that others could reach.
fn addresses() -> Vec<IpAddr> {
    let all: Vec<IpAddr> = if_addrs::get_if_addrs().unwrap_or_default().iter().map(|it| it.ip()).collect();
    let usable = |ip: &IpAddr| match ip {
        IpAddr::V4(ip) => !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified(),
        IpAddr::V6(ip) => !ip.is_loopback() && !ip.is_unicast_link_local() && !ip.is_unspecified(),
    };
    let mut out: Vec<IpAddr> = all.iter().copied().filter(usable).collect();
    if out.is_empty() {
        // (Without a network, this device can still talk to itself.)
        out = all.into_iter().filter(IpAddr::is_loopback).collect();
    }
    out.sort_unstable();
    out.dedup();
    out.truncate(16);
    out
}

impl Network {
    pub(crate) async fn open(ice: &Ice) -> Self {
        let (tell, found) = mpsc::channel(QUEUE);
        let mut tasks = JoinSet::new();
        let mut sockets = HashMap::new();
        if !ice.relay_only() {
            let servers: Arc<[String]> = ice
                .servers
                .iter()
                .flat_map(|server| &server.urls)
                .filter(|url| url.starts_with("stun:"))
                .cloned()
                .collect();
            for ip in addresses() {
                let Ok(socket) = UdpSocket::bind((ip, 0)).await else { continue };
                let Ok(local) = socket.local_addr() else { continue };
                let socket = Arc::new(socket);
                sockets.insert(local, Arc::clone(&socket));
                if let Ok(way) = Candidate::host(local, "udp") {
                    let _ = tell.send(Found::News(News::Way(way))).await;
                }
                tasks.spawn(receive(socket, local, servers.clone(), tell.clone()));
            }
        }
        for server in &ice.servers {
            for url in &server.urls {
                if let Some(way) = Relay::parse(url, server) {
                    let tell = tell.clone();
                    tasks.spawn(async move {
                        let host = way.host.clone();
                        if let Err(error) = way.run(tell).await {
                            tracing::warn!("the relay {host} cannot be used: {error}");
                        }
                    });
                }
            }
        }
        Self { sockets, relays: HashMap::new(), found, _tasks: tasks }
    }

    /// Waits for the next news. Can be dropped at any time.
    pub(crate) async fn next(&mut self) -> News {
        loop {
            match self.found.recv().await {
                Some(Found::News(news)) => return news,
                Some(Found::Relay { at, local, packets }) => {
                    self.relays.insert(at, packets);
                    if let Ok(way) = Candidate::relayed(at, local, "udp") {
                        return News::Way(way);
                    }
                }
                // Every way is closed.
                None => std::future::pending().await,
            }
        }
    }

    /// Sends a packet from one of our addresses. What cannot be sent is lost.
    pub(crate) fn send(&self, from: SocketAddr, to: SocketAddr, data: &[u8]) {
        if let Some(socket) = self.sockets.get(&from) {
            let _ = socket.try_send_to(data, to);
        } else if let Some(relay) = self.relays.get(&from) {
            let _ = relay.try_send((to, data.to_vec()));
        }
    }
}

/// Reads one socket, and asks the STUN servers how it looks from outside.
async fn receive(
    socket: Arc<UdpSocket>,
    local: SocketAddr,
    servers: Arc<[String]>,
    tell: mpsc::Sender<Found>,
) {
    let mut id = [0; 12];
    let _ = rand::fill(&mut id);
    let ask = async {
        let mut targets = Vec::new();
        for server in servers.iter() {
            let host = server.trim_start_matches("stun:").split('?').next().unwrap_or_default();
            targets.extend(resolve(host, 3478).await.into_iter().find(|it| it.is_ipv4() == local.is_ipv4()));
        }
        for wait in [0, 300, 700, 1500, 3000] {
            sleep(Duration::from_millis(wait)).await;
            for &target in &targets {
                let _ = socket.send_to(&binding(id), target).await;
            }
        }
        std::future::pending::<()>().await;
    };
    let listen = async {
        let mut buffer = vec![0; DATAGRAM];
        let mut outside = None;
        loop {
            let (length, from) = match socket.recv_from(&mut buffer).await {
                Ok(it) => it,
                Err(error) => {
                    // (Windows reports that an earlier packet did not arrive.)
                    tracing::trace!("nothing read from {local}: {error}");
                    sleep(Duration::from_millis(5)).await;
                    continue;
                }
            };
            let data = &buffer[..length];
            if let Some(seen) = mapped(data, id) {
                if outside != Some(seen) && seen != local {
                    outside = Some(seen);
                    if let Ok(way) = Candidate::server_reflexive(seen, local, "udp") {
                        let _ = tell.send(Found::News(News::Way(way))).await;
                    }
                }
                continue;
            }
            let _ = tell.try_send(Found::News(News::Packet { to: local, from, data: data.to_vec() }));
        }
    };
    tokio::select! {
        () = ask => {}
        () = listen => {}
    }
}

const COOKIE: [u8; 4] = [0x21, 0x12, 0xa4, 0x42];

/// A STUN binding request without anything else.
fn binding(id: [u8; 12]) -> [u8; 20] {
    let mut out = [0; 20];
    out[1] = 1;
    out[4..8].copy_from_slice(&COOKIE);
    out[8..].copy_from_slice(&id);
    out
}

/// The address in the answer to our binding request.
fn mapped(data: &[u8], id: [u8; 12]) -> Option<SocketAddr> {
    let (head, mut rest) = data.split_at_checked(20)?;
    if head[..2] != [1, 1] || head[4..8] != COOKIE || head[8..] != id {
        return None;
    }
    while let [a, b, c, d, value @ ..] = rest {
        let length = usize::from(u16::from_be_bytes([*c, *d]));
        let (value, _) = value.split_at_checked(length)?;
        // XOR-MAPPED-ADDRESS
        if [*a, *b] == [0, 0x20] {
            let (&[_, family, p, q], ip) = value.split_first_chunk::<4>()?;
            let port = u16::from_be_bytes([p ^ COOKIE[0], q ^ COOKIE[1]]);
            let mask = COOKIE.iter().chain(&id);
            let plain: Vec<u8> = ip.iter().zip(mask).map(|(byte, mask)| byte ^ mask).collect();
            let ip = match family {
                1 => IpAddr::from(Ipv4Addr::from(<[u8; 4]>::try_from(plain).ok()?)),
                2 => IpAddr::from(Ipv6Addr::from(<[u8; 16]>::try_from(plain).ok()?)),
                _ => return None,
            };
            return Some(SocketAddr::new(ip, port));
        }
        rest = rest.get(4 + length.next_multiple_of(4)..)?;
    }
    None
}

async fn resolve(host: &str, port: u16) -> Vec<SocketAddr> {
    let named = host.rsplit_once(':').is_some_and(|(name, port)| !port.contains(']') && !name.is_empty());
    let host = if named { host.to_owned() } else { format!("{host}:{port}") };
    match timeout(PATIENCE, tokio::net::lookup_host(host)).await {
        Ok(Ok(found)) => found.collect(),
        _ => Vec::new(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Over {
    Udp,
    Tcp,
    Tls,
}

/// A TURN server, and one way to reach it.
#[derive(Debug, PartialEq, Eq)]
struct Relay {
    host: String,
    port: u16,
    over: Over,
    username: String,
    credential: String,
}

#[derive(Debug, thiserror::Error)]
enum RelayError {
    #[error("its address is unknown")]
    Unknown,
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Connect(#[from] ferrix_network::ConnectError),
    #[error("it did not answer")]
    Silent,
    #[error("it refused")]
    Refused,
}

impl Relay {
    fn parse(url: &str, server: &IceServer) -> Option<Self> {
        let (scheme, rest) = url.split_once(':')?;
        let (host, query) = rest.split_once('?').unwrap_or((rest, ""));
        let over = match (scheme, query) {
            ("turn", "transport=tcp") => Over::Tcp,
            ("turn", _) => Over::Udp,
            // (TURN over DTLS is as good as unknown.)
            ("turns", "" | "transport=tcp") => Over::Tls,
            _ => return None,
        };
        let default = if over == Over::Tls { 5349 } else { 3478 };
        let (host, port) = match host.rsplit_once(':') {
            Some((name, port)) if !port.contains(']') => (name, port.parse().ok()?),
            _ => (host, default),
        };
        Some(Self {
            host: host.trim_start_matches('[').trim_end_matches(']').to_owned(),
            port,
            over,
            username: server.username.clone(),
            credential: server.credential.clone(),
        })
    }

    async fn run(self, tell: mpsc::Sender<Found>) -> Result<(), RelayError> {
        let config = TurnConfig::new(TurnCredentials::new(&self.username, &self.credential));
        if self.over == Over::Udp {
            let found = resolve(&format!("{}:{}", bracketed(&self.host), self.port), self.port).await;
            let remote = *found.first().ok_or(RelayError::Unknown)?;
            let any: IpAddr =
                if remote.is_ipv4() { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() };
            let socket = UdpSocket::bind((any, 0)).await?;
            socket.connect(remote).await?;
            let local = socket.local_addr()?;
            let client = Client::Udp(TurnClientUdp::allocate(local, remote, config));
            return drive(client, local, remote, Pipe::Udp(socket), tell).await;
        }
        let tls = (self.over == Over::Tls)
            .then(|| TlsPolicy { minimum: MinimumTls::Tls12, ..TlsPolicy::default() });
        let endpoint = Endpoint { host: self.host, port: self.port, tls, proxy: None, web: None };
        let stream = ferrix_network::connect(&endpoint, PATIENCE).await?.stream;
        // Which addresses the stream has does not matter to anybody: they only
        // name it.
        let local = SocketAddr::from((Ipv4Addr::new(192, 0, 2, 1), 1));
        let remote = SocketAddr::from((Ipv4Addr::new(192, 0, 2, 2), 1));
        let client = Client::Tcp(TurnClientTcp::allocate(local, remote, config));
        drive(client, local, remote, Pipe::Stream(stream), tell).await
    }
}

fn bracketed(host: &str) -> String {
    if host.contains(':') { format!("[{host}]") } else { host.to_owned() }
}

enum Pipe {
    Udp(UdpSocket),
    Stream(Box<dyn ferrix_network::Stream>),
}

impl Pipe {
    async fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Udp(socket) => socket.recv(buffer).await,
            Self::Stream(stream) => match stream.read(buffer).await {
                Ok(0) => Err(std::io::ErrorKind::UnexpectedEof.into()),
                other => other,
            },
        }
    }

    async fn write(&mut self, data: &[u8]) -> std::io::Result<()> {
        match self {
            // (A lost datagram is sent again by whoever needs it.)
            Self::Udp(socket) => drop(socket.send(data).await),
            Self::Stream(stream) => {
                stream.write_all(data).await?;
                stream.flush().await?;
            }
        }
        Ok(())
    }
}

/// Keeps one allocation alive, and carries packets through it.
async fn drive(
    mut client: Client,
    local: SocketAddr,
    remote: SocketAddr,
    mut pipe: Pipe,
    tell: mpsc::Sender<Found>,
) -> Result<(), RelayError> {
    let transport = client.transport();
    let (packets, mut outgoing) = mpsc::channel::<(SocketAddr, Vec<u8>)>(QUEUE);
    let begun = Instant::now();
    let now = || stun::Instant::from_std(begun);
    let mut relay = None;
    let mut buffer = vec![0; 16 * 1024];
    // What waits for the server to let it through to an address.
    let mut waiting: Vec<(SocketAddr, Vec<u8>)> = Vec::new();
    loop {
        while let Some(event) = client.poll_event() {
            match event {
                TurnEvent::AllocationCreated(_, at) if relay.is_none() => {
                    relay = Some(at);
                    let _ = tell.send(Found::Relay { at, local, packets: packets.clone() }).await;
                }
                TurnEvent::AllocationCreateFailed(_) if relay.is_none() => return Err(RelayError::Refused),
                TurnEvent::PermissionCreated(_, ip) => {
                    let (now_ok, later) = waiting.into_iter().partition(|(to, _)| to.ip() == ip);
                    waiting = later;
                    for (to, data) in now_ok {
                        send_through(&mut client, &mut pipe, to, data, now()).await?;
                    }
                }
                TurnEvent::PermissionCreateFailed(_, ip) => waiting.retain(|(to, _)| to.ip() != ip),
                _ => {}
            }
        }
        while let Some(data) = client.poll_recv(now()) {
            hand_over(&tell, relay, data.peer, data.data());
        }
        let wait = match client.poll(now()) {
            TurnPollRet::WaitUntil(until) => until.duration_since(now()),
            TurnPollRet::Closed => return Err(RelayError::Silent),
            _ => Duration::from_millis(50),
        };
        let mut sent = false;
        while let Some(transmit) = client.poll_transmit(now()) {
            pipe.write(&transmit.data).await?;
            sent = true;
        }
        if sent {
            continue;
        }
        let until =
            tokio::time::Instant::now() + wait.clamp(Duration::from_millis(1), Duration::from_secs(5));
        tokio::select! {
            () = sleep_until(until) => {}
            Some((to, data)) = outgoing.recv() => {
                if client.have_permission(TransportType::Udp, to.ip()) {
                    send_through(&mut client, &mut pipe, to, data, now()).await?;
                } else {
                    let _ = client.create_permission(TransportType::Udp, to.ip(), now());
                    if waiting.len() < 32 {
                        waiting.push((to, data));
                    }
                }
            }
            length = pipe.read(&mut buffer) => {
                let length = match length {
                    Ok(length) => length,
                    // (The server may not be there yet, or not any more.)
                    Err(error) if matches!(pipe, Pipe::Udp(_)) => {
                        tracing::trace!("a relay could not be read: {error}");
                        sleep(Duration::from_millis(50)).await;
                        continue;
                    }
                    Err(error) => return Err(error.into()),
                };
                let data = Transmit::new(&buffer[..length], transport, remote, local);
                if let TurnRecvRet::PeerData(data) = client.recv(data, now()) {
                    hand_over(&tell, relay, data.peer, data.data());
                }
            }
        }
    }
}

fn hand_over(tell: &mpsc::Sender<Found>, relay: Option<SocketAddr>, from: SocketAddr, data: &[u8]) {
    if let Some(to) = relay {
        let _ = tell.try_send(Found::News(News::Packet { to, from, data: data.to_vec() }));
    }
}

async fn send_through(
    client: &mut Client,
    pipe: &mut Pipe,
    to: SocketAddr,
    data: Vec<u8>,
    now: stun::Instant,
) -> std::io::Result<()> {
    // A channel has less overhead than a message with the address in it.
    let _ = client.bind_channel(TransportType::Udp, to, now);
    if let Ok(Some(transmit)) = client.send_to(TransportType::Udp, to, data, now) {
        pipe.write(&transmit.data.build()).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_addresses_of_relays() {
        let server = IceServer { username: "u".into(), credential: "c".into(), ..IceServer::default() };
        let of = |url| Relay::parse(url, &server).map(|it| (it.host, it.port, it.over));
        assert_eq!(of("turn:t.example"), Some(("t.example".into(), 3478, Over::Udp)));
        assert_eq!(of("turn:[::1]:99?transport=tcp"), Some(("::1".into(), 99, Over::Tcp)));
        assert_eq!(of("turn:[::1]"), Some(("::1".into(), 3478, Over::Udp)));
        assert_eq!(of("turns:t.example:443?transport=tcp"), Some(("t.example".into(), 443, Over::Tls)));
        assert_eq!(of("stun:t.example"), None);
    }

    #[test]
    fn reads_what_a_stun_server_sees() {
        let id = *b"abcdefghijkl";
        let request = binding(id);
        let mut answer = request.to_vec();
        answer[0] = 1;
        // Something unknown, then 192.0.2.1:32853.
        answer.extend([0x80, 0x22, 0, 3, b'x', b'y', b'z', 0]);
        answer.extend([0, 0x20, 0, 8, 0, 1, 0xa1, 0x47, 0xe1, 0x12, 0xa6, 0x43]);
        assert_eq!(mapped(&answer, id), Some("192.0.2.1:32853".parse().unwrap()));
        assert_eq!(mapped(&answer, *b"ABCDEFGHIJKL"), None);
        assert_eq!(mapped(&answer[..30], id), None);
        assert_eq!(mapped(&request, id), None);
    }
}
