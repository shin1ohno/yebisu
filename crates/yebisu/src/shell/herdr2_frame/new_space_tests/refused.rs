//! A host that cannot start the new space's terminal.
use super::*;
use crate::core::herdr_doc_sync::{DocPlan, DocSource};

fn document() -> serde_json::Value {
    serde_json::from_str(include_str!(
        "../../../../fixtures/herdr-app/two-spaces.json"
    ))
    .unwrap_or_else(|error| panic!("fixture: {error}"))
}

fn connected(
    cx: &mut gpui::TestAppContext,
    host: &crate::core_mock::Host,
) -> (gpui::Entity<Smoke>, gpui::VisualTestContext) {
    host.set_live(&["t1", "t2", "t30"]);
    host.doc().set_silent(document());
    let (backend, _) = host
        .recorded(false)
        .unwrap_or_else(|error| panic!("Herdr 2 peer: {error}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, _| {
        this.select_host(HOST);
        this.terminal.reconnect.begin(HOST.into());
        this.terminal.open = true;
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        this.terminal.core = Some(
            crate::core::Session::start_doc(
                HOST.into(),
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(backend),
                None,
                crate::shell::single_pane::Mailbox::detached(),
                DocPlan {
                    source: DocSource::Core,
                    period: std::time::Duration::from_millis(200),
                },
            )
            .unwrap_or_else(|error| panic!("start: {error}")),
        );
    });
    wait(&view, cx, |this| !this.core_tabs().is_empty());
    (view, cx.clone())
}

fn error(this: &Smoke) -> Option<String> {
    this.shell.herdr2.new_space.as_ref()?.error.clone()
}

/// Draws the view until the sheet shows an error.
fn shown_error(view: &gpui::Entity<Smoke>, cx: &mut gpui::VisualTestContext) -> String {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        view.update(cx, |this, cx| {
            this.poll_terminal(cx);
        });
        cx.run_until_parked();
        if let Some(error) = view.read_with(cx, |this, _| error(this)) {
            return error;
        }
        assert!(std::time::Instant::now() < until, "the sheet says nothing");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// The login shell is missing: the sheet comes back, says which program
/// could not start and where to set another, and stays while the terminal
/// behind it goes on.
#[gpui::test]
fn issue_981_a_missing_login_shell_is_named_in_the_sheet(cx: &mut gpui::TestAppContext) {
    let host = crate::core_mock::Host::default();
    let (view, mut cx) = connected(cx, &host);
    let cx = &mut cx;
    host.doc().refuse_runs(Some(
        "cannot start \"/usr/local/bin/fish\": No such file or directory (os error 2)",
    ));
    choose(&view, cx, HerdrKind::Herdr2);
    click(cx, "new-space-create-0");
    let error = shown_error(&view, cx);
    assert!(error.contains("/usr/local/bin/fish"), "{error}");
    assert!(error.contains("config.toml"), "{error}");
    // The terminal prints on: what replaces the status leaves the sheet.
    view.update(cx, |this, _| {
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("core"));
        let size = sheprd_backend::Size::new(90, 30).unwrap_or_else(|e| panic!("{e}"));
        core.send(crate::core::Command::Resize(size))
            .unwrap_or_else(|e| panic!("resize: {e}"));
    });
    wait(&view, cx, |this| {
        !this.terminal.live.status.contains("fish")
    });
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |this, _| self::error(this)), Some(error));
    assert!(cx.debug_bounds("new-space-create-0").is_some(), "drawn");
    assert!(host.doc().sets().is_empty());
    // The same host is still chosen: once the shell is there, it works.
    view.read_with(cx, |this, _| {
        let chooser = this.shell.herdr2.new_space.as_ref();
        let selection = chooser.and_then(Chooser::selection);
        assert_eq!(selection, Some((HOST, HerdrKind::Herdr2)));
    });
}

/// The terminal started but the space was not saved: the sheet says so too.
#[gpui::test]
fn issue_1960_a_space_that_was_not_saved_brings_the_sheet_back(cx: &mut gpui::TestAppContext) {
    let host = crate::core_mock::Host::default();
    let (view, mut cx) = connected(cx, &host);
    let cx = &mut cx;
    host.doc().conflict_next(5);
    choose(&view, cx, HerdrKind::Herdr2);
    click(cx, "new-space-create-0");
    let error = shown_error(&view, cx);
    assert!(error.contains("Changed elsewhere"), "{error}");
}
