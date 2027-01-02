//! The dial of one Herdr 2 core connection. It leaves the connection owner's
//! copy of the key and the resolved route for P15 reads
//! (host_settings/authority.rs): the same Keychain read, route table,
//! host-key pins and exec the SDK's convenience call made, except that the
//! key and route stay in hand and the signer logs nothing.
use crate::{
    Error, Result,
    host_settings::authority::{Retained, owner},
    shell::hosts_sheet::{connect_error, stored_chain, tunnel_error},
};
use herdr_ssh::{ClientKey, Pins, SignError, Tunnel};
use sheprd_credentials::device_key::DeviceKey;
use std::os::unix::net::UnixStream;

/// The Keychain label of this installation's SSH key. It is the SDK's
/// `KEY_LABEL` (sheprd-client ssh/in_process.rs); `scripts/tests` compares them.
pub(super) const KEY_LABEL: &str = "herdr-ssh";

/// Runs `script` on `host`; the caller speaks over its standard streams.
pub(super) fn dial(host: &str, script: &str) -> Result<(UnixStream, Tunnel)> {
    let command = crate::remote_sh::command(script);
    let owner = owner();
    // Revisions first: a trust or key change after this point is a newer
    // revision than the copy, so the copy is never bound.
    let Ok((credential_revision, trust_revision)) = owner.revisions() else {
        // An exhausted owner keeps the connection working and reads nothing.
        return sheprd_client::exec_ssh_stream(host, &command)
            .map_err(|error| connect_error(error, &stored_chain(host), host));
    };
    // The published route table (`hosts/routes.rs`): the jumps, the pin
    // name and the pins of each leg, as every other dial of `host` reads.
    let resolved = sheprd_client::ssh::resolve(host)
        .map_err(|error| connect_error(error, &stored_chain(host), host))?;
    if !matches!(&resolved.pins, Pins::Keys(keys) if !keys.is_empty()) {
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
    let (stream, tunnel) = herdr_ssh::exec_via(
        &resolved.route,
        &resolved.target,
        &key,
        &resolved.pins,
        &command,
    )
    .map_err(|error| tunnel_error(error, &stored_chain(host), host))?;
    owner.retain(Retained {
        host: host.to_owned(),
        resolved,
        key,
        credential_revision,
        trust_revision,
    });
    Ok((stream, tunnel))
}
