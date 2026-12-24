//! One list from every source: a row for each machine that is not saved.
use super::{Address, Candidate, Source, SshTarget};
use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};
use std::net::IpAddr;

/// Rows shown at most.
pub const MAX_SUGGESTIONS: usize = 64;

/// One machine that is not saved yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    /// Its name, from the preferred source that has more than an address.
    pub name: String,
    /// Where it answers, from the preferred source. The account, and a full
    /// name for a bare one, may come from another source.
    pub address: Address,
    /// The route to it, first contacted first.
    pub jumps: Vec<Address>,
    /// The name its key is pinned under, when that is not its own.
    pub key_alias: Option<String>,
    /// The saved computer that named it, from the first source with one.
    pub seen_on: Option<SshTarget>,
    /// Everyone who reported it, most preferred first.
    pub sources: Vec<Source>,
}

impl Suggestion {
    /// The sources as a row shows them, such as `SSH config · Tailscale`.
    pub fn sources_text(&self) -> String {
        let names: Vec<&str> = self.sources.iter().map(|source| source.text()).collect();
        names.join(" · ")
    }
}

/// The list under the Add host form.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Suggestions {
    /// The machines, sorted by name.
    pub rows: Vec<Suggestion>,
    /// Machines over [`MAX_SUGGESTIONS`]. Sources take turns for the room,
    /// so a large tailnet leaves some for a config and this network.
    pub left_out: usize,
}

/// Merges everything the sources found, whatever order it came in, and hides
/// each machine that `saved` already has: the same host and port, for any
/// account. Call it again with all candidates when one source reports.
pub fn suggest(candidates: &[Candidate], saved: &[String]) -> Suggestions {
    // Within one source the order stays, so a config's first entry wins.
    let mut found: Vec<&Candidate> = candidates.iter().collect();
    found.sort_by_key(|candidate| candidate.source);

    let saved: BTreeSet<(String, u16)> = saved
        .iter()
        .filter_map(|text| SshTarget::parse(text).ok())
        .map(|target| (target.host().to_owned(), target.port()))
        .collect();
    let mut rows: Vec<Suggestion> = groups(&found)
        .into_iter()
        .filter(|group| {
            !group
                .iter()
                .flat_map(|candidate| places(candidate))
                .any(|(host, port)| saved.contains(&(host.to_owned(), port)))
        })
        .filter_map(|group| row(&group))
        .collect();
    rows.sort_by_cached_key(|row| (row.name.to_lowercase(), row.address.text()));
    let left_out = rows.len().saturating_sub(MAX_SUGGESTIONS);
    keep_a_share(&mut rows);
    Suggestions { rows, left_out }
}

/// Cuts the sorted rows to [`MAX_SUGGESTIONS`]. Each source keeps its first
/// row before any keeps a second one, and so on.
fn keep_a_share(rows: &mut Vec<Suggestion>) {
    let mut taken: BTreeMap<Option<Source>, usize> = BTreeMap::new();
    let turns: Vec<_> = rows
        .iter()
        .map(|row| {
            let source = row.sources.first().copied();
            let turn = taken.entry(source).or_default();
            *turn += 1;
            (*turn, source)
        })
        .collect();
    let mut order = turns.clone();
    order.sort_unstable();
    if let Some(last) = order.get(MAX_SUGGESTIONS - 1) {
        let mut turns = turns.iter();
        rows.retain(|_| turns.next().is_some_and(|turn| turn <= last));
    }
}

/// Every host name and address of a candidate, with its port.
fn places(candidate: &Candidate) -> impl Iterator<Item = (&str, u16)> {
    std::iter::once(candidate.address.host())
        .chain(candidate.also.iter().map(String::as_str))
        .map(|host| (host, candidate.address.port()))
}

/// The row for one machine. Its candidates are in order of preference.
fn row(group: &[&Candidate]) -> Option<Suggestion> {
    let best = group.first()?;
    let place = place(best, group);
    let user = account(best, group).map(str::to_owned);
    let mut sources: Vec<Source> = group.iter().map(|candidate| candidate.source).collect();
    sources.dedup();
    Some(Suggestion {
        name: group
            .iter()
            .map(|candidate| &candidate.name)
            .find(|name| name.parse::<IpAddr>().is_err())
            .unwrap_or(&best.name)
            .clone(),
        address: Address::from_parts(user, place.host(), place.port()).ok()?,
        jumps: best.jumps.clone(),
        key_alias: best.key_alias.clone(),
        seen_on: group.iter().find_map(|candidate| candidate.seen_on.clone()),
        sources,
    })
}

/// Where the machine of `group` answers. A bare name only resolves on some
/// networks, so a full name or an address on the same port replaces it. Behind
/// a jump, the jump resolves the name.
fn place<'a>(best: &'a Candidate, group: &[&'a Candidate]) -> &'a Address {
    let full = |address: &Address| address.host().contains(['.', ':']);
    if full(&best.address) || !best.jumps.is_empty() {
        return &best.address;
    }
    group
        .iter()
        .filter(|candidate| candidate.jumps.is_empty())
        .map(|candidate| &candidate.address)
        .find(|address| full(address) && address.port() == best.address.port())
        .unwrap_or(&best.address)
}

/// The account for the machine of `group`. A config entry without `User` only
/// assumes the account of its computer, so one that Herdr uses comes first.
/// Another entry's account stays out: `vps` is not `root` because `vps-root`
/// is.
fn account<'a>(best: &'a Candidate, group: &[&'a Candidate]) -> Option<&'a str> {
    let own = best.address.user();
    let assumed =
        best.source == Source::SshConfig && own == best.seen_on.as_ref().map(SshTarget::user);
    if own.is_some() && !assumed {
        return own;
    }
    let from = |wanted: &dyn Fn(&Candidate) -> bool| {
        group
            .iter()
            .filter(|candidate| wanted(candidate))
            .find_map(|candidate| candidate.address.user())
    };
    // `best` itself is the first with its alias.
    from(&|candidate| candidate.source != Source::SshConfig)
        .or_else(|| from(&|candidate| candidate.alias == best.alias))
}

/// Something two reports of one machine have in common.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Key<'a> {
    /// A host and port, seen from the end of a route.
    Place(Option<(&'a str, u16)>, &'a str, u16),
    /// The machine's own name in a local namespace, and its port.
    Label(&'a str, u16),
    /// A name in the SSH config of one computer, or of pasted text.
    Alias(Option<&'a SshTarget>, &'a str),
}

/// Sorts candidates into machines. Two that share a key are one machine, and
/// so are two that a third one links.
fn groups<'a>(found: &[&'a Candidate]) -> Vec<Vec<&'a Candidate>> {
    let unsure = Unsure::among(found);
    let mut owners: BTreeMap<Key<'_>, usize> = BTreeMap::new();
    // Each candidate points at an earlier one of its machine, or at itself.
    let mut links: Vec<usize> = Vec::with_capacity(found.len());
    for (at, candidate) in found.iter().enumerate() {
        links.push(at);
        for key in unsure.keys(candidate) {
            match owners.entry(key) {
                Entry::Vacant(free) => {
                    free.insert(at);
                }
                Entry::Occupied(owner) => {
                    let (a, b) = (first(&mut links, *owner.get()), first(&mut links, at));
                    links[a.max(b)] = a.min(b);
                }
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<&Candidate>> = BTreeMap::new();
    for (at, candidate) in found.iter().enumerate() {
        let first = first(&mut links, at);
        groups.entry(first).or_default().push(candidate);
    }
    groups.into_values().collect()
}

/// The earliest candidate of the machine that `at` belongs to.
fn first(links: &mut [usize], mut at: usize) -> usize {
    while links[at] != at {
        links[at] = links[links[at]];
        at = links[at];
    }
    at
}

/// Names that more than one machine has, so they cannot link two reports.
struct Unsure<'a> {
    labels: BTreeSet<(&'a str, u16)>,
    aliases: BTreeSet<&'a str>,
}

impl<'a> Unsure<'a> {
    fn among(found: &[&'a Candidate]) -> Self {
        let mut labels: BTreeMap<(&str, u16), &str> = BTreeMap::new();
        let mut aliases: BTreeMap<&str, (&Address, &[Address])> = BTreeMap::new();
        let mut unsure = Self {
            labels: BTreeSet::new(),
            aliases: BTreeSet::new(),
        };
        for candidate in found {
            let (host, port) = (candidate.address.host(), candidate.address.port());
            // Two tailnets may each have a `mini`.
            if let Some(label) = label(candidate).filter(|_| in_tailnet_dns(host))
                && *labels.entry((label, port)).or_insert(host) != host
            {
                unsure.labels.insert((label, port));
            }
            if candidate.source == Source::SshConfig
                && let Some(alias) = &candidate.alias
            {
                let here = (&candidate.address, &candidate.jumps[..]);
                let (address, jumps) = aliases.entry(alias).or_insert(here);
                if !address.same_place(here.0) || *jumps != here.1 {
                    unsure.aliases.insert(alias);
                }
            }
        }
        unsure
    }

    fn keys(&self, candidate: &'a Candidate) -> Vec<Key<'a>> {
        let (host, port) = (candidate.address.host(), candidate.address.port());
        let mut keys: Vec<Key<'_>> = places(candidate)
            .map(|(host, port)| {
                let from = candidate
                    .jumps
                    .last()
                    .filter(|_| is_local(host))
                    .map(|jump| (jump.host(), jump.port()));
                Key::Place(from, host, port)
            })
            .collect();
        if let Some(label) = label(candidate)
            && !(in_tailnet_dns(host) && self.labels.contains(&(label, port)))
        {
            keys.push(Key::Label(label, port));
        }
        if let Some(alias) = &candidate.alias {
            // Pasted text does not say whose config it is, so a Herdr on any
            // computer may mean it, while only one machine has that name.
            let sure = !self.aliases.contains(alias.as_str());
            let anywhere = candidate.source == Source::Herdr || candidate.seen_on.is_none();
            if sure && anywhere {
                keys.push(Key::Alias(None, alias));
            }
            if let Some(computer) = &candidate.seen_on {
                keys.push(Key::Alias(Some(computer), alias));
            }
        }
        keys
    }
}

fn in_tailnet_dns(host: &str) -> bool {
    host.ends_with(".ts.net")
}

/// The machine's own name, when its host is made from it, as Bonjour and
/// MagicDNS do: `mini.local`, `mini.tail1.ts.net` or a bare `mini`. Any other
/// domain gives no label, because `web.tokyo.example` and `web.osaka.example`
/// only look alike.
fn label(candidate: &Candidate) -> Option<&str> {
    if !candidate.jumps.is_empty() || candidate.address.ip().is_some() {
        return None;
    }
    let host = candidate.address.host();
    match host.split_once('.') {
        None => Some(host),
        Some((label, domain)) => (domain == "local" || in_tailnet_dns(host)).then_some(label),
    }
}

/// Whether `host` names different machines on different networks.
fn is_local(host: &str) -> bool {
    match host.parse::<IpAddr>().map(|address| address.to_canonical()) {
        Ok(IpAddr::V4(address)) => {
            address.is_private() || address.is_loopback() || address.is_link_local()
        }
        Ok(IpAddr::V6(address)) => {
            address.is_unique_local() || address.is_loopback() || address.is_unicast_link_local()
        }
        Err(_) => {
            !host.contains('.')
                || [".local", ".localhost", ".lan", ".internal", ".home.arpa"]
                    .iter()
                    .any(|domain| host.ends_with(domain))
        }
    }
}
