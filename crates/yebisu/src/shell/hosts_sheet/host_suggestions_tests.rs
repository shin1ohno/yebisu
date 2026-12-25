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

/// What the sheet shows of `answer`, without a trust, a pin or a scan.
fn asked_sheet<'a>(
    cx: &'a mut TestAppContext,
    saved: &[&str],
    answer: String,
) -> (
    Entity<Smoke>,
    crate::core_mock::Host,
    &'a mut VisualTestContext,
) {
    let (view, host, _log, cx) = sheet(cx);
    view.update(cx, |this, _| {
        let saved = saved.iter().map(|host| (*host).to_owned());
        this.setup.hosts.extend(saved);
        let answer = answer.into_bytes();
        this.shell.hosts_sheet.suggestions.runner =
            Some(Arc::new(move |_, _, _| Ok(answer.clone())));
    });
    tap(cx, "host-suggestions-ask");
    (view, host, cx)
}

fn shown(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<(String, Option<bool>)> {
    view.read_with(cx, |this, _| {
        let answer = this.shell.hosts_sheet.suggestions.answer.as_ref();
        let rows = answer.map_or(&[][..], |(rows, _)| rows);
        rows.iter()
            .map(|row| (row.found.name.clone(), row.found.online))
            .collect()
    })
}

#[gpui::test]
fn review_12696203021_a_machine_herdr_knows_needs_no_typing_and_still_a_scan(
    cx: &mut TestAppContext,
) {
    let machines = r#"{"machines":[{"name":"a","target":"me@a.invalid"},
        {"name":"b","target":"me@b.invalid"},{"name":"build","target":"me@c.invalid:2222"}]}"#;
    let answer = format!("\0yebisu-machines\0{machines}\0yebisu-end\0");
    let (view, _host, cx) = asked_sheet(cx, &["me@a.invalid"], answer);
    let rows = shown(&view, cx);
    assert_eq!(rows, [("b".to_owned(), None), ("build".to_owned(), None)]);
    tap(cx, "host-suggestion-1");
    view.read_with(cx, |this, cx| {
        assert_eq!(this.setup_input.text, "me@c.invalid:2222");
        let sheet = &this.shell.hosts_sheet;
        let name = sheet.name.as_ref().map(|name| name.read(cx));
        let name = name.and_then(|name| name.name_to_save("me@c.invalid:2222"));
        assert_eq!(name.as_deref(), Some("build"));
        let flow = sheet.add.as_ref().map(|session| &session.flow);
        let flow = flow.unwrap_or_else(|| panic!("no sheet"));
        assert_eq!(flow.step, crate::shell::add_host::AddHostStep::Address);
        assert!(!flow.can_trust() && flow.scanned_fingerprint.is_none());
        assert!(this.setup.started.is_empty() && this.setup.pending.is_none());
        assert_eq!(this.setup.hosts, [HOST, "me@a.invalid"], "nothing is saved");
    });
}

#[gpui::test]
fn review_14697612924_the_tailnets_machines_are_suggested(cx: &mut TestAppContext) {
    let peer = |name: &str, ip: &str, online: bool| {
        format!(
            r#"{{"DNSName":"{name}.tail1234.ts.net.","TailscaleIPs":["{ip}"],"Online":{online},"OS":"macOS"}}"#
        )
    };
    let tailnet = format!(
        r#"{{"BackendState":"Running","Self":{},"Peer":{{"x":{},"y":{},"z":{}}}}}"#,
        peer("win-pc", "100.64.0.1", true),
        peer("old", "100.64.0.4", false),
        peer("mini", "100.64.0.3", true),
        peer("studio", "100.64.0.2", true),
    );
    let answer = |text: &str| format!("\0yebisu-tailscale\0{text}\0yebisu-end\0");
    let saved = ["me@mini.tail1234.ts.net"];
    let (view, _host, cx) = asked_sheet(cx, &saved, answer(&tailnet));
    let rows = shown(&view, cx);
    assert_eq!(
        rows,
        [
            ("studio".to_owned(), Some(true)),
            ("old".to_owned(), Some(false))
        ]
    );
    tap(cx, "host-suggestion-0");
    view.read_with(cx, |this, _| {
        assert_eq!(this.setup_input.text, "100.64.0.2");
        assert!(this.nearby_needs_username() && this.setup.started.is_empty());
    });
    // Anything else than the status suggests nothing, and is no error.
    let cut = answer(&tailnet[..tailnet.len() / 2]).into_bytes();
    view.update(cx, |this, _| {
        this.shell.hosts_sheet.suggestions.runner = Some(Arc::new(move |_, _, _| Ok(cut.clone())));
    });
    tap(cx, "host-suggestions-ask");
    assert!(shown(&view, cx).is_empty());
    view.read_with(cx, |this, _| {
        let answer = this.shell.hosts_sheet.suggestions.answer.as_ref();
        let results = answer.map(|(_, results)| results.as_slice());
        assert_eq!(results, Some(&["win-pc: no machines".to_owned()][..]));
    });
}
