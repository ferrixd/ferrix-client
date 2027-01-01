use std::io;

use tokio::io::{AsyncRead, AsyncReadExt as _};

/// Tags of up to 8191 bytes, and a generous body.
const MAX_LINE: usize = 20 * 1024;

/// Why no line could be read.
#[derive(Debug, thiserror::Error)]
pub enum LineError {
    #[error("the connection was lost: {0}")]
    Io(#[from] io::Error),
    #[error("the server sent a line without an end")]
    TooLong,
}

/// Reads lines with a limit, so that a server cannot fill the memory.
///
/// [`LineReader::next`] can be dropped at any time without losing data.
#[derive(Debug)]
pub struct LineReader<R> {
    reader: R,
    buffer: Vec<u8>,
    /// How much of the buffer has been returned.
    taken: usize,
}

impl<R: AsyncRead + Unpin> LineReader<R> {
    pub const fn new(reader: R) -> Self {
        Self { reader, buffer: Vec::new(), taken: 0 }
    }

    /// A line that has already arrived, without its end.
    pub fn buffered(&mut self) -> Option<Vec<u8>> {
        loop {
            let rest = &self.buffer[self.taken..];
            let end = rest.iter().position(|&b| b == b'\n')?;
            let line = rest[..end].strip_suffix(b"\r").unwrap_or(&rest[..end]).to_vec();
            self.taken += end + 1;
            if !line.is_empty() {
                return Some(line);
            }
        }
    }

    /// The next line, or `None` when the server has closed the connection.
    ///
    /// # Errors
    ///
    /// The connection is broken, or a line is too long.
    pub async fn next(&mut self) -> Result<Option<Vec<u8>>, LineError> {
        loop {
            if let Some(line) = self.buffered() {
                return Ok(Some(line));
            }
            self.buffer.drain(..self.taken);
            self.taken = 0;
            if self.buffer.len() > MAX_LINE {
                return Err(LineError::TooLong);
            }
            if self.reader.read_buf(&mut self.buffer).await? == 0 {
                return Ok(None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reads_lines_with_either_ending() {
        let mut lines = LineReader::new(&b"a b\r\n\r\nc\nrest"[..]);
        assert_eq!(lines.next().await.unwrap().unwrap(), b"a b");
        assert_eq!(lines.buffered().unwrap(), b"c");
        assert_eq!(lines.buffered(), None);
        assert!(lines.next().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn an_endless_line_is_refused() {
        let mut lines = LineReader::new(tokio::io::repeat(b'x'));
        assert!(matches!(lines.next().await, Err(LineError::TooLong)));
    }
}
