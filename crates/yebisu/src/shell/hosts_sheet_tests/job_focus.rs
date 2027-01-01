//! YT-13 (docs/ssh-options.md): a job started from the Add host sheet and
//! its reply make no text input come or go. A field that took text before a
//! job and again after its reply made herdr-uikit resign and then take back
//! its text view; on an iPad UIKit crashed while taking it back. Now the
//! field keeps the cursor, refuses text while the job runs and takes it
//! again after the reply, and UIKit's text view is wanted all along.
use super::*;
use crate::{
    hosts::SavedHosts,
    input_port::{
        tests::support::{insert, retype, tap},
        world::field,
    },
    setup::Reply,
    shell::hosts_sheet::jump_lines_view::LineError,
};
use gpui::{Context, EntityInputHandler, px, size};
use herdr_ssh::PermitSet;
use sheprd_client::ssh::{HostKeyFingerprint, NewHostKey};
use std::path::PathBuf;
use yebisu_input::FieldId;

/// The owner's host and jump when the iPad crashed.
const TARGET: &str = "sh1@claude.local:2222";
const JUMP: &str = "sh1@work-pro.home.local";

/// An iPad-sized window whose one saved host is `JUMP`, with the Add host
/// sheet open on `TARGET`.
fn add_host_window(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = window(cx);
    cx.simulate_resize(size(px(1376.), px(1032.)));
    let hosts = SavedHosts {
        targets: vec![JUMP.into()],
        selected: JUMP.into(),
        names: Default::default(),
        ssh_options: Default::default(),
    };
    view.update(cx, |this, cx| {
        this.apply_setup_result(Ok(Reply::Hosts(hosts, String::new())), cx);
        this.setup.loaded = true;
        this.shell.hosts_sheet.auto_opened = true;
        // Host tests have no device key: each line names its set.
        this.shell.hosts_sheet.lines.source = Some(fake_line);
        this.hosts_open_add(SheetMode::Add, TARGET, cx);
    });
    cx.run_until_parked();
    (view, cx)
}

fn fake_line(set: &PermitSet) -> Result<String, LineError> {
    let entries: Vec<&str> = set.iter().map(|entry| entry.as_str()).collect();
    Ok(format!("restrict,port-forwarding {}", entries.join(",")))
}

fn pending_key() -> NewHostKey {
    NewHostKey::fixture_for_tests(
        PathBuf::from("known_hosts"),
        vec![HostKeyFingerprint {
            kind: "ED25519".into(),
            bits: 256,
            fingerprint: FINGERPRINT.into(),
        }],
    )
}

/// What GPUI would tell herdr-uikit in this frame: whether a text input is
/// wanted, and the field that takes what is typed.
fn text_input(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> (bool, Option<FieldId>) {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.sync_input(Some(window), cx);
            let taking = [field::HOST, field::HOST_OPTIONS, field::HOST_NAME]
                .into_iter()
                .find(|id| this.field_takes_text(*id));
            (this.accepts_text_input(window, cx), taking)
        })
    })
}

/// The job ran and its reply arrived: host tests answer every job with
/// "native setup is unavailable" (`setup.rs` `execute`).
#[track_caller]
fn answered(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let (busy, status) = view.update(cx, |this, _| (this.setup.busy, this.setup.status.clone()));
    assert!(
        !busy && status.contains("native setup is unavailable"),
        "no reply: busy={busy}, status={status:?}"
    );
}

/// 13a, the owner's steps: the host and `-J` typed, then Scan tapped. What
/// is typed after the reply goes on in the same field.
#[gpui::test]
fn yt_13a_scan_from_the_ssh_options_field_keeps_the_cursor_there(cx: &mut TestAppContext) {
    let (view, cx) = add_host_window(cx);
    retype(&view, cx, "host-options-field", &format!("-J {JUMP}"));
    let ready = view.update(cx, |this, _| {
        let session = this.shell.hosts_sheet.add.as_ref();
        session.is_some_and(|session| session.flow.can_scan())
    });
    assert!(ready, "the typed host and options can be scanned");
    assert_eq!(text_input(&view, cx), (true, Some(field::HOST_OPTIONS)));
    // The tap runs the scan to its reply (host tests park after each event).
    tap(cx, "host-scan");
    answered(&view, cx);
    assert_eq!(text_input(&view, cx), (true, Some(field::HOST_OPTIONS)));
    insert(&view, cx, "2");
    view.read_with(cx, |this, _| {
        assert_eq!(
            this.field_text(field::HOST_OPTIONS),
            Some(format!("-J {JUMP}2").as_str())
        );
    });
}

/// 13b: Scan from the Host field, seen in the frame that shows the job too.
/// What is typed while it runs is refused aloud, for the job reads the host.
#[gpui::test]
fn yt_13b_a_field_refuses_text_while_a_job_reads_it(cx: &mut TestAppContext) {
    let (view, cx) = add_host_window(cx);
    tap(cx, "target-field");
    assert_eq!(text_input(&view, cx), (true, Some(field::HOST)));
    view.update(cx, |this, cx| this.hosts_scan(cx));
    assert_eq!(text_input(&view, cx), (true, None), "during the job");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            assert!(this.setup.busy, "fixture: the job runs");
            this.replace_text_in_range(None, "x", window, cx);
            assert_eq!(this.field_text(field::HOST), Some(TARGET));
            assert!(this.actions.key_status.is_some(), "refused in silence");
        })
    });
    cx.run_until_parked();
    answered(&view, cx);
    assert_eq!(text_input(&view, cx), (true, Some(field::HOST)));
}

/// 13c: a tap on another field while the job runs moves the cursor there.
/// It takes text when the reply is in, without another tap.
#[gpui::test]
fn yt_13c_a_field_tapped_while_the_job_runs_takes_text_after_it(cx: &mut TestAppContext) {
    let (view, cx) = add_host_window(cx);
    tap(cx, "target-field");
    view.update(cx, |this, cx| this.hosts_scan(cx));
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.focus_field(field::HOST_NAME, window, cx);
        })
    });
    assert_eq!(text_input(&view, cx), (true, None), "during the job");
    cx.run_until_parked();
    answered(&view, cx);
    assert_eq!(text_input(&view, cx), (true, Some(field::HOST_NAME)));
}

/// 13e: Trust and its reply leave the text input as Scan does. A host that
/// is being trusted keeps the cursor in its field.
#[gpui::test]
fn yt_13e_trust_leaves_the_text_input_alone(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    let compare = |this: &mut Smoke, cx: &mut Context<Smoke>| {
        this.shell.hosts_sheet.add = Some(comparing());
        this.set_host_text(HOST, cx);
        this.setup.pending = Some((HOST.into(), pending_key()));
    };
    view.update(cx, |this, cx| compare(this, cx));
    let (before, _) = text_input(&view, cx);
    let started = view.update(cx, |this, cx| {
        // The same session again: Trust starts from what the test set.
        compare(this, cx);
        this.hosts_trust(cx);
        this.setup.busy
    });
    assert!(started, "the Trust job started");
    assert_eq!(text_input(&view, cx), (before, None), "during the job");
    cx.run_until_parked();
    answered(&view, cx);
    assert_eq!(text_input(&view, cx).0, before, "after the reply");
}

/// Tab away from Host and back changes nothing, so the scanned key can still
/// be trusted. The button was there and did nothing.
#[gpui::test]
fn tab_through_the_fields_keeps_the_scanned_key(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    view.update(cx, |this, cx| {
        this.shell.hosts_sheet.add = Some(comparing());
        this.set_host_text(HOST, cx);
        this.setup.pending = Some((HOST.into(), pending_key()));
    });
    cx.run_until_parked();
    for keys in ["tab", "shift-tab"] {
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
    }
    view.update(cx, |this, cx| {
        assert!(this.field_has_cursor(field::HOST));
        this.hosts_trust(cx);
        assert!(this.setup.busy, "Trust did nothing");
    });
}

/// 13e: Sign in on a saved host (Open) has no field to type in: no text
/// input is wanted before, during or after the job.
#[gpui::test]
fn yt_13e_sign_in_wants_no_text_input(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    let started = view.update(cx, |this, cx| {
        this.hosts_open_add(SheetMode::Open, HOST, cx);
        this.setup.busy
    });
    assert!(started, "the sign-in job started");
    assert_eq!(text_input(&view, cx), (false, None), "during the job");
    cx.run_until_parked();
    answered(&view, cx);
    assert_eq!(text_input(&view, cx), (false, None));
}
