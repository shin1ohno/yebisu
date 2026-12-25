use super::*;
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, size};
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

const HOST: &str = "me@win-pc.invalid";

type Log = Arc<Mutex<Vec<(String, String)>>>;

fn answer() -> Vec<u8> {
    let machines = r#"{"machines":[
        {"name":"ubuntu","target":"wsl.exe -d Ubuntu -e sh -c","via":true,"state":"connected"},
        {"name":"box","target":"sam@box:2222","state":"connected"}]}"#;
    let tailnet = r#"{"BackendState":"Running","Peer":{"a":{"DNSName":"work-pro.t.ts.net.",
        "TailscaleIPs":["100.64.0.7"],"Online":true}}}"#;
    format!("\0yebisu-machines\0{machines}\0yebisu-tailscale\0{tailnet}\0yebisu-end\0").into_bytes()
}

fn pump(view: &Entity<Smoke>, cx: &mut VisualTestContext, done: impl Fn(&Smoke) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        let met = view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            cx.notify();
            done(this)
        });
        if met {
            cx.run_until_parked();
            return;
        }
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Add host over the connected Herdr 2 host [`HOST`], which answers
/// [`answer`].
fn sheet(
    cx: &mut TestAppContext,
) -> (
    Entity<Smoke>,
    crate::core_mock::Host,
    Log,
    &mut VisualTestContext,
) {
    sheet_on(cx, HOST)
}

fn sheet_on<'a>(
    cx: &'a mut TestAppContext,
    target: &str,
) -> (
    Entity<Smoke>,
    crate::core_mock::Host,
    Log,
    &'a mut VisualTestContext,
) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1600.)));
    let host = crate::core_mock::Host::default();
    let backend = host.recorded(false).unwrap_or_else(|e| panic!("{e}")).0;
    view.update(cx, |this, cx| {
        this.setup.hosts = vec![target.into()];
        this.terminal.core_test_backend = Some(backend);
        this.connect_named_core(target.into(), "default".into(), None, cx)
            .unwrap_or_else(|e| panic!("{e}"));
    });
    pump(&view, cx, |this| this.terminal.live.connected);
    let log = Log::default();
    let written = log.clone();
    view.update(cx, |this, cx| {
        this.shell.hosts_sheet.over_terminal = true;
        this.shell.hosts_sheet.suggestions.runner = Some(Arc::new(move |host, script, _| {
            let mut log = written.lock().unwrap_or_else(PoisonError::into_inner);
            log.push((host.into(), script.into()));
            Ok(answer())
        }));
        this.hosts_open_add(SheetMode::Add, "", cx);
    });
    cx.run_until_parked();
    (view, host, log, cx)
}

fn tap(cx: &mut VisualTestContext, id: &'static str) {
    let row = cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
    cx.simulate_click(row.center(), Modifiers::default());
    cx.run_until_parked();
}

fn asked(log: &Log) -> Vec<(String, String)> {
    log.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

#[gpui::test]
fn issue_1380_a_host_is_asked_only_by_its_button_and_a_row_only_types(cx: &mut TestAppContext) {
    let (view, _host, log, cx) = sheet(cx);
    assert!(asked(&log).is_empty(), "opening the sheet asks nothing");
    assert!(cx.debug_bounds("host-suggestion-0").is_none());
    tap(cx, "host-suggestions-ask");
    let script = suggestions::script(Some("default")).unwrap_or_default();
    assert_eq!(asked(&log), [(HOST.to_owned(), script)]);

    tap(cx, "host-suggestion-1");
    view.read_with(cx, |this, _| {
        assert_eq!(this.setup_input.text, "sam@box:2222");
        assert!(!this.nearby_needs_username());
    });
    tap(cx, "host-suggestion-2");
    view.update(cx, |this, cx| {
        // `sam` is the other row's account, and nobody typed it.
        assert_eq!(this.setup_input.text, "100.64.0.7");
        assert!(this.nearby_needs_username());
        this.setup_input.set_text("kim@".into());
        cx.notify();
    });
    cx.run_until_parked();
    tap(cx, "host-suggestion-2");
    view.read_with(cx, |this, _| {
        // The user typed so far stays, as with a Bonjour row.
        assert_eq!(this.setup_input.text, "kim@100.64.0.7");
        assert!(
            this.setup.started.is_empty(),
            "nothing is scanned or trusted"
        );
        assert_eq!(this.setup.hosts, [HOST]);
    });
}

#[gpui::test]
fn issue_1761_a_distro_opens_a_terminal_through_the_host_that_knows_it(cx: &mut TestAppContext) {
    let (view, host, _log, cx) = sheet(cx);
    tap(cx, "host-suggestions-ask");
    tap(cx, "host-suggestion-0");
    let on = |body: &String| {
        let request = serde_json::from_str::<serde_json::Value>(body).ok()?;
        (request["method"] == "terminal.run").then(|| request["params"]["on"].clone())
    };
    pump(&view, cx, |_| {
        host.doc()
            .requests()
            .iter()
            .filter_map(on)
            .any(|on| on == "ubuntu")
    });
    view.update(cx, |this, _| {
        assert!(this.shell.hosts_sheet.add.is_none(), "the sheet is gone");
        assert_eq!(this.setup.hosts, [HOST], "the distro is no SSH host");
        assert!(this.setup.started.is_empty());
        this.terminal.core.take();
    });
}

fn results(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<Vec<String>> {
    view.read_with(cx, |this, _| {
        let answer = this.shell.hosts_sheet.suggestions.answer.as_ref();
        answer.map(|(_, results)| results.clone())
    })
}

/// While hosts are asked the button is Cancel: it stops the command that runs
/// and drops what still arrives.
#[gpui::test]
fn issue_1761_cancel_stops_the_ask_and_drops_its_late_answer(cx: &mut TestAppContext) {
    let (view, _host, _log, cx) = sheet(cx);
    let stops = Arc::new(Mutex::new(Vec::new()));
    let kept = stops.clone();
    let late = Duration::from_secs(3);
    view.update(cx, |this, _| {
        let asked = &mut this.shell.hosts_sheet.suggestions;
        asked.delay = late;
        asked.runner = Some(Arc::new(move |_, _, stop| {
            let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
            kept.push(stop.clone());
            Ok(answer())
        }));
    });
    let stopped = || {
        let stops = stops.lock().unwrap_or_else(PoisonError::into_inner);
        let read = stops.iter().map(|stop| stop.load(Ordering::Relaxed));
        read.collect::<Vec<_>>()
    };
    tap(cx, "host-suggestions-ask");
    assert_eq!(stopped(), [false], "one host is asked");
    tap(cx, "host-suggestions-ask");
    assert_eq!(stopped(), [true], "the command is told to stop");
    cx.executor().advance_clock(late);
    cx.run_until_parked();
    assert_eq!(results(&view, cx), None, "a late answer is dropped");
    // The same button asks again, and closing the sheet stops that too.
    tap(cx, "host-suggestions-ask");
    view.update(cx, |this, cx| this.hosts_close(cx));
    assert_eq!(stopped(), [true, true]);
}

#[gpui::test]
fn issue_1761_each_asked_host_has_one_line_with_its_result(cx: &mut TestAppContext) {
    let (view, _host, _log, cx) = sheet(cx);
    tap(cx, "host-suggestions-ask");
    let line = |rest: &str| Some(vec![format!("win-pc: {rest}")]);
    assert_eq!(results(&view, cx), line("3 machines"));
    assert!(cx.debug_bounds("host-suggestions-result-0").is_some());
    view.update(cx, |this, _| {
        this.shell.hosts_sheet.suggestions.runner =
            Some(Arc::new(|_, _, _| Err(crate::Error::Ssh("away".into()))));
    });
    tap(cx, "host-suggestions-ask");
    assert_eq!(results(&view, cx), line("no answer"));
    let not_running = "box: Herdr 2 is not running";
    for (running, count, text) in [
        (true, Some(0), "box: no machines".to_owned()),
        (true, Some(1), "box: 1 machine".to_owned()),
        (false, Some(0), not_running.to_owned()),
        (false, Some(2), format!("{not_running}, 2 machines")),
        (false, None, "box: no answer".to_owned()),
    ] {
        assert_eq!(result_line("box", running, count), text);
    }
}

/// herdr-app#2076: `hc machine ls` could start a server, so a host that takes
/// only a running one is asked for Herdr's machines only while it runs.
#[gpui::test]
fn issue_2076_asking_for_machines_starts_no_server(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(format!("yebisu-only-ask-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    const ONLY: &str = "me@only-ask.invalid";
    running_only::set(&root, ONLY, true).unwrap_or_else(|e| panic!("{e}"));
    let (view, _host, log, cx) = sheet_on(cx, ONLY);
    for (spaces, session) in [(&[][..], None), (&["default"][..], Some("default"))] {
        let answer = move |_: &str| Ok(spaces.iter().map(|s| (*s).to_owned()).collect());
        running_only::fake::answer(ONLY, root.clone(), Arc::new(answer));
        tap(cx, "host-suggestions-ask");
        pump(&view, cx, |this| {
            this.shell.hosts_sheet.suggestions.running.is_none()
        });
        let script = suggestions::script(session).unwrap_or_default();
        assert_eq!(asked(&log).pop(), Some((ONLY.to_owned(), script)));
        let said = results(&view, cx).unwrap_or_default().join("\n");
        assert_eq!(said.contains("not running"), session.is_none(), "{said}");
    }
    let _ = std::fs::remove_dir_all(root);
}

#[gpui::test]
fn no_connected_host_no_button(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, cx| {
        this.setup.hosts = vec![HOST.into()];
        this.hosts_open_add(SheetMode::Add, "", cx);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("host-suggestions-ask").is_none());
}
