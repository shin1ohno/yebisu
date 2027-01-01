//! U1 YT-9 flow rows in a window: the SSH options field of the Add host and
//! Edit host sheets, its jump lines with Copy, "I compared…" before Trust,
//! a failed sign-in, and Delete of a jump.
use super::*;
use crate::shell::hosts_sheet::jump_lines_view::LineError;
use crate::{
    Error,
    hosts::{SavedHosts, ssh_options::SshOptions},
    setup::Reply,
    shell::add_host::{AddHostStep, Notice},
};
use gpui::{Modifiers, px, size};
use herdr_ssh::PermitSet;

const J: &str = "sh1@pro-dev.home.local";
const T: &str = "alex@box.home.local";

fn through(jump: &str) -> SshOptions {
    SshOptions {
        jumps: vec![jump.to_owned()],
        host_key_alias: None,
    }
}

/// A window whose saved hosts are J and T; T goes through J when `routed`.
fn saved_window(cx: &mut TestAppContext, routed: bool) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = window(cx);
    cx.simulate_resize(size(px(1376.), px(1032.)));
    let mut hosts = SavedHosts {
        targets: vec![J.into(), T.into()],
        selected: T.into(),
        names: [(J.to_owned(), "pro-dev".to_owned())].into(),
        ssh_options: Default::default(),
    };
    if routed {
        hosts.ssh_options.insert(T.into(), through(J));
    }
    view.update(cx, |this, _| {
        this.apply_setup_result(Ok(Reply::Hosts(hosts, String::new())));
        this.setup.loaded = true;
        this.shell.hosts_sheet.auto_opened = true;
        // Host tests have no device key: each line names its set.
        this.shell.hosts_sheet.lines.source = Some(fake_line);
    });
    (view, cx)
}

fn fake_line(set: &PermitSet) -> Result<String, LineError> {
    let entries: Vec<&str> = set.iter().map(|entry| entry.as_str()).collect();
    Ok(format!("restrict,port-forwarding {}", entries.join(",")))
}

fn field_text(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<String> {
    view.update(cx, |this, cx| {
        this.shell
            .hosts_sheet
            .options
            .as_ref()
            .map(|field| field.read(cx).text().to_owned())
    })
}

/// Types `text` into the SSH options field and draws a frame.
fn type_options(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    let field = view.update(cx, |this, _| this.shell.hosts_sheet.options.clone());
    let Some(field) = field else {
        panic!("the SSH options field is drawn");
    };
    cx.update(|window, cx| {
        field.update(cx, |field, _| field.set_text(text.to_owned()));
        window.refresh();
    });
    cx.run_until_parked();
}

fn flow(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> crate::shell::add_host::AddHostFlow {
    view.update(cx, |this, _| {
        this.shell
            .hosts_sheet
            .add
            .as_ref()
            .map(|session| session.flow.clone())
            .unwrap_or_else(|| panic!("the sheet is open"))
    })
}

#[gpui::test]
fn edit_shows_the_saved_options_and_an_edit_clears_them(cx: &mut TestAppContext) {
    let (view, cx) = saved_window(cx, true);
    view.update(cx, |this, cx| this.hosts_open_add(SheetMode::Edit, T, cx));
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("options-summary").is_some(),
        "the summary is drawn"
    );
    assert_eq!(
        field_text(&view, cx).as_deref(),
        Some("-J sh1@pro-dev.home.local")
    );
    assert_eq!(flow(&view, cx).options.valid(), Some(&through(J)));
    type_options(&view, cx, "");
    let edited = flow(&view, cx);
    assert_eq!(edited.options_text, "");
    assert_eq!(edited.options.valid(), Some(&SshOptions::default()));
    type_options(&view, cx, "-i x");
    assert_eq!(flow(&view, cx).options.qa_code(), "error:identity-file");
    assert!(
        !flow(&view, cx).can_scan(),
        "a refused text cannot be scanned"
    );
}

#[gpui::test]
fn add_starts_empty_and_shows_the_line_the_jump_needs(cx: &mut TestAppContext) {
    let (view, cx) = saved_window(cx, false);
    view.update(cx, |this, cx| {
        this.hosts_open_add(SheetMode::Add, "user@new.home.local", cx)
    });
    cx.run_until_parked();
    assert_eq!(field_text(&view, cx).as_deref(), Some(""));
    assert!(
        cx.debug_bounds("jump-copy-0").is_none(),
        "a direct host needs no line"
    );
    type_options(&view, cx, "-J sh1@pro-dev.home.local");
    // The worker answers; the next frame shows the line.
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let copy = cx
        .debug_bounds("jump-copy-0")
        .unwrap_or_else(|| panic!("the jump's Copy"));
    cx.simulate_click(copy.center(), Modifiers::default());
    assert_eq!(
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some("restrict,port-forwarding new.home.local:22")
    );
    let forward = cx
        .debug_bounds("jump-copy-forward-0")
        .unwrap_or_else(|| panic!("the jump's Copy with Forward port"));
    cx.simulate_click(forward.center(), Modifiers::default());
    assert_eq!(
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some("restrict,port-forwarding localhost:*,new.home.local:22")
    );
    // A new route drops the line made for the old one.
    type_options(&view, cx, "");
    assert!(cx.debug_bounds("jump-copy-0").is_none());
    // Closing forgets the lines: a replaced device key never shows an old one.
    view.update(cx, |this, cx| {
        let saved = options_summary::saved_hosts(&this.setup);
        let rows = jump_rows::jump_lines(&saved, "user@new.home.local", &through(J)).rows;
        assert_eq!(rows.len(), 1);
        assert!(
            this.shell.hosts_sheet.lines.lines(&rows[0]).is_some(),
            "still kept"
        );
        this.hosts_close(cx);
        assert!(this.shell.hosts_sheet.lines.lines(&rows[0]).is_none());
    });
}

#[gpui::test]
fn an_options_edit_is_refused_while_a_scan_runs(cx: &mut TestAppContext) {
    let (view, cx) = saved_window(cx, false);
    view.update(cx, |this, cx| {
        this.hosts_open_add(SheetMode::Add, "user@new.home.local", cx)
    });
    cx.run_until_parked();
    view.update(cx, |this, _| {
        let started = this
            .shell
            .hosts_sheet
            .add
            .as_mut()
            .and_then(|session| session.begin_scan());
        assert!(started.is_some());
    });
    type_options(&view, cx, "-J sh1@pro-dev.home.local");
    assert_eq!(
        field_text(&view, cx).as_deref(),
        Some(""),
        "the field is put back"
    );
    assert_eq!(flow(&view, cx).options_text, "");
    assert!(flow(&view, cx).scanning);
}

#[gpui::test]
fn a_routed_key_shows_i_compared_and_trust_waits_for_it(cx: &mut TestAppContext) {
    let (view, cx) = saved_window(cx, false);
    view.update(cx, |this, cx| {
        this.hosts_open_add(SheetMode::Add, "user@new.home.local", cx)
    });
    cx.run_until_parked();
    type_options(&view, cx, "-J sh1@pro-dev.home.local");
    view.update(cx, |this, cx| {
        let Some(session) = this.shell.hosts_sheet.add.as_mut() else {
            panic!("the sheet is open");
        };
        assert!(session.begin_scan().is_some());
        session.finish_bound_scan(
            "user@new.home.local",
            &through(J),
            ScanOutcome::New {
                fingerprint: FINGERPRINT.into(),
            },
        );
        cx.notify();
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("host-compared").is_some(),
        "I compared… is drawn"
    );
    assert!(!flow(&view, cx).can_trust());
    let toggled = view.update(cx, |this, _| {
        this.shell
            .hosts_sheet
            .add
            .as_mut()
            .is_some_and(|session| session.flow.set_compared(true))
    });
    assert!(toggled);
    assert!(flow(&view, cx).can_trust());
}

#[gpui::test]
fn a_direct_key_has_no_comparison_to_confirm(cx: &mut TestAppContext) {
    let (view, cx) = saved_window(cx, false);
    view.update(cx, |this, cx| {
        this.hosts_open_add(SheetMode::Add, "user@new.home.local", cx);
        let Some(session) = this.shell.hosts_sheet.add.as_mut() else {
            panic!("the sheet is open");
        };
        assert!(session.begin_scan().is_some());
        session.finish_bound_scan(
            "user@new.home.local",
            &SshOptions::default(),
            ScanOutcome::New {
                fingerprint: FINGERPRINT.into(),
            },
        );
    });
    cx.run_until_parked();
    assert_eq!(flow(&view, cx).step, AddHostStep::Trust);
    assert!(cx.debug_bounds("host-compared").is_none());
    assert!(flow(&view, cx).can_trust());
}

/// Edit with no Trust step saves the options after the sign-in: a failed
/// sign-in leaves the saved ones as they were.
#[gpui::test]
fn a_failed_sign_in_keeps_the_saved_options(cx: &mut TestAppContext) {
    let (view, cx) = saved_window(cx, true);
    view.update(cx, |this, cx| this.hosts_open_add(SheetMode::Edit, T, cx));
    cx.run_until_parked();
    type_options(&view, cx, "");
    view.update(cx, |this, _| {
        let Some(session) = this.shell.hosts_sheet.add.as_mut() else {
            panic!("the sheet is open");
        };
        assert!(session.begin_scan().is_some());
        session.finish_bound_scan(
            T,
            &SshOptions::default(),
            ScanOutcome::Pinned {
                fingerprint: FINGERPRINT.into(),
            },
        );
        assert_eq!(
            session.pending(),
            Some(crate::setup::Pending::Typed(SshOptions::default()))
        );
        assert!(session.begin_sign_in().is_some());
        this.setup.busy = true;
        this.apply_setup_result(Err(Error::Ssh("refused".into())));
    });
    cx.run_until_parked();
    view.update(cx, |this, _| {
        assert_eq!(this.setup.saved_options(T), Some(&through(J)));
        let notice = this
            .shell
            .hosts_sheet
            .add
            .as_ref()
            .and_then(|session| session.notice.clone());
        assert!(
            matches!(notice, Some(Notice::SignInFailed(_))),
            "{notice:?}"
        );
    });
}

#[gpui::test]
fn a_jump_in_use_cannot_be_deleted(cx: &mut TestAppContext) {
    let (view, cx) = saved_window(cx, true);
    view.update(cx, |this, cx| {
        this.open_hosts(cx);
        this.hosts_ask_delete(J, cx);
        let refused = this
            .shell
            .hosts_sheet
            .delete
            .as_ref()
            .is_some_and(|confirm| confirm.refused());
        assert!(refused, "J is T's jump");
        this.hosts_confirm_delete(cx);
        assert!(!this.setup.busy, "no delete starts");
        assert!(
            this.shell.hosts_sheet.delete.is_some(),
            "the refusal stays shown"
        );
        assert!(this.setup.hosts.iter().any(|host| host == J));
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("host-delete-confirm").is_some());
}

/// The taps of a device session at the two buttons of a jump's line: a copy that
/// is not told would read as another app's.
#[gpui::test]
fn a_session_misses_a_silent_copy_of_a_jumps_line(cx: &mut TestAppContext) {
    use crate::device_check::{
        recorder::tours::{leave, prove, turn},
        tap::Tape,
    };
    let _turn = turn();
    prove(&["shell/hosts_sheet/jump_lines_view.rs"], &[], || {
        let (view, cx) = saved_window(cx, false);
        view.update(cx, |this, cx| {
            this.hosts_open_add(SheetMode::Add, "user@new.home.local", cx)
        });
        cx.run_until_parked();
        type_options(&view, cx, "-J sh1@pro-dev.home.local");
        let tape = Tape::start();
        for button in ["jump-copy-0", "jump-copy-forward-0"] {
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
            let copy = cx.debug_bounds(button);
            let copy = copy.unwrap_or_else(|| panic!("no {button}"));
            cx.simulate_click(copy.center(), Modifiers::default());
        }
        let mut events = leave(cx, &tape);
        events.retain(|event| {
            use yebisu_check::event::Event;
            let Event::Clipboard { text, own, .. } = event else {
                return false;
            };
            assert_eq!((text, *own), (&None, Some(true)), "the host is the owner's");
            true
        });
        assert!(!events.is_empty(), "no copy");
        events
    });
}
