//! The host list as text, to carry it to another iPad (App Store review
//! 10988304163): addresses, names and SSH options. Never a key: each iPad
//! signs with its own, and a host key trusted on one iPad has to be compared
//! again on the other. The text may come from anywhere, so it is read like
//! typed input, adds hosts only, and never makes one trusted.
use super::{MAX_SAVED_HOSTS, SavedHosts, Store, routes};
use crate::{Error, Result, host_text::excerpt};
use herdr_ssh::{PinName, Target};

/// Says what the text is, and that it is not the saved-hosts file.
const KIND: &str = "yebisu-hosts";
/// The limit of the saved-hosts file.
pub(crate) const MAX_BYTES: usize = 65_536;

/// What an import did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Added {
    pub(crate) added: usize,
    pub(crate) already: usize,
    /// Would share a key with a host at another address: be trusted by one
    /// confirmed there, or have its own trusted there. Or it goes through a
    /// host left out.
    pub(crate) left_out: usize,
}

impl Added {
    #[cfg_attr(
        not(any(target_os = "ios", test)),
        allow(dead_code, reason = "only the iPad runs the import job")
    )]
    pub(crate) fn text(self) -> String {
        let hosts = |count: usize| if count == 1 { "host" } else { "hosts" };
        let mut text = match self.added {
            0 => "No new host.".to_owned(),
            added => format!(
                "Added {added} {}. Open each and compare its key before you trust it.",
                hosts(added)
            ),
        };
        if self.already > 0 {
            text.push_str(&format!(" {} already here.", self.already));
        }
        if self.left_out > 0 {
            text.push_str(&format!(
                " Left out {} {} that would share another host's key.",
                self.left_out,
                hosts(self.left_out)
            ));
        }
        text
    }
}

fn unreadable(what: &str) -> Error {
    Error::HostList(what.to_owned())
}

/// `saved` as text. The selection stays behind: it is this iPad's.
pub(crate) fn export(saved: &SavedHosts) -> String {
    let mut value = saved.encode();
    if let Some(fields) = value.as_object_mut() {
        fields.remove("selected");
        fields.insert("kind".into(), KIND.into());
    }
    value.to_string()
}

/// The hosts in `text`, checked as strictly as the saved-hosts file.
fn read(text: &str) -> Result<SavedHosts> {
    if text.len() > MAX_BYTES {
        return Err(unreadable("it is too large"));
    }
    let mut value: serde_json::Value = serde_json::from_str(text.trim())
        .map_err(|_| unreadable("the clipboard has no yebisu host list"))?;
    if value["kind"] != KIND {
        return Err(unreadable("the clipboard has no yebisu host list"));
    }
    // The file's rule: a list selects one of its hosts.
    let first = value["targets"][0].clone();
    value["selected"] = if first.is_string() { first } else { "".into() };
    let mut hosts = SavedHosts::decode(value.to_string().as_bytes()).map_err(|error| {
        // It may quote the text.
        let reason = match error {
            Error::Storage(error) => error.to_string(),
            error => error.to_string(),
        };
        unreadable(excerpt(reason.as_bytes()).trim_end_matches('.'))
    })?;
    if hosts
        .targets
        .iter()
        .any(|host| crate::shell::demo::is(host))
    {
        return Err(unreadable("it holds the demo's made-up host"));
    }
    // A name is only shown: without marks that make it look like another.
    hosts.names.retain(|_, name| {
        *name = excerpt(name.as_bytes());
        !name.is_empty()
    });
    Ok(hosts)
}

fn same(a: &str, b: &str) -> bool {
    a == b || matches!((Target::parse(a), Target::parse(b)), (Ok(a), Ok(b)) if a == b)
}

/// Whether the pins under `name`, if any, are for `target`'s own address: a
/// saved host there uses them.
fn used_here(saved: &SavedHosts, target: &str, name: &PinName) -> bool {
    saved.targets.iter().any(|other| {
        routes::same_address(other, target)
            && routes::pin_name(saved, other).is_ok_and(|other| other == *name)
    })
}

/// Whether `name` is the address of a host of `hosts` other than `target`'s.
fn names_another(hosts: &SavedHosts, target: &str, name: &PinName) -> bool {
    hosts.targets.iter().any(|other| {
        !routes::same_address(other, target)
            && Target::parse(other).is_ok_and(|other| other.pin_name() == *name)
    })
}

/// Whether a saved host at another address keeps its key under `name`.
fn used_elsewhere(saved: &SavedHosts, target: &str, name: &PinName) -> bool {
    saved.targets.iter().any(|other| {
        !routes::same_address(other, target)
            && routes::pin_name(saved, other).is_ok_and(|other| other == *name)
    })
}

/// `before` with the hosts of `incoming` it does not have. A saved host keeps
/// its name and options.
fn merge(
    before: &SavedHosts,
    incoming: &SavedHosts,
    pinned: &dyn Fn(&PinName) -> Result<bool>,
) -> Result<(SavedHosts, Added)> {
    let known = |target: &str| {
        let mut saved = before.targets.iter();
        saved.find(|saved| same(saved, target)).cloned()
    };
    let mut fresh: Vec<&String> = Vec::new();
    let mut answer = Added::default();
    for target in &incoming.targets {
        if known(target).is_some() {
            answer.already += 1;
            continue;
        }
        let name = routes::pin_name(incoming, target)?;
        // Two hosts of the list may share an alias that is no address: the
        // Trust step names both. Any other sharing is not taken from a list.
        let shares = pinned(&name)?
            || used_elsewhere(before, target, &name)
            || names_another(before, target, &name)
            || names_another(incoming, target, &name);
        if !shares || used_here(before, target, &name) {
            fresh.push(target);
        }
    }
    // A host left out takes those that go through it with it.
    loop {
        let count = fresh.len();
        let there = fresh.clone();
        fresh.retain(|target| {
            let options = incoming.options_of(target);
            let mut jumps = options.jumps.iter();
            jumps.all(|jump| known(jump).is_some() || there.contains(&jump))
        });
        if fresh.len() == count {
            break;
        }
    }
    answer.added = fresh.len();
    answer.left_out = incoming.targets.len() - answer.already - answer.added;
    let mut after = before.clone();
    for target in fresh {
        after.targets.push(target.clone());
        if let Some(name) = incoming.names.get(target) {
            after.names.insert(target.clone(), name.clone());
        }
        let mut options = incoming.options_of(target);
        for jump in &mut options.jumps {
            // A saved host may be written another way here.
            if let Some(saved) = known(jump) {
                *jump = saved;
            }
        }
        if !options.is_empty() {
            after.ssh_options.insert(target.clone(), options);
        }
    }
    if after.targets.len() > MAX_SAVED_HOSTS {
        return Err(unreadable("there would be more than 32 saved hosts"));
    }
    if after.selected.is_empty() {
        after.selected = after.targets.first().cloned().unwrap_or_default();
    }
    Ok((after, answer))
}

impl Store {
    /// Adds the hosts in `text`.
    pub(crate) fn import(&self, text: &str) -> Result<(SavedHosts, Added)> {
        let incoming = read(text)?;
        self.add_hosts(|before, pinned| merge(before, &incoming, pinned))
    }
}
