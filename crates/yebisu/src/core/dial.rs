//! The dial of one Herdr 2 core connection. It leaves the connection owner's
//! copy of the key and pins for P15 reads (host_settings/authority.rs): the
//! same Keychain read, host-key pins and exec the SDK's convenience call made,
//! except that the key and pins stay in hand and the signer logs nothing.
use crate::{
    Error, Result,
    host_settings::authority::{Retained, owner},
    hosts::Store,
};
use herdr_ssh::{ClientKey, Pins, SignError, Target, Tunnel};
use sheprd_credentials::device_key::DeviceKey;
use std::os::unix::net::UnixStream;

/// The Keychain label of this installation's SSH key. It is the SDK's
/// `KEY_LABEL` (sheprd-client ssh/in_process.rs); `scripts/tests` compares them.
pub(super) const KEY_LABEL: &str = "herdr-ssh";

pub(super) fn dial(host: &str, command: &str) -> Result<(UnixStream, Tunnel)> {
    let owner = owner();
    // Revisions first: a trust or key change after this point is a newer
    // revision than the copy, so the copy is never bound.
    let Ok((credential_revision, trust_revision)) = owner.revisions() else {
        // An exhausted owner keeps the connection working and reads nothing.
        return sheprd_client::exec_ssh_stream(host, command)
            .map_err(|error| Error::Ssh(error.to_string()));
    };
    let target = Target::parse(host).map_err(|error| Error::Ssh(error.to_string()))?;
    let root = sheprd_client::local_path::state_dir()
        .ok_or_else(|| Error::Ssh("missing application container".into()))?;
    let pins = Store { root }.pins(host)?;
    if !matches!(&pins, Pins::Keys(keys) if !keys.is_empty()) {
        return Err(Error::UntrustedHost);
    }
    let device = DeviceKey::load_or_create(KEY_LABEL)
        .map_err(|error| Error::Ssh(format!("the device key is unavailable: {error}")))?;
    let public = device.public_sec1();
    // The reason is fixed text: neither the SDK error nor the key leaves here.
    let sign = move |message: &[u8]| {
        device.sign(message).map_err(|_| SignError {
            reason: "the device key refused to sign",
        })
    };
    let key = ClientKey::new(public, sign).map_err(|error| Error::Ssh(error.to_string()))?;
    let (stream, tunnel) = herdr_ssh::exec(&target, &key, &pins, command)
        .map_err(|error| Error::Ssh(error.to_string()))?;
    owner.retain(Retained {
        host: host.to_owned(),
        target,
        key,
        pins,
        credential_revision,
        trust_revision,
    });
    Ok((stream, tunnel))
}
