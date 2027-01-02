//! What a tap on a suggested machine writes into the Add host form.
use super::{Address, MAX_JUMPS, SshTarget, Suggestion};

/// The fields of the Add host form after a tap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filled {
    /// The Host field: `user@host[:port]`, or without the user.
    pub host: String,
    /// The suggested name. A name typed by hand stays.
    pub name: String,
    /// The SSH options field: `-J` and `HostKeyAlias`, or empty.
    pub options: String,
    /// Whether the person still has to write the account.
    pub needs_user: bool,
    /// Jumps that are not saved hosts yet, first contacted first. They must
    /// be added before this machine.
    pub missing_jumps: Vec<String>,
}

impl Filled {
    /// Whether the host key can be read without another field.
    pub fn ready(&self) -> bool {
        !self.needs_user && self.missing_jumps.is_empty()
    }
}

/// The form for `suggestion`. The row's own account wins; without one, the
/// account in `typed`, the text now in the Host field, stays. `saved` are the
/// saved targets, because a jump must be one of them.
pub fn fill(suggestion: &Suggestion, typed: &str, saved: &[String]) -> Filled {
    fill_route(suggestion, &suggestion.jumps, typed, saved)
}

/// The same form with a route through the computer that listed the machine,
/// for when a direct scan fails. `None` when there is no such computer, it is
/// already on the route or the machine itself, or the route is full.
pub fn fill_through(suggestion: &Suggestion, typed: &str, saved: &[String]) -> Option<Filled> {
    let computer = Address::from(suggestion.seen_on.as_ref()?);
    let jumps = &suggestion.jumps;
    if jumps.len() >= MAX_JUMPS
        || computer.same_place(&suggestion.address)
        || jumps.iter().any(|jump| jump.same_place(&computer))
    {
        return None;
    }
    let mut route = vec![computer];
    route.extend(jumps.iter().cloned());
    Some(fill_route(suggestion, &route, typed, saved))
}

fn fill_route(suggestion: &Suggestion, jumps: &[Address], typed: &str, saved: &[String]) -> Filled {
    let address = &suggestion.address;
    let address = typed
        .split_once('@')
        .filter(|_| address.user().is_none())
        .and_then(|(user, _)| address.with_user(user.trim_start()).ok())
        .unwrap_or_else(|| address.clone());

    let mut missing_jumps = Vec::new();
    let mut hops = Vec::new();
    if !jumps.is_empty() {
        let saved: Vec<Address> = saved
            .iter()
            .filter_map(|text| SshTarget::parse(text).ok())
            .map(|target| Address::from(&target))
            .collect();
        for jump in jumps {
            match saved_jump(jump, &saved) {
                Some(saved) => hops.push(saved.text()),
                None => {
                    hops.push(jump.text());
                    missing_jumps.push(jump.text());
                }
            }
        }
    }
    let mut options = Vec::new();
    if !hops.is_empty() {
        options.push(format!("-J {}", hops.join(",")));
    }
    if let Some(alias) = &suggestion.key_alias {
        options.push(format!("-o HostKeyAlias={alias}"));
    }
    Filled {
        host: address.text(),
        name: suggestion.name.clone(),
        options: options.join(" "),
        needs_user: address.user().is_none(),
        missing_jumps,
    }
}

/// The saved host to use for `jump`: the same target, or else the only one at
/// that place, whose account is known to work.
fn saved_jump<'a>(jump: &Address, saved: &'a [Address]) -> Option<&'a Address> {
    let mut there = saved.iter().filter(|target| target.same_place(jump));
    if let Some(exact) = there.clone().find(|target| *target == jump) {
        return Some(exact);
    }
    match (there.next(), there.next()) {
        (only, None) => only,
        _ => None,
    }
}
