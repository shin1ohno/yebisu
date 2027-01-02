//! Machines a connected Herdr already has in its own list.
use super::{Address, Candidate, Source, SshTarget, route};

/// Targets read from one list at most; the rest are left out.
const MAX_KNOWN: usize = 256;

/// Rows for the SSH targets that the Herdr on `seen_on` lists. A target there
/// may be an alias of that computer's SSH config, so it joins the config
/// entry of that name. Text outside the grammar is skipped.
pub fn known_to_herdr(targets: &[String], seen_on: Option<&SshTarget>) -> Vec<Candidate> {
    targets
        .iter()
        .take(MAX_KNOWN)
        .filter_map(|text| {
            let address = Address::parse(text).ok()?;
            let jumps = route(&address, Vec::new(), seen_on).ok()?;
            // An alias is written without a port, and its case counts.
            let host = text.split_once('@').map_or(text.as_str(), |(_, host)| host);
            let alias = (!host.contains(':')).then(|| host.to_owned());
            Some(Candidate {
                alias,
                jumps,
                seen_on: seen_on.cloned(),
                ..Candidate::new(Source::Herdr, address.host(), address.clone())
            })
        })
        .collect()
}
