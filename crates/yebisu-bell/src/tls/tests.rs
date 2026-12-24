#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use rustls::{
    RootCertStore,
    client::{WebPkiServerVerifier, danger::ServerCertVerifier},
    pki_types::{ServerName, UnixTime},
    sign::CertifiedKey,
};
use sha2::Digest as _;
use std::{
    net::IpAddr,
    time::{Duration, SystemTime},
};

mod handshake;
mod per_address;
mod persistence;
mod stored;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

fn lan_names() -> Names {
    Names::new([ip("192.168.1.20"), ip("100.101.102.103")], Some("studio"))
}

/// Verifies `key`'s chain for `name` against `authority` alone, at `now`.
fn verify(
    authority: &Authority,
    key: &CertifiedKey,
    name: &str,
    now: SystemTime,
) -> std::result::Result<(), rustls::Error> {
    let mut roots = RootCertStore::empty();
    roots.add(authority.ca_der().to_vec().into()).unwrap();
    let verifier = WebPkiServerVerifier::builder_with_provider(
        Arc::new(roots),
        Arc::new(ring::default_provider()),
    )
    .build()
    .unwrap();
    let name = ServerName::try_from(name.to_owned()).unwrap();
    let now = UnixTime::since_unix_epoch(now.duration_since(SystemTime::UNIX_EPOCH).unwrap());
    verifier
        .verify_server_cert(&key.cert[0], &key.cert[1..], &name, &[], now)
        .map(|_| ())
}

#[test]
fn authority_is_created_once_and_reloaded() {
    let state = tempfile::tempdir().unwrap();
    let created = Authority::load_or_create(state.path()).unwrap();
    let reloaded = Authority::load_or_create(state.path()).unwrap();
    assert_eq!(created.fingerprint(), reloaded.fingerprint());
    assert_eq!(created.ca_der(), reloaded.ca_der());
    assert_eq!(
        created.fingerprint(),
        <[u8; 32]>::from(sha2::Sha256::digest(created.ca_der()))
    );
}

#[test]
fn authority_files_are_private() {
    use std::{os::unix::fs::PermissionsExt, path::Path};
    let state = tempfile::tempdir().unwrap();
    Authority::load_or_create(state.path()).unwrap();
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let dir = state.path().join("tls");
    assert_eq!(mode(&dir), 0o700);
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    files.sort();
    assert_eq!(files.len(), 2, "only the key and certificate, no leftovers");
    for file in files {
        assert_eq!(mode(&file), 0o600, "{}", file.display());
    }
}

#[test]
fn unreadable_authority_is_an_error_not_a_new_ca() {
    let state = tempfile::tempdir().unwrap();
    Authority::load_or_create(state.path()).unwrap();
    std::fs::write(state.path().join("tls/ca-key.pem"), "not a key").unwrap();
    let error = Authority::load_or_create(state.path()).unwrap_err();
    assert!(matches!(error, Error::InvalidAuthority { .. }), "{error:?}");
    assert!(std::error::Error::source(&error).is_some());
}

/// Paired devices pin the authority: losing its key must be said aloud, while a
/// first start that was interrupted before the certificate simply goes on.
#[test]
fn a_missing_key_is_an_error_but_an_interrupted_first_start_is_not() {
    let state = tempfile::tempdir().unwrap();
    let first = Authority::load_or_create(state.path()).unwrap();
    std::fs::remove_file(state.path().join("tls/ca.pem")).unwrap();
    let second = Authority::load_or_create(state.path()).unwrap();
    assert_ne!(first.fingerprint(), second.fingerprint());
    std::fs::remove_file(state.path().join("tls/ca-key.pem")).unwrap();
    let error = Authority::load_or_create(state.path()).unwrap_err();
    assert!(matches!(error, Error::MissingKey { .. }), "{error:?}");
}

#[test]
fn leaf_verifies_for_its_addresses_and_local_name() {
    let state = tempfile::tempdir().unwrap();
    // A reloaded CA must issue the same chain a new one does.
    Authority::load_or_create(state.path()).unwrap();
    let authority = Authority::load_or_create(state.path()).unwrap();
    let now = SystemTime::now();
    let key = authority.issue(&lan_names(), now, None).unwrap();
    assert_eq!(key.cert.len(), 2);
    assert_eq!(key.cert[1].as_ref(), authority.ca_der());
    for name in [
        "192.168.1.20",
        "100.101.102.103",
        "127.0.0.1",
        "::1",
        "localhost",
        "studio.local",
    ] {
        verify(&authority, &key, name, now).unwrap_or_else(|error| panic!("{name}: {error}"));
    }
    assert!(verify(&authority, &key, "192.168.1.21", now).is_err());
    assert!(verify(&authority, &key, "studio.local", now + 91 * DAY).is_err());
}

#[test]
fn names_outside_the_private_ranges_are_never_listed() {
    let names = Names::new(
        [
            ip("8.8.8.8"),
            ip("2001:db8::1"),
            ip("fe80::1"),
            ip("169.254.244.63"),
            ip("10.0.0.7"),
        ],
        Some("studio.example.com"),
    );
    assert_eq!(
        names.ips,
        vec![ip("10.0.0.7"), ip("127.0.0.1"), ip("::1")],
        "public and link-local addresses are dropped"
    );
    assert_eq!(names.dns, vec!["localhost", "studio.local"]);

    let (authority, _, _) = Authority::create(Some("studio"), SystemTime::now()).unwrap();
    let now = SystemTime::now();
    let key = authority.issue(&names, now, None).unwrap();
    assert!(verify(&authority, &key, "8.8.8.8", now).is_err());
}

#[test]
fn name_constraints_reject_a_public_name_even_in_a_leaf() {
    let (authority, _, _) = Authority::create(Some("studio"), SystemTime::now()).unwrap();
    let now = SystemTime::now();
    let names = Names {
        dns: vec!["example.com".to_owned()],
        ips: vec![ip("8.8.8.8")],
    };
    let key = authority.issue(&names, now, None).unwrap();
    for name in ["example.com", "8.8.8.8"] {
        let error = verify(&authority, &key, name, now).unwrap_err();
        // The name is in the leaf, so only the CA's constraints reject it;
        // webpki reports that violation as an opaque `Other`.
        assert!(
            matches!(
                error,
                rustls::Error::InvalidCertificate(rustls::CertificateError::Other(_))
            ),
            "{name}: {error:?}"
        );
    }
}

#[test]
fn names_compare_equal_whatever_the_input_order() {
    let forward = Names::new([ip("192.168.1.20"), ip("10.0.0.7")], Some("Studio.local"));
    let backward = Names::new(
        [ip("10.0.0.7"), ip("192.168.1.20"), ip("10.0.0.7")],
        Some("studio"),
    );
    assert_eq!(forward, backward);
}

#[test]
fn host_names_that_are_not_dns_labels_get_no_local_name() {
    let names = Names::new([], Some("Fabien's MacBook"));
    assert_eq!(names.dns, vec!["localhost"]);
}

#[test]
fn refresh_reissues_only_when_names_change_or_expiry_nears() {
    let (authority, _, _) = Authority::create(Some("studio"), SystemTime::now()).unwrap();
    let start = SystemTime::now();
    let names = lan_names();
    let resolver = Resolver::issue(&authority, names.clone(), start).unwrap();
    let first = resolver.current_for(ip("192.168.1.20")).unwrap();

    assert!(!resolver.refresh(&authority, &names, start + DAY).unwrap());
    assert!(Arc::ptr_eq(
        &first,
        &resolver.current_for(ip("192.168.1.20")).unwrap()
    ));

    let moved = Names::new([ip("192.168.7.9")], Some("studio"));
    assert!(resolver.refresh(&authority, &moved, start + DAY).unwrap());
    let second = resolver.current_for(ip("192.168.7.9")).unwrap();
    assert!(!Arc::ptr_eq(&first, &second));
    verify(&authority, &second, "192.168.7.9", start + DAY).unwrap();
    assert!(verify(&authority, &second, "192.168.1.20", start + DAY).is_err());

    // Issued at start + 1 day for 90 days: renewed in its last week.
    assert!(
        !resolver
            .refresh(&authority, &moved, start + 83 * DAY)
            .unwrap()
    );
    assert!(
        resolver
            .refresh(&authority, &moved, start + 85 * DAY)
            .unwrap()
    );
    assert!(
        !resolver
            .refresh(&authority, &moved, start + 86 * DAY)
            .unwrap()
    );
    // Long past expiry, too.
    assert!(
        resolver
            .refresh(&authority, &moved, start + 900 * DAY)
            .unwrap()
    );
}

#[test]
fn server_config_offers_http_1_1_on_tls_1_2_and_1_3() {
    let (authority, _, _) = Authority::create(Some("studio"), SystemTime::now()).unwrap();
    let resolver = Resolver::issue(&authority, lan_names(), SystemTime::now()).unwrap();
    let config = server_config(Arc::new(resolver)).unwrap();
    assert_eq!(config.alpn_protocols, vec![b"http/1.1".to_vec()]);
    let versions: Vec<_> = config
        .crypto_provider()
        .cipher_suites
        .iter()
        .map(|suite| suite.version())
        .collect();
    assert!(versions.contains(&&version::TLS13));
    assert!(versions.contains(&&version::TLS12));
}

#[test]
fn errors_wrap_into_the_crate_error() {
    let error = crate::Error::from(Error::MissingKey {
        path: "ca-key.pem".into(),
    });
    assert!(matches!(
        error,
        crate::Error::Certificates(Error::MissingKey { .. })
    ));
    assert_eq!(
        error.to_string(),
        "the key ca-key.pem of the certificate authority is missing"
    );
}
