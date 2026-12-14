//! U1 (plan 3.9, YT-9 rows): the live summary under the SSH options field.
use super::*;
use crate::{
    hosts::ssh_options::SshOptions,
    setup::{Reply, Setup},
};

const A: &str = "a@a.home.local";
const B: &str = "b@b.home.local";
const C: &str = "c@c.home.local";
const D: &str = "d@d.home.local";
const E: &str = "e@e.home.local";
const X: &str = "x@x.home.local";

fn through(jumps: &[&str]) -> SshOptions {
    SshOptions {
        jumps: jumps.iter().map(|jump| (*jump).to_owned()).collect(),
        host_key_alias: None,
    }
}

/// `targets` saved, each `(target, jumps)` routed, the first selected.
fn saved(targets: &[&str], routes: &[(&str, &[&str])]) -> SavedHosts {
    SavedHosts {
        targets: targets.iter().map(|target| (*target).to_owned()).collect(),
        selected: targets.first().map(|t| (*t).to_owned()).unwrap_or_default(),
        names: Default::default(),
        ssh_options: routes
            .iter()
            .map(|(target, jumps)| ((*target).to_owned(), through(jumps)))
            .collect(),
    }
}

/// A, B through A, C direct.
fn home() -> SavedHosts {
    saved(&[A, B, C], &[(B, &[A])])
}

fn code(summary: &Summary) -> String {
    summary.options.qa_code()
}

#[test]
fn a_direct_host_is_checked_under_its_own_name() {
    let summary = summarize(&home(), X, "");
    assert_eq!(summary.text, "Direct · key checked as x.home.local");
    assert_eq!(summary.options, TypedOptions::Valid(SshOptions::default()));
    assert!(summary.chain.is_empty() && summary.also.is_empty());
    assert!(!summary.alias());
}

#[test]
fn a_jump_shows_the_whole_chain_as_saved_targets() {
    let summary = summarize(&home(), X, "-J b@b.home.local");
    assert_eq!(code(&summary), "ok");
    assert_eq!(summary.chain, vec![A.to_owned(), B.to_owned()]);
    assert_eq!(
        summary.text,
        "Through a@a.home.local, then b@b.home.local · key checked as x.home.local"
    );
    assert_eq!(summary.options, TypedOptions::Valid(through(&[B])));
}

#[test]
fn an_alias_names_the_key_it_is_checked_as() {
    let summary = summarize(
        &home(),
        "sh1@100.126.36.47",
        "-o BatchMode=yes -o HostKeyAlias=work-pro.home.local -o ConnectTimeout=10",
    );
    assert_eq!(code(&summary), "ok");
    assert_eq!(summary.text, "Direct · key checked as work-pro.home.local");
    assert!(summary.alias());
}

#[test]
fn no_host_yet_shows_the_route_alone() {
    let summary = summarize(&home(), "", "-J a@a.home.local");
    assert_eq!(code(&summary), "ok");
    assert_eq!(summary.text, "Through a@a.home.local");
    let aliased = summarize(&home(), " ", "-o HostKeyAlias=work-pro.home.local");
    assert_eq!(aliased.text, "Direct · key checked as work-pro.home.local");
}

#[test]
fn a_refused_text_gives_its_code_and_reason() {
    for (text, want, reason) in [
        (
            "-J pro-dev",
            "hop-not-target",
            "A jump is written as user@host[:port]: pro-dev.",
        ),
        (
            "-i x",
            "identity-file",
            "This iPad signs with its own device key; key files are not used.",
        ),
        (
            "-o ProxyCommand=x",
            "command",
            "Running a command to connect is not supported; use -J with saved hosts.",
        ),
        (
            "-J z@z.home.local",
            "unknown-hop",
            "z@z.home.local is not a saved host. Add it in Hosts first.",
        ),
    ] {
        let summary = summarize(&home(), X, text);
        assert_eq!(code(&summary), format!("error:{want}"), "{text}");
        assert_eq!(summary.text, reason, "{text}");
        assert!(
            summary.chain.is_empty(),
            "{text}: a refused text has no route"
        );
    }
}

#[test]
fn a_saved_host_cannot_be_its_own_jump() {
    let summary = summarize(&home(), A, "-J a@a.home.local");
    assert_eq!(code(&summary), "error:self-jump");
    assert_eq!(summary.text, "The jump cannot be the host itself.");
}

#[test]
fn a_loop_through_the_saved_routes_is_refused() {
    // B already reaches A's network through A: A through B goes round.
    let summary = summarize(&home(), A, "-J b@b.home.local");
    assert_eq!(code(&summary), "error:repeat");
    assert_eq!(summary.text, "This route repeats a@a.home.local.");
}

#[test]
fn the_chain_through_a_jumps_route_has_at_most_three_jumps() {
    let long = saved(&[A, B, C, D], &[(B, &[A]), (C, &[B]), (D, &[C])]);
    let summary = summarize(&long, X, "-J d@d.home.local");
    assert_eq!(code(&summary), "error:too-many-jumps");
    assert_eq!(summary.text, "Too many jumps (the limit is 3).");
}

#[test]
fn a_change_that_breaks_another_hosts_route_names_that_host() {
    let long = saved(&[A, B, C, D, E], &[(B, &[A]), (C, &[B]), (D, &[C])]);
    let summary = summarize(&long, A, "-J e@e.home.local");
    assert_eq!(code(&summary), "error:too-many-jumps");
    assert_eq!(
        summary.text,
        "Saving this would make d@d.home.local's route longer than 3 jumps; the limit is 3."
    );
}

#[test]
fn a_chain_that_repeats_a_host_is_refused() {
    // X through B then A: B's own route is A, so A comes twice.
    let summary = summarize(&home(), X, "-J b@b.home.local,a@a.home.local");
    assert_eq!(code(&summary), "error:repeat");
    assert_eq!(summary.text, "This route repeats a@a.home.local.");
}

#[test]
fn a_chain_that_shares_a_key_name_is_refused() {
    let summary = summarize(&home(), X, "-J b@b.home.local -o HostKeyAlias=a.home.local");
    assert_eq!(code(&summary), "error:repeat-pin-name");
    assert_eq!(
        summary.text,
        "Two hosts in this route share the key name a.home.local."
    );
}

#[test]
fn a_host_reached_through_its_own_dependant_is_refused() {
    // B goes through C, then A. A through B would pass A itself.
    let set = saved(&[A, B, C], &[(B, &[C, A])]);
    let summary = summarize(&set, A, "-J b@b.home.local");
    assert_eq!(code(&summary), "error:self-jump");
    assert_eq!(summary.text, "The jump cannot be the host itself.");
}

#[test]
fn other_hosts_whose_route_changes_are_listed() {
    let summary = summarize(&home(), A, "-J c@c.home.local");
    assert_eq!(code(&summary), "ok");
    assert_eq!(
        summary.text,
        "Through c@c.home.local · key checked as a.home.local"
    );
    assert_eq!(summary.also, vec![B.to_owned()], "B goes through A");
    assert!(summarize(&home(), C, "-J a@a.home.local").also.is_empty());
}

#[test]
fn the_hosts_row_shows_its_route() {
    let set = saved(&[A, B, C], &[(B, &[A]), (C, &[B])]);
    assert_eq!(via(&set, A), "");
    assert_eq!(via(&set, B), " · via a@a.home.local");
    assert_eq!(via(&set, C), " · via a@a.home.local → b@b.home.local");
    let unknown = saved(&[C], &[(C, &[A])]);
    assert_eq!(via(&unknown, C), "", "a route that does not resolve");
}

/// B2: the sheet's saved hosts never carry display names, so no summary,
/// row or note can show one.
#[test]
fn the_saved_hosts_carry_no_display_name() {
    let mut set = home();
    set.names.insert(A.into(), "pro-dev".into());
    let mut setup = Setup::default();
    setup.apply(Ok(Reply::Hosts(set.clone(), String::new())));
    let seen = saved_hosts(&setup);
    assert!(seen.names.is_empty());
    assert_eq!(seen.targets, set.targets);
    assert_eq!(seen.ssh_options, set.ssh_options);
    let summary = summarize(&seen, X, "-J b@b.home.local");
    assert!(!summary.text.contains("pro-dev"), "{}", summary.text);
    assert_eq!(saved_text(&setup, B), "-J a@a.home.local");
    assert_eq!(saved_text(&setup, A), "");
}

#[test]
fn the_qa_fixture_adds_its_targets_once_and_only_when_asked() {
    let mut set = home();
    add_qa_fixture(&mut set, false);
    assert_eq!(set, home());
    set.targets.push(QA_FIXTURE_TARGETS[0].to_owned());
    add_qa_fixture(&mut set, true);
    add_qa_fixture(&mut set, true);
    let mut want = home().targets;
    want.extend(QA_FIXTURE_TARGETS.map(str::to_owned));
    assert_eq!(set.targets, want);
    assert_eq!(
        set.ssh_options,
        home().ssh_options,
        "nothing but targets is added"
    );
    // YT-11's cases over the fixture.
    let summary = summarize(&set, "qa@target.invalid", "-J qa@qa-alpha.invalid");
    assert_eq!(code(&summary), "ok");
    assert_eq!(summary.chain, vec!["qa@qa-alpha.invalid".to_owned()]);
    assert_eq!(
        code(&summarize(&set, "qa@target.invalid", "-J pro-dev")),
        "error:hop-not-target"
    );
    // The fixture is off in host tests, which are not a Simulator build.
    assert!(!qa_fixture_enabled());
}
