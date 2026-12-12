//! A simulated printer: raw TCP, a hand-written HTTP upgrade and WebSocket
//! framing, so that tests control every byte the server sees and check every
//! byte it returns the way the firmware would.

use std::net::SocketAddr;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use sha1::{Digest, Sha1};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const READ_TIMEOUT: Duration = Duration::from_secs(5);

pub const OP_CONTINUATION: u8 = 0x0;
pub const OP_TEXT: u8 = 0x1;
pub const OP_BINARY: u8 = 0x2;
pub const OP_CLOSE: u8 = 0x8;
pub const OP_PING: u8 = 0x9;
pub const OP_PONG: u8 = 0xA;

/// What the printer sends in the upgrade request.
#[derive(Clone)]
pub struct Request {
    pub fingerprint: Option<String>,
    pub token: Option<String>,
    pub protocol: Option<String>,
    pub key: String,
    pub upgrade: bool,
}

impl Request {
    pub fn new(fingerprint: &str, token: &str) -> Self {
        Self {
            fingerprint: Some(fingerprint.chars().take(16).collect()),
            token: Some(token.to_owned()),
            protocol: Some("prusa-connect".to_owned()),
            key: STANDARD.encode(rand_bytes::<16>()),
            upgrade: true,
        }
    }

    fn render(&self, host: &str) -> String {
        let mut s = format!(
            "GET /p/ws HTTP/1.1\r\nHost: {host}\r\nConnection: upgrade\r\n\
             User-Agent-Printer: 1.4.0\r\nUser-Agent-Version: 8.0.3+17111\r\n"
        );
        if let Some(f) = &self.fingerprint {
            s += &format!("Fingerprint: {f}\r\n");
        }
        if let Some(t) = &self.token {
            s += &format!("Token: {t}\r\n");
        }
        if self.upgrade {
            s += &format!(
                "Upgrade: websocket\r\nSec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\n",
                self.key
            );
        }
        if let Some(p) = &self.protocol {
            s += &format!("Sec-WebSocket-Protocol: {p}\r\n");
        }
        s + "\r\n"
    }
}

pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug)]
pub struct Frame {
    pub fin: bool,
    pub opcode: u8,
    pub payload: Vec<u8>,
}

pub struct SimPrinter {
    stream: TcpStream,
    buf: Vec<u8>,
}

fn rand_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).unwrap();
    b
}

/// Sends the request and reads the response head. Returns the stream and any
/// bytes already read after the head.
async fn exchange(addr: SocketAddr, req: &Request) -> (HttpResponse, TcpStream, Vec<u8>) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(req.render(&addr.to_string()).as_bytes())
        .await
        .unwrap();
    let mut buf = Vec::new();
    let head_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        let mut chunk = [0u8; 1024];
        let n = timeout(READ_TIMEOUT, stream.read(&mut chunk))
            .await
            .expect("timed out reading the response")
            .unwrap();
        assert!(n > 0, "connection closed before the response head");
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8(buf[..head_end].to_vec()).unwrap();
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .unwrap()
        .split(' ')
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let headers = lines
        .filter(|l| !l.is_empty())
        .map(|l| {
            let (k, v) = l.split_once(':').unwrap();
            (k.trim().to_owned(), v.trim().to_owned())
        })
        .collect();
    let rest = buf.split_off(head_end);
    let mut response = HttpResponse {
        status,
        headers,
        body: Vec::new(),
    };
    // Plain (non-upgrade) answers here have an empty or short body.
    if status != 101 {
        let want = response
            .header("content-length")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        let mut body = rest;
        while body.len() < want {
            let mut chunk = [0u8; 1024];
            let n = timeout(READ_TIMEOUT, stream.read(&mut chunk))
                .await
                .unwrap()
                .unwrap();
            if n == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..n]);
        }
        response.body = body;
        return (response, stream, Vec::new());
    }
    (response, stream, rest)
}

/// Performs the request and returns the response, for rejected handshakes.
pub async fn request(addr: SocketAddr, req: &Request) -> HttpResponse {
    exchange(addr, req).await.0
}

/// Sends one plain HTTP/1.1 request and reads the whole answer. Used for
/// `/p/register`, which is ordinary request/response, not WebSocket.
pub async fn http(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> HttpResponse {
    let mut raw = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n");
    for (name, value) in headers {
        raw += &format!("{name}: {value}\r\n");
    }
    if let Some(body) = body {
        raw += &format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        );
    }
    raw += "\r\n";
    if let Some(body) = body {
        raw += body;
    }

    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream.write_all(raw.as_bytes()).await.unwrap();
    let mut bytes = Vec::new();
    loop {
        let mut chunk = [0u8; 4096];
        let read = timeout(READ_TIMEOUT, stream.read(&mut chunk))
            .await
            .expect("timed out reading the response")
            .unwrap();
        if read == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..read]);
    }
    parse_response(&bytes)
}

fn parse_response(bytes: &[u8]) -> HttpResponse {
    let head_end = bytes
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|pos| pos + 4)
        .unwrap_or(bytes.len());
    let head = String::from_utf8(bytes[..head_end].to_vec()).unwrap();
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .and_then(|code| code.parse().ok())
        .expect("a status line");
    let headers = lines
        .filter(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
        .collect();
    HttpResponse {
        status,
        headers,
        body: bytes[head_end.min(bytes.len())..].to_vec(),
    }
}

impl SimPrinter {
    /// Connects and checks the `101` the way the firmware does: all four
    /// headers, and a correct `Sec-WebSocket-Accept`.
    pub async fn connect(addr: SocketAddr, fingerprint: &str, token: &str) -> Self {
        Self::connect_with(addr, &Request::new(fingerprint, token)).await
    }

    pub async fn connect_with(addr: SocketAddr, req: &Request) -> Self {
        let (response, stream, rest) = exchange(addr, req).await;
        assert_eq!(response.status, 101, "upgrade refused: {}", response.status);
        let upgrade = response.header("upgrade").expect("Upgrade header");
        assert!(upgrade.eq_ignore_ascii_case("websocket"));
        let connection = response.header("connection").expect("Connection header");
        assert!(connection.to_ascii_lowercase().contains("upgrade"));
        let expected = STANDARD.encode(Sha1::digest(format!("{}{GUID}", req.key)));
        assert_eq!(
            response.header("sec-websocket-accept"),
            Some(expected.as_str())
        );
        assert_eq!(
            response.header("sec-websocket-protocol"),
            Some("prusa-connect")
        );
        assert!(
            response.header("sec-websocket-extensions").is_none(),
            "the server must not negotiate extensions"
        );
        Self { stream, buf: rest }
    }

    /// Sends one masked frame.
    pub async fn send_frame(&mut self, opcode: u8, fin: bool, payload: &[u8]) {
        let mask = rand_bytes::<4>();
        let mut out = vec![(u8::from(fin) << 7) | opcode];
        match payload.len() {
            n if n < 126 => out.push(0x80 | n as u8),
            n if n <= 0xffff => {
                out.push(0x80 | 126);
                out.extend_from_slice(&(n as u16).to_be_bytes());
            }
            n => {
                out.push(0x80 | 127);
                out.extend_from_slice(&(n as u64).to_be_bytes());
            }
        }
        out.extend_from_slice(&mask);
        out.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        self.stream.write_all(&out).await.unwrap();
    }

    pub async fn send_text(&mut self, text: &str) {
        self.send_frame(OP_TEXT, true, text.as_bytes()).await;
    }

    /// Sends a message as a Text frame followed by Continuation frames of at
    /// most `chunk` bytes each, as the firmware does for 512-byte slices. An
    /// optional control frame may be sent after fragment `i`: `(opcode,
    /// payload)`.
    pub async fn send_fragmented_with(
        &mut self,
        text: &str,
        chunk: usize,
        interleave: impl Fn(usize) -> Option<(u8, Vec<u8>)>,
    ) {
        let bytes = text.as_bytes();
        let parts: Vec<&[u8]> = bytes.chunks(chunk).collect();
        for (i, part) in parts.iter().enumerate() {
            let opcode = if i == 0 { OP_TEXT } else { OP_CONTINUATION };
            self.send_frame(opcode, i + 1 == parts.len(), part).await;
            if let Some((op, payload)) = interleave(i) {
                self.send_frame(op, true, &payload).await;
            }
        }
    }

    /// Reads one frame. Checks what the firmware checks: no mask, no RSV
    /// bits, 16-bit length form.
    pub async fn recv_frame(&mut self) -> Option<Frame> {
        let header = self.read_exact(2).await?;
        assert_eq!(header[0] & 0x70, 0, "server set RSV bits");
        assert_eq!(header[1] & 0x80, 0, "server masked a frame");
        let len = match header[1] & 0x7f {
            126 => u16::from_be_bytes(self.read_exact(2).await?.try_into().unwrap()) as usize,
            127 => panic!("server used the 64-bit length form"),
            n => n as usize,
        };
        let payload = self.read_exact(len).await?;
        Some(Frame {
            fin: header[0] & 0x80 != 0,
            opcode: header[0] & 0x0f,
            payload,
        })
    }

    /// Reads frames until one that is not a Ping, answering Pings.
    pub async fn recv_data(&mut self) -> Option<Frame> {
        loop {
            let frame = self.recv_frame().await?;
            if frame.opcode == OP_PING {
                self.send_frame(OP_PONG, true, &frame.payload).await;
                continue;
            }
            return Some(frame);
        }
    }

    /// True when the server ends the connection: a Close frame or EOF.
    pub async fn expect_closed(&mut self) {
        loop {
            match self.recv_frame().await {
                None => return,
                Some(f) if f.opcode == OP_CLOSE => return,
                Some(_) => continue,
            }
        }
    }

    async fn read_exact(&mut self, n: usize) -> Option<Vec<u8>> {
        while self.buf.len() < n {
            let mut chunk = [0u8; 4096];
            let read = timeout(READ_TIMEOUT, self.stream.read(&mut chunk))
                .await
                .expect("timed out waiting for the server")
                .unwrap_or(0);
            if read == 0 {
                return None;
            }
            self.buf.extend_from_slice(&chunk[..read]);
        }
        Some(self.buf.drain(..n).collect())
    }
}
