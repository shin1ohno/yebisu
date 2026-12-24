//! Just enough DER for a private certificate authority and one certificate for
//! an IP address. The runner's rules allow no certificate crate.

use std::net::IpAddr;

use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{DerSignature, SigningKey};
use p256::pkcs8::EncodePrivateKey as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use yebisu_bell_trial::wire::keys::Key;
use yebisu_bell_trial::{Error, Result};

const SEQUENCE: u8 = 0x30;
const SET: u8 = 0x31;
const INTEGER: u8 = 0x02;
const BIT_STRING: u8 = 0x03;
const OCTET_STRING: u8 = 0x04;
const OBJECT: u8 = 0x06;
const TEXT: u8 = 0x0c;
const TIME: u8 = 0x17;

const ECDSA_SHA256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
const EC_KEY: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const P256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
const COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];
const BASIC_CONSTRAINTS: &[u8] = &[0x55, 0x1d, 0x13];
const ALTERNATIVE_NAME: &[u8] = &[0x55, 0x1d, 0x11];

fn tlv(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let length: usize = parts.iter().map(|part| part.len()).sum();
    let mut out = vec![tag];
    match length {
        // A length below 128 is one byte, else a count of bytes comes first.
        0..=127 => out.push(length as u8),
        128..=255 => out.extend([0x81, length as u8]),
        _ => out.extend([0x82, (length >> 8) as u8, length as u8]),
    }
    for part in parts {
        out.extend_from_slice(part);
    }
    out
}

fn name(text: &str) -> Vec<u8> {
    let pair = tlv(
        SEQUENCE,
        &[&tlv(OBJECT, &[COMMON_NAME]), &tlv(TEXT, &[text.as_bytes()])],
    );
    tlv(SEQUENCE, &[&tlv(SET, &[&pair])])
}

fn certificate(
    subject: &str,
    issuer: &str,
    key: &Key,
    signer: &Key,
    serial: u8,
    extension: (&[u8], &[u8]),
) -> CertificateDer<'static> {
    let algorithm = tlv(SEQUENCE, &[&tlv(OBJECT, &[ECDSA_SHA256])]);
    let public = [&[0][..], &key.public()].concat();
    let body = tlv(
        SEQUENCE,
        &[
            &tlv(0xa0, &[&tlv(INTEGER, &[&[2]])]),
            &tlv(INTEGER, &[&[serial]]),
            &algorithm,
            &name(issuer),
            &tlv(
                SEQUENCE,
                &[
                    &tlv(TIME, &[b"200101000000Z"]),
                    &tlv(TIME, &[b"491231235959Z"]),
                ],
            ),
            &name(subject),
            &tlv(
                SEQUENCE,
                &[
                    &tlv(SEQUENCE, &[&tlv(OBJECT, &[EC_KEY]), &tlv(OBJECT, &[P256])]),
                    &tlv(BIT_STRING, &[&public]),
                ],
            ),
            &tlv(
                0xa3,
                &[&tlv(
                    SEQUENCE,
                    &[&tlv(
                        SEQUENCE,
                        &[
                            &tlv(OBJECT, &[extension.0]),
                            &tlv(OCTET_STRING, &[extension.1]),
                        ],
                    )],
                )],
            ),
        ],
    );
    let signature: DerSignature = SigningKey::from(signer.secret()).sign(&body);
    let signature = [&[0][..], signature.as_bytes()].concat();
    CertificateDer::from(tlv(
        SEQUENCE,
        &[&body, &algorithm, &tlv(BIT_STRING, &[&signature])],
    ))
}

pub struct Chain {
    pub authority: CertificateDer<'static>,
    pub leaf: CertificateDer<'static>,
    pub key: PrivateKeyDer<'static>,
}

pub fn chain(authority: &Key, leaf: &Key, address: IpAddr) -> Result<Chain> {
    let issuer = "yebisu-bell reference authority";
    // SEQUENCE { BOOLEAN TRUE }: this certificate may sign others.
    let is_authority = tlv(SEQUENCE, &[&[0x01, 0x01, 0xff]]);
    let octets = match address {
        IpAddr::V4(address) => address.octets().to_vec(),
        IpAddr::V6(address) => address.octets().to_vec(),
    };
    let names = tlv(SEQUENCE, &[&tlv(0x87, &[&octets])]);
    let key = leaf
        .secret()
        .to_pkcs8_der()
        .map_err(|_| Error::Crypto("server key"))?;
    Ok(Chain {
        authority: certificate(
            issuer,
            issuer,
            authority,
            authority,
            1,
            (BASIC_CONSTRAINTS, &is_authority),
        ),
        leaf: certificate(
            "yebisu-bell reference",
            issuer,
            leaf,
            authority,
            2,
            (ALTERNATIVE_NAME, &names),
        ),
        key: PrivateKeyDer::from(PrivatePkcs8KeyDer::from(key.as_bytes().to_vec())),
    })
}
