//! YT-3, YT-3b, YT-1b and the rule parity of YT-7: chains, the invariants
//! by name and by key, names independence, and that every table `validate`
//! accepts is one the SDK accepts.
use super::{
    mutants::{self, Mutant},
    pin_support::{K1, K2, Root, options, save_pinned},
    routes::{self, RouteError},
    ssh_options::SshOptions,
};
use crate::{Error, Result};
use herdr_ssh::{MAX_JUMPS, Target};
use sheprd_client::ssh::{RouteSpec, set_routes};

const A: &str = "u@a.example";
const B: &str = "u@b.example";
const C: &str = "u@c.example";
const D: &str = "u@d.example";
const E: &str = "u@e.example";
const H: &str = "u@h.example";

fn hosts(pairs: &[(&str, &[&str])]) -> Result<super::SavedHosts> {
    let mut entries = Vec::new();
    for (target, jumps) in pairs {
        if !jumps.is_empty() {
            entries.push((*target, options(jumps, None)?));
        }
    }
    let targets: Vec<&str> = pairs.iter().map(|(target, _)| *target).collect();
    Ok(super::pin_support::hosts(&targets, &entries))
}

#[test]
fn chain_follows_the_first_jump_only_and_lists_first_contacted_first() -> Result<()> {
    let saved = hosts(&[(A, &[]), (B, &[A]), (C, &[]), (H, &[B, C])])?;
    assert_eq!(
        routes::chain(&saved, A).map_err(Error::Route)?,
        Vec::<String>::new()
    );
    assert_eq!(routes::chain(&saved, B).map_err(Error::Route)?, [A]);
    // chain(H) = chain(B) ++ [B, C]; C's own route is not followed.
    assert_eq!(routes::chain(&saved, H).map_err(Error::Route)?, [A, B, C]);
    routes::validate(&saved).map_err(Error::Route)?;
    Ok(())
}

#[test]
fn validate_refuses_each_invariant_by_name_and_names_the_broken_route() -> Result<()> {
    // 1: a jump that is not saved.
    let saved = hosts(&[(H, &[A])])?;
    assert!(matches!(
        routes::validate(&saved),
        Err(RouteError::UnknownJump { target, jump }) if target == H && jump == A
    ));
    // 2: a cycle through first elements.
    let saved = hosts(&[(A, &[B]), (B, &[A])])?;
    assert!(matches!(
        routes::validate(&saved),
        Err(RouteError::Cycle { .. })
    ));
    // 3: more than MAX_JUMPS.
    let saved = hosts(&[(A, &[]), (B, &[A]), (C, &[B]), (D, &[C]), (H, &[D])])?;
    let error = routes::validate(&saved);
    assert!(matches!(&error, Err(RouteError::TooManyJumps { target }) if target == H));
    assert_eq!(
        error.err().map(|e| e.to_string()).unwrap_or_default(),
        "Saving this would make u@h.example's route longer than 3 jumps; the limit is 3."
    );
    assert_eq!(MAX_JUMPS, 3);
    // 4: a repeated host through another's chain, and the host itself.
    let saved = hosts(&[(A, &[]), (B, &[A]), (H, &[B, A])])?;
    assert!(matches!(routes::validate(&saved), Err(RouteError::Repeat { target }) if target == H));
    let saved = hosts(&[(A, &[H]), (H, &[A])])?;
    assert!(matches!(
        routes::validate(&saved),
        Err(RouteError::Cycle { .. })
    ));
    let saved = hosts(&[(A, &[]), ("v@h.example", &[A]), (H, &["v@h.example"])])?;
    assert!(
        matches!(routes::validate(&saved), Err(RouteError::SelfJump { target }) if target == H)
    );
    // 5: two hops sharing a pin name through an alias.
    let mut saved = hosts(&[(A, &[]), (H, &[A])])?;
    saved
        .ssh_options
        .insert(H.into(), options(&[A], Some("a.example"))?);
    assert!(matches!(
        routes::validate(&saved),
        Err(RouteError::RepeatPinName { target, pin_name }) if target == H && pin_name == "a.example"
    ));
    Ok(())
}

#[test]
fn a_write_that_breaks_another_hosts_route_is_refused_naming_that_host() -> Result<()> {
    let root = Root::new("yt3")?;
    let store = root.store();
    for target in [A, B, C] {
        store.save_host(target, None, None, None)?;
    }
    store.save_host(D, None, Some(&options(&[C], None)?), None)?;
    store.save_host(H, None, Some(&options(&[D], None)?), None)?;
    // H is 2 jumps long (C, D). Giving C two jumps makes H's chain 4 long.
    let error = store
        .save_host(C, None, Some(&options(&[A, B], None)?), None)
        .err()
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert_eq!(
        error,
        "Saving this would make u@h.example's route longer than 3 jumps; the limit is 3."
    );
    assert_eq!(store.load_hosts()?.options_of(C), SshOptions::default());
    Ok(())
}

/// YT-3b: a destination whose pins hold a jump's key is refused, naming the
/// host whose route it is, also when another host's write makes the route.
fn row_3b(root: &Root) -> std::result::Result<(), String> {
    let text = |result: Result<super::SavedHosts>| match result {
        Ok(_) => "accepted".to_owned(),
        Err(error) => error.to_string(),
    };
    let store = root.store();
    save_pinned(root, &[(A, K1), (H, K1), (B, K2)]).map_err(|e| e.to_string())?;
    let shared = text(store.save_host(
        H,
        None,
        Some(&options(&[A], None).map_err(|e| e.to_string())?),
        None,
    ));
    if shared != "u@a.example answered with its own key for u@h.example." {
        return Err(format!("H through A was not refused: {shared}"));
    }
    // H reaches B through C; C's write puts A before C, so H's chain holds A.
    store
        .save_host(C, None, None, None)
        .map_err(|e| e.to_string())?;
    store
        .save_host(
            H,
            None,
            Some(&options(&[C], None).map_err(|e| e.to_string())?),
            None,
        )
        .map_err(|e| e.to_string())?;
    let other = text(store.save_host(
        C,
        None,
        Some(&options(&[A], None).map_err(|e| e.to_string())?),
        None,
    ));
    if other != "u@a.example answered with its own key for u@h.example." {
        return Err(format!("C's write did not name H: {other}"));
    }
    Ok(())
}

#[test]
fn yt_3b_a_jump_key_on_the_destination_is_refused() -> std::result::Result<(), String> {
    row_3b(&Root::new("yt3b").map_err(|e| e.to_string())?)
}

#[test]
fn yt_3b_nc_without_the_key_check_the_row_fails() -> Result<()> {
    let root = Root::new("yt3b-nc")?;
    let failed = mutants::with(Mutant::NoKeyCheck, || row_3b(&root));
    assert_eq!(
        failed,
        Err("H through A was not refused: accepted".to_owned())
    );
    Ok(())
}

/// YT-1b: `routes::spec` and `routes::table` do not read display names.
#[test]
fn routes_are_the_same_with_and_without_display_names() -> Result<()> {
    let mut named = hosts(&[(A, &[]), (B, &[A]), (H, &[B])])?;
    for (index, target) in [A, B, H].iter().enumerate() {
        named.names.insert(
            (*target).to_owned(),
            format!("{} name {index}", [B, H, A][index]),
        );
    }
    let mut unnamed = named.clone();
    unnamed.names.clear();
    for target in [A, B, H] {
        assert_eq!(
            routes::spec(&named, target, &named.options_of(target)).ok(),
            routes::spec(&unnamed, target, &unnamed.options_of(target)).ok()
        );
    }
    assert_eq!(routes::table(&named).ok(), routes::table(&unnamed).ok(),);
    Ok(())
}

/// YT-7 rule parity: every generated set `validate` accepts gives specs
/// `RouteSpec::new` accepts and a table `set_routes` accepts.
#[test]
fn every_table_validate_accepts_the_sdk_accepts() -> Result<()> {
    let targets = [A, B, C, D, E];
    let mut accepted = 0;
    let mut refused = 0;
    // Each host jumps through nothing or one or two earlier-or-later hosts.
    for seed in 0u32..400 {
        let mut entries: Vec<(&str, SshOptions)> = Vec::new();
        for (index, target) in targets.iter().enumerate() {
            let pick = (seed / 5u32.pow(u32::try_from(index).unwrap_or(0) % 3)) % 7;
            let jumps: Vec<&str> = match pick {
                0 | 1 => vec![],
                2..=5 => vec![targets[(index + pick as usize) % targets.len()]],
                _ => vec![
                    targets[(index + 1) % targets.len()],
                    targets[(index + 2) % targets.len()],
                ],
            };
            let alias = (seed % 11 == index as u32).then_some("shared.example");
            if !jumps.is_empty() || alias.is_some() {
                entries.push((*target, options(&jumps, alias)?));
            }
        }
        let saved = super::pin_support::hosts(&targets, &entries);
        if routes::validate(&saved).is_err() {
            refused += 1;
            continue;
        }
        accepted += 1;
        let table = routes::table(&saved).map_err(Error::Route)?;
        assert_eq!(table.len(), targets.len(), "direct hosts are in the table");
        // The SDK's table checks (`set_routes` keeps nothing off iOS): each
        // key parses to its spec's target, one entry per target, at most 32.
        let mut seen = Vec::new();
        for (target, spec) in &table {
            let again = RouteSpec::new(
                spec.target().clone(),
                spec.pin_name().clone(),
                spec.jumps().to_vec(),
            );
            assert!(again.is_ok(), "{target}: {spec:?}");
            assert_eq!(Target::parse(target).ok().as_ref(), Some(spec.target()));
            assert!(!seen.contains(spec.target()), "{target} twice");
            seen.push(spec.target().clone());
        }
        assert!(table.len() <= sheprd_client::ssh::MAX_ROUTED_HOSTS);
        assert!(set_routes(table).is_ok());
    }
    assert!(
        accepted > 0 && refused > 0,
        "{accepted} accepted, {refused} refused"
    );
    Ok(())
}

#[test]
fn pending_after_adds_the_target_and_replaces_its_options() -> Result<()> {
    let saved = hosts(&[(A, &[]), (B, &[A])])?;
    let pending = routes::pending_after(&saved, H, &options(&[B], None)?);
    assert_eq!(pending.targets, [A, B, H]);
    assert_eq!(pending.options_of(H).jumps, [B]);
    let cleared = routes::pending_after(&saved, B, &SshOptions::default());
    assert_eq!(cleared.targets, [A, B]);
    assert!(!cleared.ssh_options.contains_key(B));
    // An alias is the pin name; a jump's pin name comes from the saved hosts.
    let aliased = routes::pending_after(&saved, H, &options(&[B], Some("h-alias.example"))?);
    let spec = routes::spec(&aliased, H, &aliased.options_of(H)).map_err(Error::Route)?;
    assert_eq!(spec.pin_name().as_str(), "h-alias.example");
    assert_eq!(
        spec.jumps()
            .iter()
            .map(|hop| hop.pin_name().as_str())
            .collect::<Vec<_>>(),
        ["a.example", "b.example"]
    );
    Ok(())
}
