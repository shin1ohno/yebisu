//! The link's protocol written out by hand, for a hub or a satellite that does
//! what the real ones never would.

use super::bytes;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use std::{io, net::SocketAddr, path::Path, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _},
    net::{TcpListener, TcpStream},
};
use tokio_rustls::{TlsAcceptor, server::TlsStream};
use yebisu_bell::tls::{Authority, Names, Resolver, server_config};
use yebisu_bell_core::id::HostId;

/// One end of an upgraded connection.
pub struct Raw<S> {
    pub stream: S,
    pub buffer: Vec<u8>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Raw<S> {
    pub async fn say(&mut self, message: &Value) -> io::Result<()> {
        let text = message.to_string();
        let length = u32::try_from(text.len()).unwrap().to_be_bytes();
        let frame = [&length[..], text.as_bytes()].concat();
        self.stream.write_all(&frame).await?;
        self.stream.flush().await
    }

    async fn more(&mut self) -> io::Result<()> {
        let reading = self.stream.read_buf(&mut self.buffer);
        match tokio::time::timeout(Duration::from_secs(20), reading).await {
            Ok(Ok(1..)) => Ok(()),
            Ok(Ok(0)) => Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(Err(error)) => Err(error),
            Err(_) => Err(io::ErrorKind::TimedOut.into()),
        }
    }

    pub async fn hear(&mut self) -> io::Result<Value> {
        loop {
            if let Some(length) = self.buffer.first_chunk::<4>() {
                let end = 4 + u32::from_be_bytes(*length) as usize;
                if self.buffer.len() >= end {
                    let message = serde_json::from_slice(&self.buffer[4..end]).unwrap();
                    self.buffer.drain(..end);
                    return Ok(message);
                }
            }
            self.more().await?;
        }
    }

    /// The next message for which `pick` finds something.
    pub async fn hear_of<T>(&mut self, pick: impl Fn(&Value) -> Option<T>) -> io::Result<T> {
        loop {
            if let Some(found) = pick(&self.hear().await?) {
                return Ok(found);
            }
        }
    }

    pub async fn head(&mut self) -> io::Result<String> {
        loop {
            let end = self.buffer.windows(4).position(|four| four == b"\r\n\r\n");
            if let Some(end) = end {
                let rest = self.buffer.split_off(end + 4);
                let head = std::mem::replace(&mut self.buffer, rest);
                return Ok(String::from_utf8(head).unwrap());
            }
            self.more().await?;
        }
    }

    /// Reads until the other side hangs up.
    pub async fn hung_up(&mut self) -> bool {
        loop {
            match self.hear().await {
                Ok(_) => {}
                Err(error) => return error.kind() != io::ErrorKind::TimedOut,
            }
        }
    }
}

/// A join code that leads to `address`, written as the contract has it.
pub fn code(token: [u8; 32], fingerprint: [u8; 32], address: SocketAddr) -> String {
    let address = address.to_string();
    let parts = [&token[..], &fingerprint, address.as_bytes()].concat();
    format!("yb1.{}", URL_SAFE_NO_PAD.encode(parts))
}

/// The token and the fingerprint of a real code.
pub fn open(code: &str) -> ([u8; 32], [u8; 32]) {
    let bytes = URL_SAFE_NO_PAD.decode(&code[4..]).unwrap();
    (
        bytes[..32].try_into().unwrap(),
        bytes[32..64].try_into().unwrap(),
    )
}

/// A hub that says what a test wants.
pub struct FakeHub {
    pub id: HostId,
    pub address: SocketAddr,
    pub fingerprint: [u8; 32],
    listener: TcpListener,
    acceptor: TlsAcceptor,
}

pub type ToSatellite = Raw<TlsStream<TcpStream>>;

impl FakeHub {
    pub async fn new(folder: &Path) -> Self {
        let authority = Authority::load_or_create(folder).unwrap();
        let here = "127.0.0.1".parse().unwrap();
        let names = Names::new([here], None);
        let resolver = Resolver::issue(&authority, names, std::time::SystemTime::now()).unwrap();
        let resolver = Arc::new(resolver);
        let mut config = server_config(resolver.clone()).unwrap();
        config.cert_resolver = resolver.at(here);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        Self {
            id: HostId::from_bytes(bytes(&"ab".repeat(32))),
            address: listener.local_addr().unwrap(),
            fingerprint: authority.fingerprint(),
            listener,
            acceptor: TlsAcceptor::from(Arc::new(config)),
        }
    }

    /// Takes the next connection up to the satellite's proof.
    pub async fn accept(&self) -> (ToSatellite, Value) {
        loop {
            let (tcp, _) = self.listener.accept().await.unwrap();
            let Ok(stream) = self.acceptor.accept(tcp).await else {
                continue;
            };
            let mut raw = Raw {
                stream,
                buffer: Vec::new(),
            };
            let Ok(head) = raw.head().await else { continue };
            assert!(head.starts_with("GET /v1/link HTTP/1.1\r\n"), "{head}");
            let accepted = b"HTTP/1.1 101 Switching Protocols\r\nConnection: upgrade\r\n\
                             Upgrade: yebisu-bell-link\r\n\r\n";
            raw.stream.write_all(accepted).await.unwrap();
            let nonce = URL_SAFE_NO_PAD.encode([5; 32]);
            let hello = json!({ "v": 1, "hub": self.id, "nonce": nonce });
            raw.say(&hello).await.unwrap();
            if let Ok(proof) = raw.hear().await {
                return (raw, proof);
            }
        }
    }

    pub fn known(&self, devices: &Value) -> Value {
        json!({
            "name": "fake",
            "addresses": [format!("https://{}", self.address)],
            "devices": devices,
        })
    }

    /// The next connection, welcomed with these devices.
    pub async fn welcome(&self, devices: &Value) -> ToSatellite {
        let (mut raw, _) = self.accept().await;
        let welcome = json!({ "at": 1_000, "say": { "welcome": self.known(devices) } });
        raw.say(&welcome).await.unwrap();
        raw
    }

    pub fn code(&self) -> String {
        code([1; 32], self.fingerprint, self.address)
    }
}

/// Opens the way to a real hub up to its greeting.
pub async fn knock(
    address: SocketAddr,
    fingerprint: [u8; 32],
) -> (Raw<impl AsyncRead + AsyncWrite + Unpin>, Value) {
    let client = crate::http_support::Client::new(address, fingerprint);
    let stream = client.stream().await.unwrap();
    let mut raw = Raw {
        stream,
        buffer: Vec::new(),
    };
    let request = b"GET /v1/link HTTP/1.1\r\nHost: hub\r\nConnection: Upgrade\r\n\
                    Upgrade: yebisu-bell-link\r\n\r\n";
    raw.stream.write_all(request).await.unwrap();
    let head = raw.head().await.unwrap();
    assert!(head.starts_with("HTTP/1.1 101 "), "{head}");
    let hello = raw.hear().await.unwrap();
    (raw, hello)
}
