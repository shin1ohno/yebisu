#![cfg(any())] // PORTING: not adapted to the input port yet
//! YT-13 (docs/ssh-options.md): a job started from the Add host sheet leaves
//! no sheet field with the text focus, and its reply gives none back
//! (`shell/hosts_sheet/job_focus.rs`). A field that took text before a job
//! and again after its reply made herdr-uikit resign and then take back its
//! text view; on an iPad UIKit crashed while taking it back. NC:
//! `JobKeepsFocus` leaves the focus where it was, and the rows fail.
use super::*;
use crate::{
    hosts::{
        SavedHosts,
        mutants::{self, Mutant},
    },
    setup::Reply,
    shell::hosts_sheet::jump_lines_view::LineError,
};
use gpui::{EntityInputHandler, Modifiers, px, size};
use herdr_ssh::PermitSet;
use sheprd_client::ssh::{HostKeyFingerprint, NewHostKey};
use std::path::PathBuf;

/// The owner's host and jump when the iPad crashed.
const TARGET: &str = "sh1@claude.local:2222";
const JUMP: &str = "sh1@work-pro.home.local";

type Row = Result<(), String>;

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
        this.apply_setup_result(Ok(Reply::Hosts(hosts, String::new())));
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

/// Types `text` into the SSH options field and draws a frame.
fn type_options(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) -> Row {
    let field = view
        .update(cx, |this, _| this.shell.hosts_sheet.options.clone())
        .ok_or("the SSH options field is drawn")?;
    cx.update(|window, cx| {
        field.update(cx, |field, _| field.set_text(text.to_owned()));
        window.refresh();
    });
    cx.run_until_parked();
    Ok(())
}

/// Taps the element drawn with `selector`, as a finger does.
fn tap(cx: &mut VisualTestContext, selector: &'static str) -> Row {
    let bounds = cx
        .debug_bounds(selector)
        .ok_or_else(|| format!("{selector} is drawn"))?;
    cx.simulate_click(bounds.center(), Modifiers::none());
    Ok(())
}

/// The sheet field that holds the window focus and takes typed text: the
/// one GPUI reports to herdr-uikit as its text input.
fn text_owner(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<&'static str> {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            let options = this.shell.hosts_sheet.options.clone();
            let name = this.shell.hosts_sheet.name.clone();
            if this.focus.is_focused(window) && this.accepts_text_input(window, cx) {
                Some("host")
            } else if options.is_some_and(|field| field.read(cx).active(window)) {
                Some("options")
            } else if name.is_some_and(|field| field.read(cx).active(window)) {
                Some("name")
            } else {
                None
            }
        })
    })
}

/// The typed host and options can be scanned, so a Scan tap starts a job.
fn ready_to_scan(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Row {
    let flow = view.update(cx, |this, _| {
        let session = this.shell.hosts_sheet.add.as_ref()?;
        Some((session.flow.can_scan(), session.flow.options.qa_code()))
    });
    match flow {
        Some((true, _)) => Ok(()),
        Some((false, options)) => Err(format!("Scan is not ready: options {options}")),
        None => Err("the Add host sheet is open".into()),
    }
}

/// The job ran and its reply arrived: host tests answer every job with
/// "native setup is unavailable" (`setup.rs` `execute`).
fn answered(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Row {
    let (busy, status) = view.update(cx, |this, _| (this.setup.busy, this.setup.status.clone()));
    if busy || !status.contains("native setup is unavailable") {
        return Err(format!("no reply: busy={busy}, status={status:?}"));
    }
    Ok(())
}

/// The text owners seen frame by frame are `expected`.
fn frames(seen: Vec<Option<&'static str>>, expected: &[Option<&'static str>]) -> Row {
    if seen.as_slice() == expected {
        Ok(())
    } else {
        Err(format!("text owner per frame: {seen:?}"))
    }
}

/// 13a, the owner's steps: the host and `-J` typed, then Scan tapped.
fn row_13a(cx: &mut TestAppContext) -> Row {
    let (view, cx) = add_host_window(cx);
    type_options(&view, cx, &format!("-J {JUMP}"))?;
    ready_to_scan(&view, cx)?;
    tap(cx, "host-options-field")?;
    let before = text_owner(&view, cx);
    // The tap runs the scan to its reply (host tests park after each event).
    tap(cx, "host-scan")?;
    answered(&view, cx)?;
    frames(
        vec![before, text_owner(&view, cx)],
        &[Some("options"), None],
    )
}

/// 13b: Scan from the Host field, seen in the frame that shows the job too.
fn row_13b(cx: &mut TestAppContext) -> Row {
    let (view, cx) = add_host_window(cx);
    tap(cx, "target-field")?;
    let before = text_owner(&view, cx);
    view.update(cx, |this, cx| this.hosts_scan(cx));
    let during = text_owner(&view, cx);
    cx.run_until_parked();
    answered(&view, cx)?;
    let after = text_owner(&view, cx);
    frames(vec![before, during, after], &[Some("host"), None, None])
}

#[gpui::test]
fn yt_13a_scan_from_the_ssh_options_field_gives_no_text_focus_back(cx: &mut TestAppContext) {
    assert_eq!(row_13a(cx), Ok(()));
}

#[gpui::test]
fn yt_13a_nc_a_field_that_keeps_the_focus_takes_text_again_at_the_reply(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::JobKeepsFocus, || row_13a(cx)),
        Err(r#"text owner per frame: [Some("options"), Some("options")]"#.into())
    );
}

#[gpui::test]
fn yt_13b_scan_from_the_host_field_takes_the_focus_while_it_runs(cx: &mut TestAppContext) {
    assert_eq!(row_13b(cx), Ok(()));
}

#[gpui::test]
fn yt_13b_nc_the_host_field_stops_and_starts_taking_text(cx: &mut TestAppContext) {
    // FocusLost when the job starts, FocusGained at its reply: the round trip
    // that crashed on the iPad.
    assert_eq!(
        mutants::with(Mutant::JobKeepsFocus, || row_13b(cx)),
        Err(r#"text owner per frame: [Some("host"), None, Some("host")]"#.into())
    );
}

/// 13c: a field focused while the job runs (a tap, or Hosts handing the keys
/// to the sheet) does not hold the focus at the reply either.
#[gpui::test]
fn yt_13c_a_field_focused_while_the_job_runs_does_not_keep_the_focus(cx: &mut TestAppContext) {
    let (view, cx) = add_host_window(cx);
    view.update(cx, |this, cx| this.hosts_scan(cx));
    cx.update(|window, cx| view.update(cx, |this, cx| this.focus.focus(window, cx)));
    let during = text_owner(&view, cx);
    cx.run_until_parked();
    assert_eq!(answered(&view, cx), Ok(()));
    assert_eq!(
        frames(vec![during, text_owner(&view, cx)], &[None, None]),
        Ok(())
    );
}

/// 13d: after the reply a tap gives a field the focus and the text again.
#[gpui::test]
fn yt_13d_after_the_reply_a_tap_takes_a_field_again(cx: &mut TestAppContext) {
    let (view, cx) = add_host_window(cx);
    assert_eq!(tap(cx, "target-field"), Ok(()));
    view.update(cx, |this, cx| this.hosts_scan(cx));
    cx.run_until_parked();
    assert_eq!(answered(&view, cx), Ok(()));
    assert_eq!(text_owner(&view, cx), None);
    assert_eq!(tap(cx, "target-field"), Ok(()));
    assert_eq!(text_owner(&view, cx), Some("host"));
    assert_eq!(tap(cx, "host-options-field"), Ok(()));
    assert_eq!(text_owner(&view, cx), Some("options"));
}

/// 13e: Trust releases the focus as Scan does.
#[gpui::test]
fn yt_13e_trust_releases_the_focus_too(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    let compare = |this: &mut Smoke| {
        this.shell.hosts_sheet.add = Some(comparing());
        this.set_host_text(HOST);
        this.setup.pending = Some((HOST.into(), pending_key()));
    };
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            compare(this);
            this.focus.focus(window, cx);
        })
    });
    let before = text_owner(&view, cx);
    let started = view.update(cx, |this, cx| {
        // The same session again: Trust starts from what the test set.
        compare(this);
        this.hosts_trust(cx);
        this.setup.busy
    });
    assert!(started, "the Trust job started");
    let during = text_owner(&view, cx);
    cx.run_until_parked();
    assert_eq!(answered(&view, cx), Ok(()));
    let seen = vec![before, during, text_owner(&view, cx)];
    assert_eq!(frames(seen, &[Some("host"), None, None]), Ok(()));
}

/// 13e: Sign in on a saved host (Open) releases the focus as Scan does.
#[gpui::test]
fn yt_13e_sign_in_releases_the_focus_too(cx: &mut TestAppContext) {
    let (view, cx) = window(cx);
    cx.update(|window, cx| view.update(cx, |this, cx| this.focus.focus(window, cx)));
    let started = view.update(cx, |this, cx| {
        this.hosts_open_add(SheetMode::Open, HOST, cx);
        this.setup.busy
    });
    assert!(started, "the sign-in job started");
    let during = text_owner(&view, cx);
    cx.run_until_parked();
    assert_eq!(answered(&view, cx), Ok(()));
    let seen = vec![during, text_owner(&view, cx)];
    assert_eq!(frames(seen, &[None, None]), Ok(()));
}
