//! HTTP, as much of it as files need.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use ferrix_network::{ConnectError, Endpoint, Proxy, TlsPolicy, connect};
use http_body_util::BodyExt as _;
use hyper::body::{Body, Frame, Incoming, SizeHint};
use hyper::header::{AUTHORIZATION, CONTENT_TYPE, HOST, LOCATION, USER_AGENT};
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::time::timeout;
use url::{Host, Url};

/// How much is handed over at once; the progress moves in such steps.
const PIECE: usize = 64 * 1024;
/// How long nothing may happen.
const SILENCE: Duration = Duration::from_secs(60);
const REDIRECTS: usize = 4;

/// Why a file did not get through.
#[derive(Debug, thiserror::Error)]
pub enum TransferError {
    #[error("this is no address of a file")]
    Address,
    /// Files and passwords do not go over the network without encryption.
    #[error("the connection would not be encrypted")]
    Plaintext,
    #[error(transparent)]
    Connect(#[from] ConnectError),
    #[error("the connection was lost: {0}")]
    Lost(String),
    /// The server answered, but did not do it.
    #[error("{text} ({status})")]
    Refused { status: u16, text: String },
    #[error("the file is too large")]
    TooLarge,
    #[error("the server did not answer in time")]
    Timeout,
}

impl From<hyper::Error> for TransferError {
    fn from(error: hyper::Error) -> Self {
        Self::Lost(error.to_string())
    }
}

/// How to reach servers with files.
#[derive(Debug, Clone)]
pub struct Transport {
    pub policy: TlsPolicy,
    /// The host the pin and the certificates in `policy` are for. Others are
    /// checked as usual, and do not get to see a client certificate.
    pub host: String,
    /// The way to all of them.
    pub proxy: Option<Proxy>,
    pub limit: Duration,
}

impl Transport {
    async fn open(
        &self,
        url: &Url,
    ) -> Result<TokioIo<Patient<Box<dyn ferrix_network::Stream>>>, TransferError> {
        let host = url.host_str().ok_or(TransferError::Address)?.to_owned();
        let port = url.port_or_known_default().ok_or(TransferError::Address)?;
        let tls = match url.scheme() {
            "https" if host.eq_ignore_ascii_case(&self.host) => Some(self.policy.clone()),
            "https" => Some(TlsPolicy { pin: None, client_certificate: None, ..self.policy.clone() }),
            "http" if is_here(url) => None,
            "http" => return Err(TransferError::Plaintext),
            _ => return Err(TransferError::Address),
        };
        // No proxy reaches what is on this device.
        let proxy = self.proxy.clone().filter(|_| !is_here(url));
        let stream = connect(&Endpoint { host, port, tls, proxy, web: None }, self.limit).await?.stream;
        Ok(TokioIo::new(Patient { stream, deaf: false }))
    }

    async fn send<B>(&self, url: &Url, request: Request<B>) -> Result<Response<Incoming>, TransferError>
    where
        B: Body<Data = Bytes> + Send + Unpin + 'static,
        B::Error: std::error::Error + Send + Sync + 'static,
    {
        let io = self.open(url).await?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(io).await?;
        tokio::spawn(async move {
            if let Err(error) = connection.await {
                tracing::debug!("a connection for a file ended: {error}");
            }
        });
        Ok(sender.send_request(request).await?)
    }

    /// Fetches a file of at most `limit` bytes. Addresses that lead elsewhere
    /// are followed when `elsewhere` allows that.
    ///
    /// # Errors
    ///
    /// See [`TransferError`].
    pub async fn get(&self, address: &str, limit: usize, elsewhere: bool) -> Result<Vec<u8>, TransferError> {
        let mut url = Url::parse(address).map_err(|_| TransferError::Address)?;
        for _ in 0..REDIRECTS {
            url.set_fragment(None);
            let request = head(Method::GET, &url)?
                .body(http_body_util::Empty::new())
                .map_err(|_| TransferError::Address)?;
            let response = timeout(self.limit + SILENCE, self.send(&url, request))
                .await
                .map_err(|_| TransferError::Timeout)??;
            if response.status().is_redirection() && elsewhere {
                let next = response.headers().get(LOCATION).and_then(|v| v.to_str().ok());
                let next = next.and_then(|next| url.join(next).ok()).ok_or(TransferError::Address)?;
                // What is public may lead to what is not.
                if is_here(&next) && !is_here(&url) {
                    return Err(TransferError::Address);
                }
                url = next;
                continue;
            }
            if response.status() != StatusCode::OK {
                return Err(refused(response).await);
            }
            return read(response.into_body(), limit).await;
        }
        Err(TransferError::Address)
    }

    /// Uploads a file and gives its address. `progress` is told how many bytes
    /// are gone.
    ///
    /// # Errors
    ///
    /// See [`TransferError`].
    pub async fn post(
        &self,
        address: &str,
        authorization: &str,
        mime: &str,
        body: Vec<u8>,
        progress: impl Fn(usize) + Send + Sync + Unpin + 'static,
    ) -> Result<String, TransferError> {
        let url = Url::parse(address).map_err(|_| TransferError::Address)?;
        let request = head(Method::POST, &url)?
            .header(AUTHORIZATION, authorization)
            .header(CONTENT_TYPE, mime)
            .body(Pieces { rest: Bytes::from(body), sent: 0, progress })
            .map_err(|_| TransferError::Address)?;
        let response = self.send(&url, request).await?;
        if response.status() != StatusCode::CREATED {
            return Err(refused(response).await);
        }
        let place = response.headers().get(LOCATION).and_then(|v| v.to_str().ok()).map(str::to_owned);
        let place = match place {
            Some(place) => place,
            None => String::from_utf8_lossy(&read(response.into_body(), 4096).await?).trim().to_owned(),
        };
        Ok(url.join(&place).map_err(|_| TransferError::Address)?.into())
    }

    /// Deletes an own file.
    ///
    /// # Errors
    ///
    /// See [`TransferError`].
    pub async fn delete(&self, address: &str, authorization: &str) -> Result<(), TransferError> {
        let url = Url::parse(address).map_err(|_| TransferError::Address)?;
        let request = head(Method::DELETE, &url)?
            .header(AUTHORIZATION, authorization)
            .body(http_body_util::Empty::new())
            .map_err(|_| TransferError::Address)?;
        let response =
            timeout(SILENCE, self.send(&url, request)).await.map_err(|_| TransferError::Timeout)??;
        if response.status().is_success() { Ok(()) } else { Err(refused(response).await) }
    }
}

/// Whether two addresses are on the same server.
#[must_use]
pub fn same_origin(one: &str, other: &str) -> bool {
    match (Url::parse(one), Url::parse(other)) {
        (Ok(one), Ok(other)) => one.origin().is_tuple() && one.origin() == other.origin(),
        _ => false,
    }
}

/// Whether an address is on this very device.
fn is_here(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

fn head(method: Method, url: &Url) -> Result<hyper::http::request::Builder, TransferError> {
    let host = url.host_str().ok_or(TransferError::Address)?;
    let host = url.port().map_or_else(|| host.to_owned(), |port| format!("{host}:{port}"));
    let path = url.query().map_or_else(|| url.path().to_owned(), |query| format!("{}?{query}", url.path()));
    // No cookies, and nothing that says where the address was found.
    Ok(Request::builder().method(method).uri(path).header(HOST, host).header(USER_AGENT, "Ferrix"))
}

async fn refused(response: Response<Incoming>) -> TransferError {
    let status = response.status().as_u16();
    let text = read(response.into_body(), 4096).await.unwrap_or_default();
    let text: String =
        String::from_utf8_lossy(&text).trim().chars().filter(|c| !c.is_control()).take(300).collect();
    // A page for browsers says nothing in a line.
    let text = if text.starts_with('<') { String::new() } else { text };
    TransferError::Refused { status, text }
}

async fn read(mut body: Incoming, limit: usize) -> Result<Vec<u8>, TransferError> {
    if body.size_hint().lower() > limit as u64 {
        return Err(TransferError::TooLarge);
    }
    let mut out = Vec::new();
    while let Some(frame) = timeout(SILENCE, body.frame()).await.map_err(|_| TransferError::Timeout)? {
        if let Ok(data) = frame?.into_data() {
            if out.len() + data.len() > limit {
                return Err(TransferError::TooLarge);
            }
            out.extend_from_slice(&data);
        }
    }
    Ok(out)
}

/// A connection that still hears a server that stopped listening.
///
/// A server that does not want a file answers and closes the connection
/// without reading the rest. Writing fails then, but the answer is there and
/// says why. So a failed write is kept quiet, and reading decides: it finds the
/// answer or the end of the connection.
struct Patient<S> {
    stream: S,
    deaf: bool,
}

impl<S> Patient<S> {
    /// What became of a write that would have been worth `all`.
    fn heard<T>(&mut self, written: Poll<io::Result<T>>, all: T) -> Poll<io::Result<T>> {
        match written {
            Poll::Ready(Err(error)) => {
                tracing::debug!("the server takes nothing more: {error}");
                self.deaf = true;
                Poll::Ready(Ok(all))
            }
            other => other,
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Patient<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Patient<S> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        if self.deaf {
            return Poll::Ready(Ok(buf.len()));
        }
        let written = Pin::new(&mut self.stream).poll_write(cx, buf);
        self.heard(written, buf.len())
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if self.deaf {
            return Poll::Ready(Ok(()));
        }
        let flushed = Pin::new(&mut self.stream).poll_flush(cx);
        self.heard(flushed, ())
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

/// A body that tells how much of it is gone.
struct Pieces<F> {
    rest: Bytes,
    sent: usize,
    progress: F,
}

impl<F: Fn(usize) + Unpin> Body for Pieces<F> {
    type Data = Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        if self.rest.is_empty() {
            return Poll::Ready(None);
        }
        let size = self.rest.len().min(PIECE);
        let piece = self.rest.split_to(size);
        self.sent += size;
        (self.progress)(self.sent);
        Poll::Ready(Some(Ok(Frame::data(piece))))
    }

    fn is_end_stream(&self) -> bool {
        self.rest.is_empty()
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.rest.len() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_servers_apart() {
        assert!(same_origin("https://a.b/x", "https://A.b:443/y"));
        assert!(!same_origin("https://a.b/x", "http://a.b/x"));
        assert!(!same_origin("https://a.b/x", "https://a.b.evil/x"));
        assert!(!same_origin("data:x", "data:x"));
    }

    #[tokio::test]
    async fn no_passwords_without_encryption() {
        let transport = Transport {
            policy: TlsPolicy::default(),
            host: String::new(),
            proxy: None,
            limit: Duration::from_secs(1),
        };
        let result = transport.post("http://192.0.2.1/upload", "Basic x", "a/b", vec![1], |_| {}).await;
        assert!(matches!(result, Err(TransferError::Plaintext)), "{result:?}");
        assert!(matches!(transport.get("file:///etc/passwd", 9, true).await, Err(TransferError::Address)));
    }

    #[tokio::test]
    async fn hears_why_a_file_is_not_wanted() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let (stream, mut server) = tokio::io::duplex(1000);
        server.write_all(b"HTTP/1.1 413 No").await.unwrap();
        drop(server);
        let mut stream = Patient { stream, deaf: false };
        // The rest of the file goes nowhere, and the answer is still there.
        stream.write_all(&[1; 3000]).await.unwrap();
        stream.flush().await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        assert_eq!(answer, "HTTP/1.1 413 No");
    }
}
