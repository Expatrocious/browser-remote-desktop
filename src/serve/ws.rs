//! WebSocket (RFC 6455), as much as a server needs: the handshake's answer, reading and writing messages. No extensions:
//! pictures are compressed already, and the rest is tiny.

use crate::util::base64;
use bytes::{Buf as _, BytesMut};
use std::io::{Error, ErrorKind, Result};
use tokio::io::{AsyncRead, AsyncReadExt as _};

/// Nobody sends us more than this at once.
const MOST: usize = 4 << 20;

#[derive(Debug, PartialEq)]
pub enum Message {
    Text(String),
    Bytes(Vec<u8>),
    Ping(Vec<u8>),
    Pong,
    Close,
}

/// What the server answers to `Sec-WebSocket-Key`.
pub fn accept(key: &str) -> String {
    let mut both = key.trim().as_bytes().to_vec();
    both.extend_from_slice(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    base64(ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, &both).as_ref())
}

pub const TEXT: u8 = 1;
pub const BYTES: u8 = 2;
pub const CLOSE: u8 = 8;
pub const PING: u8 = 9;
pub const PONG: u8 = 10;

/// Appends one whole message.
pub fn put(out: &mut Vec<u8>, kind: u8, data: &[&[u8]]) {
    let len: usize = data.iter().map(|d| d.len()).sum();
    out.push(0x80 | kind);
    match len {
        0..126 => out.push(len as u8),
        126..65536 => {
            out.push(126);
            out.extend_from_slice(&(len as u16).to_be_bytes());
        }
        _ => {
            out.push(127);
            out.extend_from_slice(&(len as u64).to_be_bytes());
        }
    }
    for d in data {
        out.extend_from_slice(d);
    }
}

pub struct Reader<R> {
    from: R,
    buf: BytesMut,
    /// the parts of a message that came in several frames
    parts: Option<(u8, Vec<u8>)>,
}

fn odd(why: &str) -> Error {
    Error::new(ErrorKind::InvalidData, why)
}

impl<R: AsyncRead + Unpin> Reader<R> {
    pub fn new(from: R) -> Reader<R> {
        Reader { from, buf: BytesMut::with_capacity(16 * 1024), parts: None }
    }

    /// A whole frame at the start of the buffer: its first byte, where its data begins, how long it is, and its mask.
    fn frame(&self) -> Result<Option<(u8, usize, usize, [u8; 4])>> {
        let b = &self.buf[..];
        if b.len() < 2 {
            return Ok(None);
        }
        if b[0] & 0x70 != 0 || b[1] & 0x80 == 0 {
            return Err(odd("a frame no browser would send"));
        }
        let (at, len) = match b[1] & 0x7f {
            126 if b.len() < 4 => return Ok(None),
            126 => (4, u16::from_be_bytes([b[2], b[3]]) as u64),
            127 if b.len() < 10 => return Ok(None),
            127 => (10, u64::from_be_bytes(b[2..10].try_into().expect("eight bytes"))),
            n => (2, n as u64),
        };
        if len > MOST as u64 {
            return Err(odd("a message that is too long"));
        }
        if b.len() < at + 4 + len as usize {
            return Ok(None);
        }
        Ok(Some((b[0], at + 4, len as usize, b[at..at + 4].try_into().expect("four bytes"))))
    }

    /// The next message; an error when the line is closed. It may be dropped while it waits: nothing gets lost.
    pub async fn next(&mut self) -> Result<Message> {
        loop {
            while let Some((first, at, len, mask)) = self.frame()? {
                let mut data = self.buf[at..at + len].to_vec();
                self.buf.advance(at + len);
                for (i, b) in data.iter_mut().enumerate() {
                    *b ^= mask[i & 3];
                }
                let (last, kind) = (first & 0x80 != 0, first & 15);
                if kind >= 8 {
                    if !last || len > 125 {
                        return Err(odd("a broken control frame"));
                    }
                    match kind {
                        CLOSE => return Ok(Message::Close),
                        PING => return Ok(Message::Ping(data)),
                        PONG => return Ok(Message::Pong),
                        _ => return Err(odd("an unknown frame")),
                    }
                }
                match (kind, &mut self.parts) {
                    (0, Some((_, all))) => {
                        if all.len() + data.len() > MOST {
                            return Err(odd("a message that is too long"));
                        }
                        all.extend_from_slice(&data);
                    }
                    (TEXT | BYTES, None) => self.parts = Some((kind, data)),
                    _ => return Err(odd("frames in an odd order")),
                }
                if last && let Some((kind, all)) = self.parts.take() {
                    return Ok(if kind == TEXT { Message::Text(String::from_utf8(all).map_err(|_| odd("text that is none"))?) } else { Message::Bytes(all) });
                }
            }
            if self.from.read_buf(&mut self.buf).await? == 0 {
                return Err(ErrorKind::UnexpectedEof.into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from_browser(first: u8, data: &[u8]) -> Vec<u8> {
        let mut f = Vec::new();
        put(&mut f, 0, &[data]);
        f[0] = first;
        f[1] |= 0x80;
        let at = f.len() - data.len();
        let mask = [1, 2, 3, 250];
        for (i, b) in f[at..].iter_mut().enumerate() {
            *b ^= mask[i & 3];
        }
        f.splice(at..at, mask);
        f
    }

    #[test]
    fn the_answer_from_the_standard() {
        assert_eq!(accept("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    #[tokio::test]
    async fn messages_of_all_sizes_and_in_parts() {
        let big = vec![7u8; 70_000];
        let mut all = from_browser(0x81, b"hello");
        all.extend(from_browser(0x82, &[5; 300]));
        all.extend(from_browser(0x82, &big));
        all.extend(from_browser(0x01, b"one, "));
        all.extend(from_browser(0x89, b"?"));           // a ping may come between the parts
        all.extend(from_browser(0x80, b"two"));
        all.extend(from_browser(0x88, &[]));
        // in crumbs, as a slow line brings them
        let (mut a, b) = tokio::io::duplex(50);
        tokio::spawn(async move {
            for c in all.chunks(37) {
                tokio::io::AsyncWriteExt::write_all(&mut a, c).await.unwrap();
            }
        });
        let mut r = Reader::new(b);
        assert_eq!(r.next().await.unwrap(), Message::Text("hello".into()));
        assert_eq!(r.next().await.unwrap(), Message::Bytes(vec![5; 300]));
        assert_eq!(r.next().await.unwrap(), Message::Bytes(big));
        assert_eq!(r.next().await.unwrap(), Message::Ping(b"?".to_vec()));
        assert_eq!(r.next().await.unwrap(), Message::Text("one, two".into()));
        assert_eq!(r.next().await.unwrap(), Message::Close);
        assert!(r.next().await.is_err());
    }

    #[tokio::test]
    async fn nonsense_ends_it() {
        for bad in [from_browser(0xc1, b"x"), from_browser(0x80, b"x"), from_browser(0x83, b""), from_browser(0x09, b""), vec![0x81, 3, b'a', b'b', b'c'],
                    vec![0x82, 0xff, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]] {
            assert!(Reader::new(&bad[..]).next().await.is_err(), "{bad:?}");
        }
    }
}
