//! HTTPS as a device speaks it: the hub's own certificate authority, pinned by
//! the fingerprint of the pairing code.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt as _, Full, Limited};
use hyper::body::Bytes;
use hyper::client::conn::http1::{self, SendRequest};
use hyper::{Method, Request};
use hyper_util::rt::TokioIo;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::verify_server_cert_signed_by_trust_anchor;
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme,
};
use serde_json::Value;
use tokio::net::TcpStream;
use tokio::task::JoinHandle;
use tokio_rustls::TlsConnector;

use crate::wire::frame::sha256;
use crate::{Error, Result};

/// Larger than any answer the contract allows, so that a too long one is seen
/// as too long and not as cut.
const LONGEST: usize = 1024 * 1024;

pub struct Client {
    address: SocketAddr,
    tls: TlsConnector,
    limit: Duration,
}

/// A connection that is ready to send, so that two devices can press at the
/// same instant without a handshake in between.
pub struct Ready {
    sender: SendRequest<Full<Bytes>>,
    driver: JoinHandle<()>,
    limit: Duration,
}

impl Drop for Ready {
    fn drop(&mut self) {
        self.driver.abort();
    }
}

pub struct Call<'a> {
    pub method: Method,
    pub path: &'a str,
    pub bearer: Option<&'a str>,
    pub body: Vec<u8>,
}

impl<'a> Call<'a> {
    pub fn get(path: &'a str) -> Self {
        Self {
            method: Method::GET,
            path,
            bearer: None,
            body: Vec::new(),
        }
    }

    pub fn send(method: Method, path: &'a str, body: Vec<u8>) -> Self {
        Self {
            method,
            path,
            bearer: None,
            body,
        }
    }

    pub fn post(path: &'a str, body: Vec<u8>) -> Self {
        Self::send(Method::POST, path, body)
    }

    pub fn bearer(mut self, token: Option<&'a str>) -> Self {
        self.bearer = token;
        self
    }
}

pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn json(&self) -> Option<Value> {
        serde_json::from_slice(&self.body).ok()
    }
}

impl Client {
    /// `pin` is SHA-256 of the authority's certificate or of its public key.
    /// `None` accepts every certificate; it is used only to see whether the
    /// program is up, and nothing secret is sent then.
    pub fn new(address: SocketAddr, pin: Option<[u8; 32]>, limit: Duration) -> Result<Self> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = ClientConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Pinned { pin, provider }))
            .with_no_client_auth();
        Ok(Self {
            address,
            tls: TlsConnector::from(Arc::new(config)),
            limit,
        })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub async fn ready(&self) -> Result<Ready> {
        let open = async {
            let io = |action, source| Error::Io { action, source };
            let tcp = TcpStream::connect(self.address)
                .await
                .map_err(|source| io("connect to the program", source))?;
            tcp.set_nodelay(true)
                .map_err(|source| io("set up a connection", source))?;
            let name = ServerName::IpAddress(self.address.ip().into());
            let tls = self.tls.connect(name, tcp).await.map_err(|source| {
                match source.get_ref().and_then(|e| e.downcast_ref()) {
                    Some(rustls::Error::InvalidCertificate(_)) => Error::Pin,
                    _ => io("finish the TLS handshake", source),
                }
            })?;
            let (sender, connection) = http1::handshake(TokioIo::new(tls)).await?;
            let driver = tokio::spawn(async move {
                // The request that uses this connection reports the failure.
                let _ = connection.await;
            });
            Ok(Ready {
                sender,
                driver,
                limit: self.limit,
            })
        };
        within(self.limit, "opening a connection", open).await
    }

    pub async fn call(&self, call: Call<'_>) -> Result<Reply> {
        self.ready().await?.call(call).await
    }
}

impl Ready {
    pub async fn call(mut self, call: Call<'_>) -> Result<Reply> {
        let mut request = Request::builder()
            .method(call.method)
            .uri(call.path)
            .header("host", "yebisu-bell")
            .header("content-type", "application/json");
        if let Some(token) = call.bearer {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        let request = request.body(Full::new(Bytes::from(call.body)))?;
        let exchange = async {
            let response = self.sender.send_request(request).await?;
            let status = response.status().as_u16();
            let body = Limited::new(response.into_body(), LONGEST)
                .collect()
                .await
                .map_err(|_| Error::TooLong(LONGEST))?
                .to_bytes()
                .to_vec();
            Ok(Reply { status, body })
        };
        within(self.limit, "an HTTP call", exchange).await
    }
}

pub async fn within<T>(
    limit: Duration,
    what: &'static str,
    work: impl Future<Output = Result<T>>,
) -> Result<T> {
    tokio::time::timeout(limit, work)
        .await
        .map_err(|_| Error::Timeout {
            what,
            seconds: limit.as_secs(),
        })?
}

#[derive(Debug)]
struct Pinned {
    pin: Option<[u8; 32]>,
    provider: Arc<CryptoProvider>,
}

impl Pinned {
    fn matches(&self, certificate: &CertificateDer<'_>, pin: &[u8; 32]) -> bool {
        sha256(certificate) == *pin
            || ParsedCertificate::try_from(certificate)
                .is_ok_and(|parsed| sha256(&parsed.subject_public_key_info()) == *pin)
    }
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        let Some(pin) = &self.pin else {
            return Ok(ServerCertVerified::assertion());
        };
        if self.matches(end_entity, pin) {
            return Ok(ServerCertVerified::assertion());
        }
        let refused = rustls::Error::InvalidCertificate(CertificateError::UnknownIssuer);
        let authority = intermediates
            .iter()
            .find(|certificate| self.matches(certificate, pin))
            .ok_or(refused)?;
        let mut roots = RootCertStore::empty();
        roots.add(authority.clone())?;
        verify_server_cert_signed_by_trust_anchor(
            &ParsedCertificate::try_from(end_entity)?,
            &roots,
            intermediates,
            now,
            self.provider.signature_verification_algorithms.all,
        )?;
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls12_signature(message, cert, dss, algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, cert, dss, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}
