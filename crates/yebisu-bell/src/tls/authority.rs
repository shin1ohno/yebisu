//! The hub's certificate authority: created once, kept in the private state
//! directory, and used to issue server certificates.

use super::{
    Error, Names, Result, files,
    names::{self, LOCAL_DOMAINS, PRIVATE_NETWORKS},
    stored::{self, Stored},
};
use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DistinguishedName, DnType,
    ExtendedKeyUsagePurpose, GeneralSubtree, IsCa, Issuer, KeyPair, KeyUsagePurpose,
    NameConstraints, PKCS_ECDSA_P256_SHA256, SanType, string::Ia5String,
};
use rustls::{
    crypto::ring,
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, pem::PemObject},
    sign::CertifiedKey,
};
use sha2::{Digest, Sha256};
use std::{
    io,
    net::IpAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};
use time::OffsetDateTime;

/// Subdirectory of the state directory holding the CA.
const TLS_DIR: &str = "tls";
const CA_CERT_FILE: &str = "ca.pem";
const CA_KEY_FILE: &str = "ca-key.pem";
/// About ten years: devices pin the authority once, at pairing.
const CA_LIFETIME: Duration = Duration::from_secs(3653 * 24 * 60 * 60);
/// Well under the 398 days Apple accepts; the resolver renews it early.
pub(super) const LEAF_LIFETIME: Duration = Duration::from_secs(90 * 24 * 60 * 60);
/// Backdating covers a phone whose clock runs a little behind.
const BACKDATE: Duration = Duration::from_secs(60 * 60);
const COMMON_NAME: &str = "yebisu-bell";

/// A P-256 certificate authority, name-constrained to private addresses and
/// local names. Its `Debug` output never shows the private key.
#[derive(Debug)]
pub struct Authority {
    ca_der: CertificateDer<'static>,
    /// Where issued leaves are kept; none for a CA only held in memory.
    dir: Option<PathBuf>,
    fingerprint: [u8; 32],
    issuer: Issuer<'static, KeyPair>,
}

impl Authority {
    /// Loads the CA from `state_dir/tls/`, creating it there first if there is
    /// none. Blocking.
    pub fn load_or_create(state_dir: &Path) -> Result<Self> {
        let dir = state_dir.join(TLS_DIR);
        files::private_dir(&dir).map_err(file("create", &dir))?;
        let key_path = dir.join(CA_KEY_FILE);
        let cert_path = dir.join(CA_CERT_FILE);
        match (read(&key_path)?, read(&cert_path)?) {
            (Some(key_pem), Some(cert_pem)) => {
                let authority = Self::from_pem(&key_pem, &key_path, &cert_pem, &cert_path)?;
                return Ok(Self {
                    dir: Some(dir),
                    ..authority
                });
            }
            (None, Some(_)) => return Err(Error::MissingKey { path: key_path }),
            // A key alone is a first start that was interrupted: no device can
            // have pinned an authority that was never written.
            (_, None) => {}
        }
        let host = names::host_name();
        let (authority, key_pem, ca_pem) = Self::create(host.as_deref(), SystemTime::now())?;
        // The key first, so a certificate on disk always has its key.
        for (path, pem) in [(&key_path, &key_pem), (&cert_path, &ca_pem)] {
            files::write_private(path, pem.as_bytes()).map_err(file("write", path))?;
        }
        Ok(Self {
            dir: Some(dir),
            ..authority
        })
    }

    /// A new CA for `host`, valid from `now`, with its key and itself as PEM.
    pub(super) fn create(host: Option<&str>, now: SystemTime) -> Result<(Self, String, String)> {
        let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(Error::Certificate)?;
        let key_pem = key.serialize_pem();
        let mut params = CertificateParams::default();
        params.distinguished_name = ca_name(host);
        params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        params.key_usages = vec![
            KeyUsagePurpose::KeyCertSign,
            KeyUsagePurpose::CrlSign,
            KeyUsagePurpose::DigitalSignature,
        ];
        // Chain-level EKU: whatever this CA signs is good for TLS servers only.
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.name_constraints = Some(name_constraints());
        (params.not_before, params.not_after) = validity(now, CA_LIFETIME);
        let certificate = params.self_signed(&key).map_err(Error::Certificate)?;
        let ca_der = certificate.der().clone();
        let authority = Self {
            fingerprint: Sha256::digest(&ca_der).into(),
            ca_der,
            dir: None,
            issuer: Issuer::new(params, key),
        };
        Ok((authority, key_pem, certificate.pem()))
    }

    fn from_pem(key_pem: &str, key_path: &Path, ca_pem: &str, cert_path: &Path) -> Result<Self> {
        let key = KeyPair::from_pem(key_pem).map_err(|source| Error::InvalidAuthority {
            path: key_path.to_owned(),
            source,
        })?;
        let ca_der =
            CertificateDer::from_pem_slice(ca_pem.as_bytes()).map_err(|source| Error::Pem {
                path: cert_path.to_owned(),
                source,
            })?;
        let issuer =
            Issuer::from_ca_cert_der(&ca_der, key).map_err(|source| Error::InvalidAuthority {
                path: cert_path.to_owned(),
                source,
            })?;
        Ok(Self {
            fingerprint: Sha256::digest(&ca_der).into(),
            ca_der,
            dir: None,
            issuer,
        })
    }

    /// SHA-256 of the CA certificate: what the pairing code carries and what
    /// devices pin.
    pub fn fingerprint(&self) -> [u8; 32] {
        self.fingerprint
    }

    /// The CA certificate as DER.
    pub fn ca_der(&self) -> &[u8] {
        &self.ca_der
    }

    /// A leaf this CA issued and saved before; `None` selects the one for
    /// names. Blocking.
    pub(super) fn stored(&self, address: Option<IpAddr>) -> Option<Stored> {
        stored::load(self.dir.as_deref()?, address, &self.ca_der)
    }

    /// A new server certificate for `names`, valid from `now` for
    /// [`LEAF_LIFETIME`], with a fresh P-256 key. Its chain is the leaf then
    /// this CA. A CA kept on disk saves it there too, as the one for `address`,
    /// so the next start presents the same certificate.
    pub(super) fn issue(
        &self,
        names: &Names,
        now: SystemTime,
        address: Option<IpAddr>,
    ) -> Result<Arc<CertifiedKey>> {
        let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(Error::Certificate)?;
        let mut params = CertificateParams::default();
        params.distinguished_name = DistinguishedName::new();
        params
            .distinguished_name
            .push(DnType::CommonName, COMMON_NAME);
        params.is_ca = IsCa::ExplicitNoCa;
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.use_authority_key_identifier_extension = true;
        params.subject_alt_names = names.ips.iter().copied().map(SanType::IpAddress).collect();
        for name in &names.dns {
            let name = Ia5String::try_from(name.as_str()).map_err(Error::Certificate)?;
            params.subject_alt_names.push(SanType::DnsName(name));
        }
        (params.not_before, params.not_after) = validity(now, LEAF_LIFETIME);
        let leaf = params
            .signed_by(&key, &self.issuer)
            .map_err(Error::Certificate)?;
        if let Some(dir) = &self.dir {
            // Never present a replacement that a restart cannot recover.
            // A failed refresh leaves the resolver's current certificate intact.
            stored::save(dir, address, &leaf.pem(), &key.serialize_pem())?;
        }
        let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
        let signing_key = ring::default_provider()
            .key_provider
            .load_private_key(key_der)
            .map_err(Error::InvalidIdentity)?;
        Ok(Arc::new(CertifiedKey::new(
            vec![leaf.der().clone(), self.ca_der.clone()],
            signing_key,
        )))
    }
}

fn ca_name(host: Option<&str>) -> DistinguishedName {
    let common_name = match host.and_then(|host| host.split('.').next()) {
        Some(label) if !label.is_empty() => format!("{COMMON_NAME} ({label})"),
        _ => COMMON_NAME.to_owned(),
    };
    let mut name = DistinguishedName::new();
    name.push(DnType::CommonName, common_name);
    name
}

fn name_constraints() -> NameConstraints {
    let addresses = PRIVATE_NETWORKS.iter().map(|(network, prefix)| {
        GeneralSubtree::IpAddress(CidrSubnet::from_addr_prefix(*network, *prefix))
    });
    let domains = LOCAL_DOMAINS
        .iter()
        .map(|domain| GeneralSubtree::DnsName((*domain).to_owned()));
    NameConstraints {
        permitted_subtrees: addresses.chain(domains).collect(),
        excluded_subtrees: Vec::new(),
    }
}

/// `not_before` and `not_after` for a certificate issued at `now`.
fn validity(now: SystemTime, lifetime: Duration) -> (OffsetDateTime, OffsetDateTime) {
    let start = now.checked_sub(BACKDATE).unwrap_or(now);
    let end = now.checked_add(lifetime).unwrap_or(now);
    (start.into(), end.into())
}

fn read(path: &Path) -> Result<Option<String>> {
    let bytes = files::read_optional(path).map_err(file("read", path))?;
    // What is not text is not PEM either; the parser says which file it was.
    Ok(bytes.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
}

pub(super) fn file(action: &'static str, path: &Path) -> impl FnOnce(io::Error) -> Error {
    let path = path.to_owned();
    move |source| Error::File {
        action,
        path,
        source,
    }
}
