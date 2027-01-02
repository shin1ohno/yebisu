//! Machines that a connected host knows, for Add host: those its herdr-core
//! added (herdr-app#1761) and its tailnet's (herdr-app#1380). The iPad can
//! read neither itself. The host is asked only after a tap, by one script that
//! changes nothing there.
//!
//! Everything it prints is untrusted: bounded, stripped, and only ever a
//! suggestion. An SSH suggestion is text for the Host field, scanned and
//! compared like typed text. A machine reached by a command (`--via`) or by
//! Herdr's own network is no SSH host: it opens through the host that knows it.
use crate::{
    Result,
    core::{remote_core, remote_env},
    host_text::excerpt,
};
use herdr_ssh::Target;
use serde_json::Value;
use std::net::Ipv4Addr;

const MACHINES: &str = "yebisu-machines";
const TAILNET: &str = "yebisu-tailscale";
const END: &str = "yebisu-end";
const MACHINES_LIMIT: usize = 64 * 1024;
const TAILNET_LIMIT: usize = 1024 * 1024;
/// The most the script prints.
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub(crate) const OUTPUT_LIMIT: u64 = (MACHINES_LIMIT + TAILNET_LIMIT + 4096) as u64;
/// Suggestions kept from one host, of each source.
const MOST: usize = 32;
const NAME_LIMIT: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Suggestion {
    pub(crate) name: String,
    pub(crate) source: Source,
    /// `None` when the source did not say.
    pub(crate) online: Option<bool>,
    pub(crate) reach: Reach,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Herdr,
    Tailscale,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    /// `[user@]host[:port]`, for the Host field.
    Ssh(String),
    /// The name `hc run --on` takes, on the host that was asked.
    Through(String),
}

/// The script for `/bin/sh`: Herdr's machines when a Herdr 2 `session` of the
/// host is connected (its server runs, so none is started; the caller checks that
/// again for a host that takes only a running one), then Tailscale's. In the login
/// shell's environment, as the connection's own command (`core/remote_env.rs`).
pub(crate) fn script(session: Option<&str>) -> Result<String> {
    let machines = session
        .map(|session| remote_core::machines_script(session, MACHINES_LIMIT))
        .transpose()?
        .unwrap_or_default();
    Ok(remote_env::prepare(&format!(
        r#"printf '\000{MACHINES}\000'
{machines}printf '\000{TAILNET}\000'
for path in "$(command -v tailscale 2>/dev/null || :)" /usr/local/bin/tailscale /opt/homebrew/bin/tailscale /Applications/Tailscale.app/Contents/MacOS/Tailscale; do
    [ -f "$path" ] && [ -x "$path" ] || continue
    "$path" status --json </dev/null 2>/dev/null | head -c {TAILNET_LIMIT}
    break
done
printf '\000{END}\000'
"#
    )))
}

/// What the script printed, without the machines among `saved`. A part that is
/// missing or not what it should be suggests nothing.
pub(crate) fn parse(output: &[u8], saved: &[String]) -> Vec<Suggestion> {
    let fields = output.split(|byte| *byte == 0).collect::<Vec<_>>();
    let part = |name: &str| {
        let at = fields.iter().position(|field| *field == name.as_bytes())?;
        serde_json::from_slice::<Value>(fields.get(at + 1)?).ok()
    };
    let saved = saved
        .iter()
        .filter_map(|target| Target::parse(target).ok())
        .collect::<Vec<_>>();
    let mut found = part(MACHINES).map_or_else(Vec::new, |json| machines(&json, &saved));
    let peers = part(TAILNET).map_or_else(Vec::new, |json| peers(&json, &saved));
    found.extend(peers);
    found
}

fn name(text: &str) -> String {
    excerpt(text.as_bytes()).chars().take(NAME_LIMIT).collect()
}

fn is_saved(address: &str, saved: &[Target]) -> bool {
    parsed(address).is_some_and(|found| {
        saved
            .iter()
            .any(|saved| saved.host.eq_ignore_ascii_case(&found.host) && saved.port == found.port)
    })
}

/// An SSH address as the Host field takes it, with or without a user.
fn parsed(address: &str) -> Option<Target> {
    if address.contains('@') {
        Target::parse(address).ok()
    } else {
        Target::parse(&format!("user@{address}")).ok()
    }
}

/// `hc machine ls --json`.
fn machines(json: &Value, saved: &[Target]) -> Vec<Suggestion> {
    let rows = json["machines"].as_array().map_or(&[][..], Vec::as_slice);
    let mut found = Vec::new();
    for row in rows {
        // `hc machine add --hidden`: kept out of pickers.
        if row["temporary"] == true {
            continue;
        }
        let Some(raw) = row["name"].as_str().filter(|raw| {
            !raw.is_empty()
                && raw.len() <= NAME_LIMIT
                && !raw.contains(|c: char| c == '/' || c.is_whitespace() || c.is_control())
                // What is shown is what a tap opens.
                && name(raw) == *raw
        }) else {
            continue;
        };
        let target = row["target"].as_str().unwrap_or_default();
        let ssh = row["via"] != true && row["network"] != true && parsed(target).is_some();
        if ssh && is_saved(target, saved) {
            continue;
        }
        found.push(Suggestion {
            name: name(raw),
            source: Source::Herdr,
            online: row["state"].as_str().map(|state| state == "connected"),
            reach: if ssh {
                Reach::Ssh(target.to_owned())
            } else {
                Reach::Through(raw.to_owned())
            },
        });
        if found.len() == MOST {
            break;
        }
    }
    found
}

/// `tailscale status --json`: the other machines of a running tailnet, those
/// online first. Phones and tablets, this iPad among them, are left out.
fn peers(json: &Value, saved: &[Target]) -> Vec<Suggestion> {
    if json["BackendState"] != "Running" {
        return Vec::new();
    }
    let mut found = json["Peer"]
        .as_object()
        .into_iter()
        .flat_map(|peers| peers.values())
        .filter(|peer| {
            !peer["OS"].as_str().is_some_and(|os| {
                ["ios", "android", "tvos"].contains(&os.to_ascii_lowercase().as_str())
            })
        })
        .filter_map(|peer| {
            let address = peer["TailscaleIPs"]
                .as_array()?
                .iter()
                .filter_map(|ip| ip.as_str()?.parse::<Ipv4Addr>().ok())
                .find(|ip| ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64)?
                .to_string();
            let dns = peer["DNSName"].as_str().unwrap_or_default();
            let dns = dns.trim_end_matches('.');
            let label = dns.split('.').next().unwrap_or_default();
            let known = [address.as_str(), dns, label]
                .iter()
                .any(|known| !known.is_empty() && is_saved(known, saved));
            let shown = name(if label.is_empty() {
                peer["HostName"].as_str().unwrap_or(&address)
            } else {
                label
            });
            (!known).then(|| Suggestion {
                name: if shown.is_empty() {
                    address.clone()
                } else {
                    shown
                },
                source: Source::Tailscale,
                online: peer["Online"].as_bool(),
                reach: Reach::Ssh(address),
            })
        })
        .collect::<Vec<_>>();
    found.sort_by(|a, b| (b.online, &a.name).cmp(&(a.online, &b.name)));
    found.truncate(MOST);
    found
}

#[cfg(test)]
#[path = "suggestions_tests.rs"]
mod tests;
