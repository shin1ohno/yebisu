//! YT-9e (plan-3 5.4, review N11 and N12): the SSH options in the Add host
//! and Edit host flow. An options edit clears the scan; a scan reply is
//! bound to (target, canonical options); Edit with a Trust step saves the
//! options at Trust, without one after sign-in; a routed `New` keeps Trust
//! disabled until "I compared…" is on, a direct one does not need it. The
//! last rule has a negative-control pair: without the gate its row fails.
use super::*;
use herdr_ssh::PinName;

const HOST: &str = "sh1@box.home.local";
const JUMP: &str = "sh1@pro-dev.home.local";
const FINGERPRINT: &str = "ED25519 SHA256:JOTFRvCkuEl2HbyffolO4A+q4cUOVf0UHhWQLrlaEiU";

fn through(jump: &str) -> SshOptions {
    SshOptions {
        jumps: vec![jump.to_owned()],
        host_key_alias: None,
    }
}

fn aliased(name: &str) -> SshOptions {
    SshOptions {
        jumps: Vec::new(),
        host_key_alias: PinName::alias(name).ok(),
    }
}

fn new_key() -> ScanOutcome {
    ScanOutcome::New {
        fingerprint: FINGERPRINT.into(),
    }
}

/// A session for `HOST` whose field holds `options`, scanned, with the
/// reply `outcome`.
fn scanned(
    mode: SheetMode,
    text: &str,
    options: &SshOptions,
    outcome: ScanOutcome,
) -> AddHostSession {
    let mut session = AddHostSession::new(mode, HOST);
    // An empty field already holds the default options: nothing to change.
    session
        .flow
        .sync_options(text, TypedOptions::Valid(options.clone()));
    assert_eq!(session.flow.options.valid(), Some(options));
    assert_eq!(session.begin_scan().as_deref(), Some(HOST));
    session.finish_bound_scan(HOST, options, outcome);
    session
}

#[test]
fn an_options_edit_clears_the_scan() {
    let mut session = scanned(SheetMode::Add, "-J x", &through(JUMP), new_key());
    assert_eq!(session.flow.step, AddHostStep::Trust);
    assert!(session.flow.set_compared(true));
    assert!(
        session
            .flow
            .sync_options("", TypedOptions::Valid(SshOptions::default()))
    );
    assert_eq!(session.flow.step, AddHostStep::Address);
    assert_eq!(session.flow.scanned_fingerprint, None);
    assert_eq!(session.flow.scanned_options, None);
    assert!(!session.flow.compared, "a new route is compared anew");
    assert!(!session.flow.can_trust());
    assert_eq!(session.flow.typed_host, HOST, "the host is kept");
}

#[test]
fn the_same_text_and_options_change_nothing() {
    let mut session = scanned(SheetMode::Add, "-J x", &through(JUMP), new_key());
    assert!(
        !session
            .flow
            .sync_options("-J x", TypedOptions::Valid(through(JUMP)))
    );
    assert_eq!(session.flow.step, AddHostStep::Trust);
}

#[test]
fn a_scan_reply_is_bound_to_its_target_and_options() {
    let mut session = AddHostSession::new(SheetMode::Add, HOST);
    assert!(
        session
            .flow
            .sync_options("-J x", TypedOptions::Valid(through(JUMP)))
    );
    assert!(session.begin_scan().is_some());
    // Stale: other options (a direct scan), then another host.
    session.finish_bound_scan(HOST, &SshOptions::default(), new_key());
    assert!(
        session.flow.scanning,
        "a reply for other options is dropped"
    );
    session.finish_bound_scan("sh1@other.home.local", &through(JUMP), new_key());
    assert!(session.flow.scanning, "a reply for another host is dropped");
    session.finish_bound_scan(HOST, &through(JUMP), new_key());
    assert!(!session.flow.scanning);
    assert_eq!(session.flow.step, AddHostStep::Trust);
}

#[test]
fn options_are_not_edited_while_a_scan_runs_or_after_trust() {
    let mut session = AddHostSession::new(SheetMode::Add, HOST);
    assert!(session.begin_scan().is_some());
    assert!(
        !session
            .flow
            .sync_options("-J x", TypedOptions::Valid(through(JUMP))),
        "a running scan keeps its options"
    );
    session.finish_scan(
        HOST,
        ScanOutcome::Pinned {
            fingerprint: FINGERPRINT.into(),
        },
    );
    assert_eq!(session.flow.step, AddHostStep::SignIn);
    assert!(
        !session
            .flow
            .sync_options("-J x", TypedOptions::Valid(through(JUMP))),
        "a trusted host keeps the options it was checked with"
    );
    assert_eq!(session.flow.options_text, "");
}

#[test]
fn a_refused_field_cannot_scan() {
    let mut session = AddHostSession::new(SheetMode::Add, HOST);
    let refused = TypedOptions::Refused {
        code: "identity-file",
        text: "This iPad signs with its own device key; key files are not used.".into(),
    };
    assert!(session.flow.sync_options("-i x", refused));
    assert!(!session.flow.can_scan());
    assert_eq!(session.begin_scan(), None);
    assert_eq!(session.pending(), None, "nothing is sent for refused text");
    assert_eq!(session.flow.options.qa_code(), "error:identity-file");
    assert_eq!(TypedOptions::default().qa_code(), "ok");
}

#[test]
fn edit_with_a_trust_step_sends_the_scanned_options_at_trust() {
    let alias = aliased("work-pro.home.local");
    let mut session = AddHostSession::new(SheetMode::Edit, HOST);
    assert!(session.flow.sync_options(
        "-o HostKeyAlias=work-pro.home.local",
        TypedOptions::Valid(alias.clone())
    ));
    assert_eq!(
        session.pending(),
        Some(Pending::Typed(alias.clone())),
        "Scan"
    );
    assert!(session.begin_scan().is_some());
    session.finish_bound_scan(HOST, &alias, new_key());
    assert_eq!(session.flow.step, AddHostStep::Trust);
    // Trust saves the options (N11): the ones the key was scanned with.
    assert_eq!(session.pending(), Some(Pending::Typed(alias)));
}

#[test]
fn edit_without_a_trust_step_sends_them_at_sign_in() {
    let options = through(JUMP);
    let mut session = scanned(
        SheetMode::Edit,
        "-J x",
        &options,
        ScanOutcome::Pinned {
            fingerprint: FINGERPRINT.into(),
        },
    );
    assert_eq!(session.flow.step, AddHostStep::SignIn);
    // Authenticate saves them only after the sign-in (F-4 option B).
    assert_eq!(session.pending(), Some(Pending::Typed(options)));
    assert!(session.begin_sign_in().is_some());
    session.finish_sign_in(Err("refused".into()));
    assert!(matches!(session.notice, Some(Notice::SignInFailed(_))));
}

#[test]
fn open_uses_what_is_saved() {
    let session = AddHostSession::new(SheetMode::Open, HOST);
    assert_eq!(session.pending(), Some(Pending::Saved));
}

#[test]
fn a_direct_new_key_needs_no_comparison() {
    let mut session = scanned(SheetMode::Add, "", &SshOptions::default(), new_key());
    assert!(!session.flow.routed());
    assert!(
        session.flow.can_trust(),
        "a direct first contact keeps today's flow"
    );
    assert!(!session.flow.set_compared(true), "no confirmation is shown");
}

/// The rule the gate proves: a key seen through jumps cannot be trusted
/// before "I compared…" is on, and can be after.
fn compared_gate_row() -> Result<(), String> {
    let mut session = scanned(SheetMode::Add, "-J x", &through(JUMP), new_key());
    if !session.flow.routed() || session.flow.last_jump() != Some(JUMP) {
        return Err("the scan was not routed through the jump".into());
    }
    if session.flow.can_trust() {
        return Err("Trust was enabled before I compared was on".into());
    }
    if !session.flow.set_compared(true) || !session.flow.can_trust() {
        return Err("Trust stayed disabled after I compared was on".into());
    }
    if !session.flow.set_compared(false) || session.flow.can_trust() {
        return Err("Trust stayed enabled after I compared was off".into());
    }
    Ok(())
}

#[test]
fn a_routed_new_key_waits_for_i_compared() {
    assert_eq!(compared_gate_row(), Ok(()));
}

#[test]
fn nc_without_the_compared_gate_the_routed_row_fails() {
    // The mutant removes only the gate; the row must fail for that reason.
    let failed = gate_mutant::without_compared_gate(compared_gate_row);
    assert_eq!(
        failed,
        Err("Trust was enabled before I compared was on".into())
    );
    assert_eq!(
        compared_gate_row(),
        Ok(()),
        "the gate is back after the mutant"
    );
}

#[test]
fn trust_is_refused_while_the_gate_holds() {
    let mut session = scanned(SheetMode::Add, "-J x", &through(JUMP), new_key());
    assert!(
        !session.flow.begin_trust(),
        "Trust does not start uncompared"
    );
    assert!(session.flow.set_compared(true));
    assert!(session.flow.begin_trust());
    assert!(!session.flow.set_compared(false), "not while Trust runs");
}
