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
    let host = crate::core_mock::Host::own();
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
    let host = crate::core_mock::Host::own();
    let (view, mut cx) = connected(cx, &host);
    let cx = &mut cx;
    host.doc().conflict_next(5);
    choose(&view, cx, HerdrKind::Herdr2);
    click(cx, "new-space-create-0");
    let error = shown_error(&view, cx);
    assert!(error.contains("Changed elsewhere"), "{error}");
}

fn spaces(host: &crate::core_mock::Host) -> usize {
    let (value, _) = host.doc().doc();
    value["spaces"].as_array().map_or(0, Vec::len)
}

/// Draws for `time`; the sheet must not come.
fn no_sheet(view: &gpui::Entity<Smoke>, cx: &mut gpui::VisualTestContext, time: u64) {
    let until = std::time::Instant::now() + std::time::Duration::from_millis(time);
    while std::time::Instant::now() < until {
        view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(!view.read_with(cx, |this, _| this.new_space_open()));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Another change, or a space asked for before, was not saved while the
/// last space was: its sheet does not come back.
#[gpui::test]
fn issue_981_only_the_space_asked_for_last_brings_its_sheet_back(cx: &mut gpui::TestAppContext) {
    for rename in [true, false] {
        let host = crate::core_mock::Host::own();
        let (view, mut cx) = connected(cx, &host);
        let cx = &mut cx;
        host.doc().hold_sets();
        if rename {
            let tab = view.read_with(cx, |this, _| this.core_tabs()[0].id.clone());
            view.update(cx, |this, _| {
                let name = "lost".to_owned();
                this.try_core_command(crate::core::Command::RenameTab { id: tab, name })
                    .unwrap_or_else(|e| panic!("rename: {e}"));
            });
        } else {
            choose(&view, cx, HerdrKind::Herdr2);
            click(cx, "new-space-create-0");
        }
        wait(&view, cx, |_| host.doc().waiting_sets() == 1);
        choose(&view, cx, HerdrKind::Herdr2);
        click(cx, "new-space-create-0");
        // The mock answers in order: the space's terminal starts after the
        // first of these sends, before the others.
        // The first change loses all its sends; the space does not.
        host.doc()
            .conflict_next(crate::core::herdr_doc_sync::MAX_SENDS);
        host.doc().release_sets();
        wait(&view, cx, |_| spaces(&host) == 3);
        no_sheet(&view, cx, 600);
        view.update(cx, |this, _| drop(this.terminal.core.take()));
    }
}

/// The user went on typing: the sheet waits until they stop, then comes.
#[gpui::test]
fn issue_981_the_sheet_does_not_come_over_typing(cx: &mut gpui::TestAppContext) {
    let host = crate::core_mock::Host::own();
    let (view, mut cx) = connected(cx, &host);
    let cx = &mut cx;
    host.doc().refuse_runs(Some("cannot start \"/bin/fish\""));
    choose(&view, cx, HerdrKind::Herdr2);
    // One update: the refusal cannot be seen before the typing.
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.create_space(window, cx);
            this.terminal.input.fresh_gesture();
            // While the core's thread writes the inbox this keeps what it saw
            // last: the sheet, and no terminal to type into.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while this.terminal.input.destination.is_none() {
                assert!(std::time::Instant::now() < deadline, "no destination");
                this.refresh_terminal_input();
            }
            this.terminal.input.mark("かな", None);
        });
    });
    no_sheet(&view, cx, 500);
    // The composition ends; three seconds later nobody types.
    view.update(cx, |this, _| {
        let typed = this.terminal.input.commit("仮名");
        let typed = typed.unwrap_or_else(|| panic!("no destination"));
        this.send_terminal(typed);
    });
    no_sheet(&view, cx, 500);
    std::thread::sleep(std::time::Duration::from_secs(3));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(3));
    cx.run_until_parked();
    let shown = view.read_with(cx, |this, _| error(this));
    assert!(shown.is_some_and(|text| text.contains("/bin/fish")));
}
