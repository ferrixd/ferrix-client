//! IRC over WebSocket, as IRCv3 describes it: each line is one message.
//!
//! What comes out is a stream of lines like any other.

use std::io;

use futures_util::{SinkExt as _, StreamExt as _};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error, Message};

use crate::{ConnectError, Endpoint, Stream};

/// As much as a line with all its tags may have.
const MAX_MESSAGE: usize = 20 * 1024;

/// Begins to speak WebSocket on a connection.
pub(crate) async fn open(
    stream: Box<dyn Stream>,
    endpoint: &Endpoint,
    path: &str,
) -> Result<Box<dyn Stream>, ConnectError> {
    let scheme = if endpoint.tls.is_some() { "wss" } else { "ws" };
    let host = if endpoint.host.contains(':') && !endpoint.host.starts_with('[') {
        format!("[{}]", endpoint.host)
    } else {
        endpoint.host.clone()
    };
    let address = format!("{scheme}://{host}:{}/{}", endpoint.port, path.trim_start_matches('/'));
    let mut request =
        address.into_client_request().map_err(|error| ConnectError::Policy(error.to_string()))?;
    request.headers_mut().insert("Sec-WebSocket-Protocol", HeaderValue::from_static("text.ircv3.net"));
    let limits =
        WebSocketConfig::default().max_message_size(Some(MAX_MESSAGE)).max_frame_size(Some(MAX_MESSAGE));
    let open = tokio_tungstenite::client_async_with_config(request, stream, Some(limits)).await;
    let (socket, _) = open.map_err(|error| match error {
        Error::Http(answer) => ConnectError::Web(format!("the server says {}", answer.status())),
        other => ConnectError::Web(other.to_string()),
    })?;
    let (near, far) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        if let Err(error) = carry(socket, far).await {
            tracing::debug!("the WebSocket ends: {error}");
        }
    });
    Ok(Box::new(near))
}

/// Carries lines until one side ends. Then the other one does as well.
async fn carry(socket: WebSocketStream<Box<dyn Stream>>, lines: DuplexStream) -> io::Result<()> {
    let (mut sink, mut source) = socket.split();
    let (mut reader, mut writer) = tokio::io::split(lines);
    let broken = |error: Error| io::Error::other(error);
    // Each way for itself: a server that does not read must still be heard.
    let out = async {
        let mut buffer = Vec::new();
        loop {
            while let Some(end) = buffer.iter().position(|&byte| byte == b'\n') {
                let line: Vec<u8> = buffer.drain(..=end).collect();
                let line = String::from_utf8_lossy(line.trim_ascii_end()).into_owned();
                sink.send(Message::text(line)).await.map_err(broken)?;
            }
            if reader.read_buf(&mut buffer).await? == 0 {
                return sink.close().await.map_err(broken);
            }
        }
    };
    let come = async {
        while let Some(message) = source.next().await {
            let line = match message.map_err(broken)? {
                Message::Text(text) => text.as_bytes().to_vec(),
                Message::Binary(data) => data.to_vec(),
                Message::Close(_) => break,
                _ => continue,
            };
            // One message is one line, whatever somebody put into it.
            let end = line.iter().position(|byte| matches!(byte, b'\r' | b'\n')).unwrap_or(line.len());
            writer.write_all(&line[..end]).await?;
            writer.write_all(b"\r\n").await?;
        }
        Ok(())
    };
    tokio::select! {
        ended = out => ended,
        ended = come => ended,
    }
}
