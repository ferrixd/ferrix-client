//! The part of the signalling protocol of LiveKit that calls need. Anything
//! else in a message is skipped.

use futures_util::{SinkExt as _, StreamExt as _};
use prost::{Message, Oneof};
use tokio::sync::mpsc;
use tokio::time::{Duration, timeout};
use tokio_tungstenite::tungstenite;
use url::{Host, Url};

use ferrix_network::{Endpoint, MinimumTls, TlsPolicy, connect};

const PATIENCE: Duration = Duration::from_secs(10);

/// The protocol this speaks.
const PROTOCOL: &str = "15";

#[derive(Clone, PartialEq, Message)]
pub(crate) struct Request {
    #[prost(oneof = "Ask", tags = "1, 2, 3, 4, 5, 8, 16")]
    pub(crate) ask: Option<Ask>,
}

#[derive(Clone, PartialEq, Oneof)]
pub(crate) enum Ask {
    #[prost(message, tag = "1")]
    Offer(Description),
    #[prost(message, tag = "2")]
    Answer(Description),
    #[prost(message, tag = "3")]
    Trickle(Trickle),
    #[prost(message, tag = "4")]
    AddTrack(AddTrack),
    #[prost(message, tag = "5")]
    Mute(Mute),
    #[prost(message, tag = "8")]
    Leave(Leave),
    #[prost(message, tag = "16")]
    Ping(Ping),
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct Response {
    #[prost(oneof = "Tell", tags = "1, 2, 3, 4, 5, 6, 8, 17")]
    pub(crate) tell: Option<Tell>,
}

#[derive(Clone, PartialEq, Oneof)]
pub(crate) enum Tell {
    #[prost(message, tag = "1")]
    Join(Join),
    #[prost(message, tag = "2")]
    Answer(Description),
    #[prost(message, tag = "3")]
    Offer(Description),
    #[prost(message, tag = "4")]
    Trickle(Trickle),
    #[prost(message, tag = "5")]
    Update(Update),
    #[prost(message, tag = "6")]
    Published(Published),
    #[prost(message, tag = "8")]
    Leave(Leave),
    #[prost(message, tag = "17")]
    Unpublished(Unpublished),
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct Join {
    #[prost(message, repeated, tag = "3")]
    pub(crate) others: Vec<Participant>,
    #[prost(message, repeated, tag = "5")]
    pub(crate) ice_servers: Vec<IceServer>,
    #[prost(int32, tag = "11")]
    pub(crate) ping_interval: i32,
    /// Ends the frames that the server makes itself.
    #[prost(bytes = "vec", tag = "13")]
    pub(crate) sif_trailer: Vec<u8>,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct IceServer {
    #[prost(string, repeated, tag = "1")]
    pub(crate) urls: Vec<String>,
    #[prost(string, tag = "2")]
    pub(crate) username: String,
    #[prost(string, tag = "3")]
    pub(crate) credential: String,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct Description {
    #[prost(string, tag = "1")]
    pub(crate) kind: String,
    #[prost(string, tag = "2")]
    pub(crate) sdp: String,
    #[prost(uint32, tag = "3")]
    pub(crate) id: u32,
}

/// The connection that carries our media, or that of the others.
pub(crate) const PUBLISHER: i32 = 0;
pub(crate) const SUBSCRIBER: i32 = 1;

#[derive(Clone, PartialEq, Message)]
pub(crate) struct Trickle {
    /// JSON, as browsers write it.
    #[prost(string, tag = "1")]
    pub(crate) candidate: String,
    #[prost(int32, tag = "2")]
    pub(crate) target: i32,
}

/// AES-GCM for every frame.
pub(crate) const GCM: i32 = 1;

#[derive(Clone, PartialEq, Message)]
pub(crate) struct AddTrack {
    #[prost(string, tag = "1")]
    pub(crate) cid: String,
    /// 0 for sound, 1 for pictures.
    #[prost(int32, tag = "3")]
    pub(crate) kind: i32,
    #[prost(uint32, tag = "4")]
    pub(crate) width: u32,
    #[prost(uint32, tag = "5")]
    pub(crate) height: u32,
    #[prost(bool, tag = "7")]
    pub(crate) disable_dtx: bool,
    #[prost(int32, tag = "8")]
    pub(crate) source: i32,
    #[prost(message, repeated, tag = "9")]
    pub(crate) layers: Vec<Layer>,
    #[prost(bool, tag = "13")]
    pub(crate) disable_red: bool,
    #[prost(int32, tag = "14")]
    pub(crate) encryption: i32,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct Layer {
    #[prost(int32, tag = "1")]
    pub(crate) quality: i32,
    #[prost(uint32, tag = "2")]
    pub(crate) width: u32,
    #[prost(uint32, tag = "3")]
    pub(crate) height: u32,
    #[prost(uint32, tag = "4")]
    pub(crate) bitrate: u32,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct Mute {
    #[prost(string, tag = "1")]
    pub(crate) sid: String,
    #[prost(bool, tag = "2")]
    pub(crate) muted: bool,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct Leave {
    #[prost(int32, tag = "2")]
    pub(crate) reason: i32,
    /// 0 to go for good, 1 to resume, 2 to connect again.
    #[prost(int32, tag = "3")]
    pub(crate) action: i32,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct Ping {
    #[prost(int64, tag = "1")]
    pub(crate) timestamp: i64,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct Update {
    #[prost(message, repeated, tag = "1")]
    pub(crate) participants: Vec<Participant>,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct Participant {
    #[prost(string, tag = "2")]
    pub(crate) identity: String,
    #[prost(message, repeated, tag = "4")]
    pub(crate) tracks: Vec<Track>,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct Track {
    #[prost(string, tag = "1")]
    pub(crate) sid: String,
    #[prost(int32, tag = "2")]
    pub(crate) kind: i32,
    #[prost(int32, tag = "9")]
    pub(crate) source: i32,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct Published {
    #[prost(string, tag = "1")]
    pub(crate) cid: String,
    #[prost(message, optional, tag = "2")]
    pub(crate) track: Option<Track>,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct Unpublished {
    #[prost(string, tag = "1")]
    pub(crate) sid: String,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum ServerError {
    #[error("its address is invalid")]
    Address,
    #[error("the connection would not be encrypted")]
    Plaintext,
    #[error(transparent)]
    Connect(#[from] ferrix_network::ConnectError),
    #[error("{0}")]
    WebSocket(#[from] tungstenite::Error),
    #[error("it did not answer in time")]
    Timeout,
}

/// Talks to a server until one side ends it. The last thing that comes is
/// `None`.
pub(crate) async fn talk(
    url: String,
    token: String,
    mut asks: mpsc::UnboundedReceiver<Ask>,
    tell: mpsc::UnboundedSender<Option<Tell>>,
) {
    if let Err(error) = converse(&url, &token, &mut asks, &tell).await {
        tracing::warn!("no connection to the media server: {error}");
    }
    let _ = tell.send(None);
}

async fn converse(
    url: &str,
    token: &str,
    asks: &mut mpsc::UnboundedReceiver<Ask>,
    tell: &mpsc::UnboundedSender<Option<Tell>>,
) -> Result<(), ServerError> {
    let (endpoint, url) = address(url, token)?;
    let stream = connect(&endpoint, PATIENCE).await?.stream;
    // (The error must not show the address, because the token is in it.)
    let (mut socket, _) = timeout(PATIENCE, tokio_tungstenite::client_async(url.as_str(), stream))
        .await
        .map_err(|_| ServerError::Timeout)??;
    loop {
        tokio::select! {
            ask = asks.recv() => {
                let Some(ask) = ask else {
                    let _ = timeout(Duration::from_secs(2), socket.close(None)).await;
                    return Ok(());
                };
                let data = Request { ask: Some(ask) }.encode_to_vec();
                socket.send(tungstenite::Message::Binary(data.into())).await?;
            }
            message = socket.next() => match message {
                Some(Ok(tungstenite::Message::Binary(data))) => match Response::decode(data) {
                    Ok(Response { tell: Some(it) }) => drop(tell.send(Some(it))),
                    Ok(_) => {}
                    Err(error) => tracing::debug!("a message of the media server is not understood: {error}"),
                },
                Some(Ok(tungstenite::Message::Close(_))) | None => return Ok(()),
                Some(Ok(_)) => {}
                Some(Err(error)) => return Err(error.into()),
            },
        }
    }
}

fn address(url: &str, token: &str) -> Result<(Endpoint, Url), ServerError> {
    let mut url = Url::parse(url).map_err(|_| ServerError::Address)?;
    let host = url.host_str().ok_or(ServerError::Address)?.to_owned();
    let here = match url.host() {
        Some(Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    let secure = match url.scheme() {
        "wss" | "https" => true,
        "ws" | "http" if here => false,
        "ws" | "http" => return Err(ServerError::Plaintext),
        _ => return Err(ServerError::Address),
    };
    let tls = secure.then(|| TlsPolicy { minimum: MinimumTls::Tls12, ..TlsPolicy::default() });
    let port = url.port_or_known_default().ok_or(ServerError::Address)?;
    let path = format!("{}/rtc", url.path().trim_end_matches('/'));
    url.set_scheme(if secure { "wss" } else { "ws" }).map_err(|()| ServerError::Address)?;
    url.set_path(&path);
    url.query_pairs_mut().clear().extend_pairs([
        ("access_token", token),
        ("auto_subscribe", "1"),
        ("adaptive_stream", "0"),
        ("protocol", PROTOCOL),
    ]);
    Ok((Endpoint { host, port, tls, proxy: None, web: None }, url))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_goes_only_over_encryption() {
        let (endpoint, url) = address("wss://sfu.example/base/", "a.b").unwrap();
        assert!(endpoint.tls.is_some() && endpoint.port == 443);
        assert!(url.as_str().starts_with("wss://sfu.example/base/rtc?access_token=a.b&auto_subscribe=1"));
        assert!(matches!(address("ws://sfu.example", "t"), Err(ServerError::Plaintext)));
        assert_eq!(address("ws://127.0.0.1:7880", "t").unwrap().0.port, 7880);
    }
}
