use super::*;
use p256::ecdsa::{Signature, SigningKey, signature::Signer as _};
use rustls::{
    ServerConfig,
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
};
use std::{convert::Infallible, future::pending, sync::Mutex, time::Instant};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

fn address(text: &str) -> SocketAddr {
    text.parse().unwrap()
}

#[test]
fn families_take_turns_and_the_list_is_bounded() {
    let list = |texts: &[&str]| texts.iter().map(|text| address(text)).collect::<Vec<_>>();
    assert_eq!(
        alternate(list(&["[::1]:1", "[::2]:1", "[::3]:1", "1.1.1.1:1"])),
        list(&["[::1]:1", "1.1.1.1:1", "[::2]:1", "[::3]:1"])
    );
    assert_eq!(alternate(Vec::new()), Vec::new());
    assert_eq!(alternate(vec![address("[::1]:1"); 50]).len(), MAX_ADDRESSES);
}

/// Dials by port: 1 never answers, 2 fails at once, 3 answers.
async fn by_port(address: SocketAddr) -> io::Result<u16> {
    match address.port() {
        1 => pending().await,
        2 => Err(io::Error::from(io::ErrorKind::ConnectionRefused)),
        port => Ok(port),
    }
}

#[tokio::test(start_paused = true)]
async fn a_black_hole_costs_one_head_start() {
    let stagger = Duration::from_millis(250);
    let began = tokio::time::Instant::now();
    let list = vec![address("[::1]:1"), address("1.1.1.1:3")];
    assert_eq!(race(list, stagger, by_port).await, Some(3));
    assert_eq!(began.elapsed(), stagger);
}

#[tokio::test(start_paused = true)]
async fn a_refusal_costs_nothing() {
    let stagger = Duration::from_millis(250);
    let began = tokio::time::Instant::now();
    let list = vec![address("[::1]:2"), address("1.1.1.1:3")];
    assert_eq!(race(list, stagger, by_port).await, Some(3));
    assert_eq!(began.elapsed(), Duration::ZERO);
    let list = vec![address("[::1]:2"), address("1.1.1.1:2")];
    assert_eq!(race(list, stagger, by_port).await, None);
    assert_eq!(race(Vec::new(), stagger, by_port).await, None);
}

#[tokio::test(start_paused = true)]
async fn an_early_address_may_still_win_after_the_next_one_started() {
    let dialled = Arc::new(Mutex::new(Vec::new()));
    let seen = dialled.clone();
    let won = race(
        vec![address("[::1]:7"), address("1.1.1.1:1")],
        Duration::from_millis(250),
        move |address| {
            seen.lock().unwrap().push(address.port());
            async move {
                if address.port() == 7 {
                    tokio::time::sleep(Duration::from_millis(400)).await;
                }
                by_port(address).await
            }
        },
    )
    .await;
    assert_eq!(won, Some(7));
    assert_eq!(*dialled.lock().unwrap(), [7, 1]);
}

/// The TLS half of the way to Apple, which no other test takes: name, chain and
/// protocol are checked, then HTTP/2 speaks over it.
#[tokio::test]
async fn tls_accepts_only_the_host_it_asked_for() {
    let key = {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).unwrap();
        SigningKey::from_slice(&bytes).unwrap()
    };
    let certificate = certificate(&key, Host::Production.name());
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(serve(listener, server(&key, &certificate)));

    let trusting = |certificate: Option<&CertificateDer<'static>>| {
        let mut roots = RootCertStore::empty();
        if let Some(certificate) = certificate {
            roots.add(certificate.clone()).unwrap();
        }
        Arc::new(tls(roots).unwrap())
    };
    let open = async |tls, host| secure(reach(address).await.unwrap(), tls, host).await;

    let stream = open(trusting(Some(&certificate)), Host::Production)
        .await
        .unwrap();
    let mut requests = speak(stream, Timing::default()).await.unwrap().requests;
    let request = hyper::Request::post("https://api.push.apple.com/3/device/0")
        .body(Full::new(Bytes::new()))
        .unwrap();
    let began = Instant::now();
    let response = requests.send_request(request).await.unwrap();
    assert_eq!(response.status(), 204);
    assert!(began.elapsed() < Duration::from_secs(5));

    // Another name than the certificate's, and a certificate nobody vouches for.
    let refused = open(trusting(Some(&certificate)), Host::Sandbox).await;
    assert_eq!(refused.err(), Some("tls"));
    let refused = open(trusting(None), Host::Production).await;
    assert_eq!(refused.err(), Some("tls"));
}

#[allow(deprecated)] // See `tls`.
fn server(key: &SigningKey, certificate: &CertificateDer<'static>) -> TlsAcceptor {
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(pkcs8(key)));
    let mut server = ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate.clone()], key)
        .unwrap();
    server.alpn_protocols = vec![b"h2".to_vec()];
    TlsAcceptor::from(Arc::new(server))
}

async fn serve(listener: TcpListener, tls: TlsAcceptor) {
    while let Ok((tcp, _)) = listener.accept().await {
        let Ok(stream) = tls.accept(tcp).await else {
            continue;
        };
        tokio::spawn(
            hyper::server::conn::http2::Builder::new(TokioExecutor::new()).serve_connection(
                TokioIo::new(stream),
                hyper::service::service_fn(async |_| {
                    Ok::<_, Infallible>(
                        hyper::Response::builder()
                            .status(204)
                            .body(Full::new(Bytes::new()))
                            .unwrap(),
                    )
                }),
            ),
        );
    }
}

// A certificate by hand, so that neither a key in the repository nor another
// crate is needed for one test.

fn der(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let content = parts.concat();
    let mut out = vec![tag];
    match u8::try_from(content.len()) {
        Ok(short @ 0..=127) => out.push(short),
        Ok(long) => out.extend([0x81, long]),
        Err(_) => {
            out.push(0x82);
            out.extend(u16::try_from(content.len()).unwrap().to_be_bytes());
        }
    }
    out.extend(content);
    out
}

const SEQUENCE: u8 = 0x30;
const INTEGER: u8 = 0x02;
const BITS: u8 = 0x03;
const OCTETS: u8 = 0x04;
const OID: u8 = 0x06;
const EC_KEY: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const P256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
const ECDSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
const COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];
const ALTERNATIVE_NAME: &[u8] = &[0x55, 0x1d, 0x11];

fn point(key: &SigningKey) -> Vec<u8> {
    key.verifying_key().to_sec1_point(false).as_bytes().to_vec()
}

fn algorithm() -> Vec<u8> {
    der(SEQUENCE, &[&der(OID, &[EC_KEY]), &der(OID, &[P256])])
}

fn certificate(key: &SigningKey, name: &str) -> CertificateDer<'static> {
    let signed_with = der(SEQUENCE, &[&der(OID, &[ECDSA_SHA256])]);
    let common = der(
        SEQUENCE,
        &[&der(OID, &[COMMON_NAME]), &der(0x0c, &[name.as_bytes()])],
    );
    let who = der(SEQUENCE, &[&der(0x31, &[&common])]);
    let valid = der(
        SEQUENCE,
        &[
            &der(0x18, &[b"20200101000000Z"]),
            &der(0x18, &[b"21200101000000Z"]),
        ],
    );
    let names = der(SEQUENCE, &[&der(0x82, &[name.as_bytes()])]);
    let extension = der(
        SEQUENCE,
        &[&der(OID, &[ALTERNATIVE_NAME]), &der(OCTETS, &[&names])],
    );
    let content = der(
        SEQUENCE,
        &[
            &der(0xa0, &[&der(INTEGER, &[&[2]])]),
            &der(INTEGER, &[&[1]]),
            &signed_with,
            &who,
            &valid,
            &who,
            &der(SEQUENCE, &[&algorithm(), &der(BITS, &[&[0], &point(key)])]),
            &der(0xa3, &[&der(SEQUENCE, &[&extension])]),
        ],
    );
    let signature: Signature = key.sign(&content);
    let signature = der(BITS, &[&[0], signature.to_der().as_bytes()]);
    CertificateDer::from(der(SEQUENCE, &[&content, &signed_with, &signature]))
}

fn pkcs8(key: &SigningKey) -> Vec<u8> {
    let public = der(0xa1, &[&der(BITS, &[&[0], &point(key)])]);
    let private = der(
        SEQUENCE,
        &[
            &der(INTEGER, &[&[1]]),
            &der(OCTETS, &[&key.to_bytes()]),
            &public,
        ],
    );
    der(
        SEQUENCE,
        &[
            &der(INTEGER, &[&[0]]),
            &algorithm(),
            &der(OCTETS, &[&private]),
        ],
    )
}
