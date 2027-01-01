//! Issues 186 and 250: what New space shows while and after it asks a host
//! for its Herdr versions.
use super::{
    check::{checked, probe_reason},
    *,
};
use gpui::{Entity, Task, TestAppContext, VisualTestContext};
use sheprd_client::ssh::{HostProbe, SshFailure};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::mpsc::{Receiver, Sender, TryRecvError, channel},
    time::Duration,
};

const HOST: &str = "dev@mini.local";

fn chooser() -> Chooser {
    let mut chooser = Chooser::new(vec![make_host(HostName::new(HOST), Vec::new())]);
    chooser.select_host(0);
    chooser.checking = true;
    chooser
}

#[test]
fn issue_186_a_check_that_failed_says_so_and_can_be_repeated() {
    let not_asked = || -> Result<bool, String> { panic!("the host did not answer") };
    for (result, reason) in [
        (
            checked(HOST, Err("network is unreachable".into()), not_asked),
            "network is unreachable",
        ),
        (
            checked(
                HOST,
                Ok(HostProbe::SshFailed(SshFailure::Unreachable)),
                not_asked,
            ),
            "the host is unreachable",
        ),
        (
            checked(HOST, Ok(HostProbe::Missing), || {
                Err("timed out\r\n\x1b[31m".into())
            }),
            "timed out",
        ),
        (
            checked(HOST, Ok(HostProbe::SshFailed(SshFailure::Auth)), not_asked),
            "dev@mini.local refused this iPad's key",
        ),
    ] {
        let mut chooser = chooser();
        chooser.finish_check(0, result);
        assert!(!chooser.checking);
        let error = chooser.error.clone().unwrap_or_default();
        assert!(error.starts_with("Unable to check"), "{error}");
        assert!(error.contains(reason), "{error}");
        assert!(!error.contains(char::is_control), "{error:?}");
        assert!(!chooser.no_herdr(), "not a finished check");
        assert_eq!(chooser.selection(), None);
        chooser.select_host(0);
        assert_eq!(chooser.error, None, "a new try starts clean");
    }
    // A check that finished: the host has no Herdr, and that is no error.
    let mut chooser = chooser();
    chooser.finish_check(0, checked(HOST, Ok(HostProbe::Missing), || Ok(false)));
    assert!(chooser.no_herdr() && chooser.error.is_none());
    // Herdr 1 answered, so a failed look for Herdr 2 does not hide it.
    let mut found = self::chooser();
    found.finish_check(
        0,
        checked(HOST, Ok(HostProbe::Running), || Err("timed out".into())),
    );
    assert_eq!(found.selection(), Some((HOST, HerdrKind::Herdr1)));
}

#[test]
fn issue_1865_a_failed_check_is_told_and_is_no_missing_herdr2() {
    let refused = crate::core::host_check::refused(Some(255), b"Wsl/Service/E_INVALIDARG\r\n");
    let mut chooser = chooser();
    chooser.finish_check(
        0,
        checked(HOST, Ok(HostProbe::Missing), || Err(refused.to_string())),
    );
    let error = chooser.error.clone().unwrap_or_default();
    assert!(
        error.contains("exit 255: Wsl/Service/E_INVALIDARG"),
        "{error}"
    );
    assert!(!chooser.no_herdr(), "a check that failed found nothing out");
}

/// Checks the test answers itself: each one started gets a sender.
type Answers = Rc<RefCell<Vec<Sender<Checked>>>>;

fn answer_by_hand(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Answers {
    let answers = Answers::default();
    let started = answers.clone();
    let executor = cx.background_executor.clone();
    view.update(cx, |this, _| {
        this.shell.herdr2.test_check = Some(TestCheck(Box::new(move |host| {
            assert_eq!(host, HOST);
            let (send, receive): (_, Receiver<Checked>) = channel();
            started.borrow_mut().push(send);
            let executor = executor.clone();
            executor.clone().spawn(async move {
                loop {
                    match receive.try_recv() {
                        Ok(result) => return result,
                        Err(TryRecvError::Disconnected) => return Err("dropped".into()),
                        Err(TryRecvError::Empty) => {
                            executor.timer(Duration::from_millis(10)).await;
                        }
                    }
                }
            }) as Task<Checked>
        })));
    });
    answers
}

fn answer(cx: &mut VisualTestContext, answers: &Answers, kinds: Checked) {
    let sent = answers
        .borrow_mut()
        .pop()
        .is_some_and(|sender| sender.send(kinds).is_ok());
    assert!(sent, "a check waits for its answer");
    cx.background_executor
        .advance_clock(Duration::from_millis(20));
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    let center = cx
        .debug_bounds(name)
        .unwrap_or_else(|| panic!("missing {name}"))
        .center();
    cx.simulate_click(center, gpui::Modifiers::none());
}

fn open(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| this.open_new_space(cx));
    cx.run_until_parked();
    click(cx, "new-space-host-0");
}

fn selection(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<HerdrKind> {
    view.read_with(cx, |this, _| {
        this.shell
            .herdr2
            .new_space
            .as_ref()
            .and_then(Chooser::selection)
            .map(|(_, kind)| kind)
    })
}

#[gpui::test]
fn issue_250_the_known_versions_show_at_once_on_every_open(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let answers = answer_by_hand(&view, cx);
    view.update(cx, |this, _| {
        this.setup.hosts = vec![HOST.into()];
        this.terminal.reconnect.target = HOST.into();
        this.terminal.open = true;
        this.terminal.live.connected = true;
    });
    // Connected with Herdr 1: known before any answer, on both opens.
    for _ in 0..2 {
        open(&view, cx);
        assert_eq!(answers.borrow().len(), 1, "one check runs behind it");
        assert!(cx.debug_bounds("new-space-kind-0").is_some(), "Herdr 1");
        assert!(cx.debug_bounds("new-space-checking").is_some());
        assert_eq!(selection(&view, cx), Some(HerdrKind::Herdr1), "Create");
        click(cx, "new-space-cancel-0");
    }
    // The answer adds Herdr 2 and leaves the pick alone.
    open(&view, cx);
    let button = cx.debug_bounds("new-space-kind-0");
    answer(cx, &answers, Ok(vec![HerdrKind::Herdr1, HerdrKind::Herdr2]));
    assert!(cx.debug_bounds("new-space-kind-1").is_some(), "Herdr 2");
    assert_eq!(cx.debug_bounds("new-space-kind-0"), button, "nothing moved");
    assert!(cx.debug_bounds("new-space-checking").is_none());
    assert_eq!(selection(&view, cx), Some(HerdrKind::Herdr1));
    click(cx, "new-space-cancel-0");

    // Not connected any more: what the last check found still shows at once.
    view.update(cx, |this, _| this.terminal.live.connected = false);
    // That answer is too old now, so the host is asked again (issue 292).
    cx.background_executor.advance_clock(check::KEPT);
    open(&view, cx);
    assert!(cx.debug_bounds("new-space-kind-1").is_some());
    assert_eq!(selection(&view, cx), Some(HerdrKind::Herdr2));
    // A failed check keeps them, with the reason.
    answer(cx, &answers, Err("network is unreachable".into()));
    assert!(cx.debug_bounds("new-space-error").is_some());
    assert_eq!(selection(&view, cx), Some(HerdrKind::Herdr2));
    click(cx, "new-space-cancel-0");

    // A deleted host leaves nothing behind.
    view.update(cx, |this, _| this.shell.herdr2.forget_host(HOST));
    open(&view, cx);
    assert!(cx.debug_bounds("new-space-kind-1").is_none());
    assert_eq!(selection(&view, cx), None);
    assert!(
        cx.debug_bounds("new-space-no-herdr").is_none(),
        "not yet known"
    );
    answer(cx, &answers, Ok(Vec::new()));
    assert!(cx.debug_bounds("new-space-no-herdr").is_some());
}

#[test]
fn issue_440_a_check_the_host_cannot_run_says_so() {
    use std::os::unix::process::ExitStatusExt as _;
    // A Windows host answers `/bin/sh` with its own shell's exit.
    let exit = std::process::ExitStatus::from_raw(1 << 8);
    let reason = probe_reason(&sheprd_client::Error::RemoteCommand(exit));
    let answer = checked("qa@windows", Err(reason), || {
        panic!("nothing else runs there")
    });
    let text = answer.err().unwrap_or_default();
    assert!(text.contains("could not run the Herdr check"), "{text}");
    assert!(!text.contains("No Herdr"), "{text}");
}
