//! The dial of a Herdr 2 link (E2a): over ET when the host has an ET
//! setting and may use it (`et/transport.rs` decides), else over SSH
//! with host-key pinning, exactly as every link was dialed before. The ET
//! start's bootstrap runs over the same pinned SSH dial (`dial.rs`), so a
//! host without pins is refused over ET as over SSH. Device only: host
//! tests drive `et/transport.rs` with a fake client.
use super::{clipboard, dial, mismatch, ssh_stream, start_failure};
use crate::et::{
    destination,
    registry::{self, Revisions},
    seam::{self, Bootstrap, Duplex},
    settings,
    transport::{self as et_transport, Env, Host},
};
use sheprd_core_client::CoreBackend;
use std::time::Duration;

pub(crate) fn connect(host: &str, session: &str) -> crate::Result<CoreBackend> {
    #[cfg(not(target_abi = "sim"))]
    if let Some(qa) = crate::history_device::active()
        && (qa.manifest.host != host || qa.manifest.core_session != session)
    {
        return Err(crate::Error::HistoryConfig(
            "connection does not match the allocated target",
        ));
    }
    // Through the saved route for a host with jumps, as the dial goes.
    crate::shell::hosts_sheet::connect_scan::check(host)?;
    let script = super::remote_core::connect_script(session)?;
    // One command line for etserver, whatever starts it there.
    let command = crate::remote_sh::command(&script);
    // Before the setting is read: a change of it, or the host's removal,
    // that comes later ends the session this dial starts, at its
    // registration (`et/registry.rs`, `register`).
    let epoch = registry::epoch(host);
    // The host's ET destination (or none, under no limit: then the host
    // part of `host`) and its limit, read again on every dial.
    let et = crate::setup::store()
        .ok()
        .and_then(|store| settings::host_in(&store.root, host));
    // Read only for a host with an ET setting: the default dial reads what
    // it read before.
    let jumps = et.is_some() && has_jumps(host);
    let facts = Host {
        target: host,
        et,
        epoch,
        jumps,
        history_qa: history_qa(),
    };
    let env = Env {
        client: seam::client(),
        resolve: &destination::system_resolve,
        revisions: owner_revisions(),
        current: Box::new(owner_revisions),
    };
    let bootstrap: Bootstrap = {
        let host = host.to_owned();
        Box::new(move |command: &str| {
            let (stream, tunnel) = dial::dial(&host, command)?;
            // Short reads, so the start-up's own deadline holds
            // (`et/client.rs`, `read_id_passkey`).
            stream.set_read_timeout(Some(Duration::from_millis(200)))?;
            stream.set_write_timeout(Some(Duration::from_secs(5)))?;
            Ok(Box::new(ssh_stream::SshStream { stream, tunnel }) as Box<dyn Duplex>)
        })
    };
    let dialed = et_transport::dial(&facts, &command, env, bootstrap, || {
        dial::dial(host, &script)
    })?;
    et_transport::core_over(
        dialed,
        clipboard::over,
        |dialed| over_ssh(host, dialed),
        || dial::dial(host, &script),
    )
    .map_err(|error| mismatch::explain(error, || mismatch::path(host)))
}

/// Herdr 2 over an SSH exec channel, as every link was dialed before ET.
fn over_ssh(
    host: &str,
    (stream, tunnel): (std::os::unix::net::UnixStream, herdr_ssh::Tunnel),
) -> crate::Result<CoreBackend> {
    stream.set_read_timeout(Some(Duration::from_millis(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let stream = ssh_stream::SshStream { stream, tunnel };
    let hops = || crate::shell::hosts_sheet::stored_chain(host);
    start_failure::start(stream, host, hops, |stream| {
        #[cfg(not(target_abi = "sim"))]
        {
            super::history_transport::connect_history_stream(
                stream,
                crate::history_device::active().is_some(),
            )
        }
        #[cfg(target_abi = "sim")]
        clipboard::over(stream)
    })
}

/// Whether the saved `host` is reached through jumps; unknown counts as
/// jumps, so ET is not tried.
fn has_jumps(host: &str) -> bool {
    match crate::setup::store().and_then(|store| store.load_hosts()) {
        Ok(hosts) => !hosts.options_of(host).jumps.is_empty(),
        Err(_) => true,
    }
}

/// A history QA run observes the SSH stream; it never runs on ET.
fn history_qa() -> bool {
    #[cfg(not(target_abi = "sim"))]
    {
        crate::history_device::active().is_some()
    }
    #[cfg(target_abi = "sim")]
    {
        false
    }
}

/// The host settings owner's revisions, for revocation (`et/registry.rs`).
fn owner_revisions() -> Option<Revisions> {
    crate::host_settings::authority::owner().revisions().ok()
}
