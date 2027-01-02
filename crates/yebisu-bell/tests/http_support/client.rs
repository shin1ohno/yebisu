//! An HTTPS client that trusts one certificate authority by its fingerprint and
//! nothing else, as the apps do. It writes HTTP by hand, so tests can also send
//! what no honest client would.

use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme,
    client::{
        WebPkiServerVerifier,
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    },
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use serde_json::Value;
use std::{
    io,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::TcpStream,
};
use tokio_rustls::{TlsConnector, client::TlsStream};
use yebisu_bell::tls::provider;
use yebisu_bell_core::framed::sha256;

#[derive(Debug)]
struct Pinned([u8; 32]);

impl Pinned {
    fn verifier(
        &self,
        chain: &[CertificateDer<'_>],
    ) -> Result<Arc<WebPkiServerVerifier>, rustls::Error> {
        let authority = chain
            .iter()
            .find(|certificate| sha256(certificate) == self.0)
            .ok_or(CertificateError::UnknownIssuer)?;
        let mut roots = RootCertStore::empty();
        roots.add(authority.clone().into_owned())?;
        WebPkiServerVerifier::builder_with_provider(Arc::new(roots), Arc::new(provider()))
            .build()
            .map_err(|error| rustls::Error::General(error.to_string()))
    }
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        self.verifier(chain)?
            .verify_server_cert(leaf, chain, name, ocsp, now)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = provider().signature_verification_algorithms;
        rustls::crypto::verify_tls12_signature(message, certificate, signature, &algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = provider().signature_verification_algorithms;
        rustls::crypto::verify_tls13_signature(message, certificate, signature, &algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

pub struct Reply {
    pub status: u16,
    pub head: String,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }

    /// The word of a refusal, after checking that it has the one shape.
    pub fn error(&self) -> String {
        let json = self.json();
        let word = json["error"].as_str().unwrap().to_owned();
        assert_eq!(json, serde_json::json!({ "v": 1, "error": word }));
        word
    }

    pub fn ok(&self) -> Value {
        assert_eq!(self.status, 200, "{}", String::from_utf8_lossy(&self.body));
        self.json()
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }
}

#[derive(Clone)]
pub struct Client {
    address: SocketAddr,
    /// The address the certificate must name.
    pub dialled: IpAddr,
    config: Arc<ClientConfig>,
}

impl Client {
    pub fn new(address: SocketAddr, fingerprint: [u8; 32]) -> Self {
        Self::with(address, fingerprint, rustls::DEFAULT_VERSIONS)
    }

    pub fn with(
        address: SocketAddr,
        fingerprint: [u8; 32],
        versions: &[&'static rustls::SupportedProtocolVersion],
    ) -> Self {
        let config = ClientConfig::builder_with_provider(Arc::new(provider()))
            .with_protocol_versions(versions)
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Pinned(fingerprint)))
            .with_no_client_auth();
        Self {
            address,
            dialled: address.ip(),
            config: Arc::new(config),
        }
    }

    pub async fn connect(&self) -> io::Result<Connection> {
        Ok(Connection {
            stream: self.stream().await?,
            left: Vec::new(),
        })
    }

    /// A connection for something else than HTTP requests.
    pub async fn stream(&self) -> io::Result<TlsStream<TcpStream>> {
        let tcp = TcpStream::connect(self.address).await?;
        tcp.set_nodelay(true)?;
        let name = ServerName::IpAddress(self.dialled.into());
        TlsConnector::from(self.config.clone())
            .connect(name, tcp)
            .await
    }

    /// One request on a connection of its own.
    pub async fn send(&self, method: &str, path: &str, bearer: Option<&str>, body: &[u8]) -> Reply {
        let mut connection = self.connect().await.unwrap();
        connection.request(method, path, bearer, body).await
    }

    pub async fn get(&self, path: &str, bearer: &str) -> Reply {
        self.send("GET", path, Some(bearer), b"").await
    }

    pub async fn post(&self, path: &str, body: &Value) -> Reply {
        self.send("POST", path, None, body.to_string().as_bytes())
            .await
    }

    pub async fn post_as(&self, path: &str, bearer: &str, body: &Value) -> Reply {
        self.send("POST", path, Some(bearer), body.to_string().as_bytes())
            .await
    }
}

pub struct Connection {
    stream: TlsStream<TcpStream>,
    left: Vec<u8>,
}

impl Connection {
    pub async fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.stream.write_all(bytes).await?;
        self.stream.flush().await
    }

    pub async fn request(
        &mut self,
        method: &str,
        path: &str,
        bearer: Option<&str>,
        body: &[u8],
    ) -> Reply {
        let bearer = bearer.map_or_else(String::new, |token| {
            format!("Authorization: Bearer {token}\r\n")
        });
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: hub\r\n{bearer}Content-Length: {}\r\n\r\n",
            body.len()
        );
        self.write(&[head.as_bytes(), body].concat()).await.unwrap();
        self.reply().await.unwrap()
    }

    /// Reads one reply; an error when the server closed the connection.
    pub async fn reply(&mut self) -> io::Result<Reply> {
        let reading = tokio::time::timeout(Duration::from_secs(30), self.read_reply());
        reading.await.expect("no reply within 30 seconds")
    }

    async fn read_reply(&mut self) -> io::Result<Reply> {
        let end = loop {
            if let Some(end) = self.left.windows(4).position(|four| four == b"\r\n\r\n") {
                break end;
            }
            self.more().await?;
        };
        let head = String::from_utf8(self.left[..end].to_vec()).unwrap();
        self.left.drain(..end + 4);
        let mut reply = Reply {
            status: head.split(' ').nth(1).unwrap().parse().unwrap(),
            head,
            body: Vec::new(),
        };
        let length: usize = reply.header("content-length").unwrap().parse().unwrap();
        while self.left.len() < length {
            self.more().await?;
        }
        reply.body = self.left.drain(..length).collect();
        Ok(reply)
    }

    async fn more(&mut self) -> io::Result<()> {
        let mut bytes = [0; 8192];
        match self.stream.read(&mut bytes).await? {
            0 => Err(io::ErrorKind::UnexpectedEof.into()),
            count => {
                self.left.extend_from_slice(&bytes[..count]);
                Ok(())
            }
        }
    }

    /// Waits until the server closes the connection without another byte.
    pub async fn closed(&mut self) -> bool {
        let mut byte = [0];
        let reading = tokio::time::timeout(Duration::from_secs(10), self.stream.read(&mut byte));
        !matches!(reading.await, Ok(Ok(1..)) | Err(_))
    }
}
