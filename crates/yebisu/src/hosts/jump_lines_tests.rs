//! YT-6: each jump's set of next hops (C1.5), and the too-long reason.
use super::{
    jump_lines::next_hops,
    pin_support::{hosts, options},
    route_messages, routes,
};
use crate::Result;
use herdr_ssh::{ClientKey, JumpLineError, PermitSet};
use p256::ecdsa::{Signature, SigningKey, signature::Signer as _};

const PRO_DEV: &str = "sh1@pro-dev.home.local";
const PRO_DEV2: &str = "sh1@pro-dev2.home.local";
const BOX: &str = "alex@box.home.local";
const MINI: &str = "alex@mini.home.local:2222";
const V6: &str = "alex@[FE80::1]:2200";

fn entries(set: &PermitSet) -> Vec<&str> {
    set.iter().map(|permit| permit.as_str()).collect()
}

#[test]
fn each_jump_lists_the_next_host_of_every_route_through_it() -> Result<()> {
    // box via pro-dev2 via pro-dev; mini and the IPv6 host via pro-dev.
    let saved = hosts(
        &[PRO_DEV, PRO_DEV2, BOX, MINI, V6],
        &[
            (PRO_DEV2, options(&[PRO_DEV], None)?),
            (BOX, options(&[PRO_DEV2], None)?),
            (MINI, options(&[PRO_DEV], None)?),
            (V6, options(&[PRO_DEV], None)?),
        ],
    );
    let lines = next_hops(&saved);
    assert_eq!(lines.keys().collect::<Vec<_>>(), [PRO_DEV, PRO_DEV2]);
    // Sorted, unioned over routes, and the same for every order of routes.
    assert_eq!(
        entries(&lines[PRO_DEV]),
        [
            "[fe80::1]:2200",
            "mini.home.local:2222",
            "pro-dev2.home.local:22"
        ]
    );
    assert_eq!(entries(&lines[PRO_DEV2]), ["box.home.local:22"]);
    let mut reversed = saved.clone();
    reversed.targets.reverse();
    assert_eq!(next_hops(&reversed), lines);
    Ok(())
}

#[test]
fn the_pending_route_is_included_and_a_removed_route_is_gone() -> Result<()> {
    let saved = hosts(&[PRO_DEV, BOX, MINI], &[(MINI, options(&[PRO_DEV], None)?)]);
    let pending = routes::pending_after(&saved, BOX, &options(&[PRO_DEV], None)?);
    assert_eq!(
        entries(&next_hops(&pending)[PRO_DEV]),
        ["box.home.local:22", "mini.home.local:2222"]
    );
    let removed = routes::pending_after(&saved, MINI, &Default::default());
    assert!(next_hops(&removed).is_empty());
    Ok(())
}

fn software_key() -> ClientKey {
    let signing = SigningKey::from_slice(&[3; 32]).unwrap_or_else(|e| panic!("{e}"));
    let public = signing
        .verifying_key()
        .to_sec1_point(false)
        .as_bytes()
        .to_vec();
    ClientKey::new(public, move |message| {
        let signature: Signature = signing.sign(message);
        Ok(signature.to_bytes().into())
    })
    .unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn a_set_over_the_line_limit_gives_the_too_long_reason() -> Result<()> {
    // 31 destinations with 253-byte host names through one jump.
    let label = "a".repeat(63);
    let targets: Vec<String> = (0..31)
        .map(|index| format!("u@{label}.{label}.{label}.h{index:0>60}"))
        .collect();
    let mut all: Vec<&str> = vec![PRO_DEV];
    all.extend(targets.iter().map(String::as_str));
    let routed: Vec<(&str, super::ssh_options::SshOptions)> = targets
        .iter()
        .map(|target| Ok((target.as_str(), options(&[PRO_DEV], None)?)))
        .collect::<Result<_>>()?;
    let saved = hosts(&all, &routed);
    let lines = next_hops(&saved);
    assert_eq!(lines[PRO_DEV].iter().count(), 31);
    let key = software_key();
    assert!(matches!(
        key.jump_line("ipad", &lines[PRO_DEV]),
        Err(JumpLineError::TooLong { .. })
    ));
    assert_eq!(
        route_messages::line_too_long(PRO_DEV),
        "The line for sh1@pro-dev.home.local is too long for sshd (over 8 KB). \
         Route fewer hosts through sh1@pro-dev.home.local."
    );
    // Positive control: one destination makes a line.
    let one = hosts(&[PRO_DEV, BOX], &[(BOX, options(&[PRO_DEV], None)?)]);
    assert!(key.jump_line("ipad", &next_hops(&one)[PRO_DEV]).is_ok());
    Ok(())
}
