use super::*;
use crate::shell::{add_host::SheetMode, hosts_sheet::suggest::Sources};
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
        this.hosts_open_add(SheetMode::Add, "", cx);
        this.shell.hosts_sheet.sources.runner = Some(Arc::new(move |host, script, _| {
            let mut log = written.lock().unwrap_or_else(PoisonError::into_inner);
            log.push((host.into(), script.into()));
            Ok(answer())
        }));
        // Its files say nothing.
        this.shell.hosts_sheet.sources.run = Some(Arc::new(|_, _| Ok(b"{}".to_vec())));
    });
    cx.run_until_parked();
    (view, host, log, cx)
}

fn tap(cx: &mut VisualTestContext, id: &'static str) {
    let row = cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
    cx.simulate_click(row.center(), Modifiers::default());
    cx.run_until_parked();
}

/// Chooses the first saved host to look on.
fn look(cx: &mut VisualTestContext) {
    tap(cx, "suggest-look");
    tap(cx, "suggest-look-0");
}

fn sources(this: &mut Smoke) -> &mut Sources {
    &mut this.shell.hosts_sheet.sources
}

fn asked(log: &Log) -> Vec<(String, String)> {
    log.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

#[gpui::test]
fn issue_1380_a_host_is_asked_only_by_its_button_and_a_row_only_types(cx: &mut TestAppContext) {
    let (view, _host, log, cx) = sheet(cx);
    assert!(asked(&log).is_empty(), "opening the sheet asks nothing");
    tap(cx, "suggest-look");
    assert!(asked(&log).is_empty(), "the choice of a host asks nothing");
    assert!(cx.debug_bounds("host-suggestion-0").is_none());
    tap(cx, "suggest-look-0");
    let script = suggestions::script(Some("default")).unwrap_or_default();
    assert_eq!(asked(&log), [(HOST.to_owned(), script)]);

    tap(cx, "nearby-device-0");
    view.read_with(cx, |this, _| {
        assert_eq!(this.setup_input.text, "sam@box:2222");
        assert!(!this.nearby_needs_username());
        // The address is complete, so its key is read; it is not trusted.
        assert_eq!(this.setup.started, ["scan sam@box:2222"]);
    });
    tap(cx, "nearby-device-1");
    view.update(cx, |this, cx| {
        // `sam` is the other row's account, and nobody typed it.
        assert_eq!(this.setup_input.text, "100.64.0.7");
        assert!(this.nearby_needs_username());
        this.setup_input.set_text("kim@".into());
        cx.notify();
    });
    cx.run_until_parked();
    tap(cx, "nearby-device-1");
    view.read_with(cx, |this, _| {
        // The user typed so far stays, as with a Bonjour row.
        assert_eq!(this.setup_input.text, "kim@100.64.0.7");
        assert_eq!(this.setup.started.len(), 1, "typing is no scan");
        assert!(this.setup.pending.is_none(), "nothing is trusted");
        assert_eq!(this.setup.hosts, [HOST]);
    });
}

#[gpui::test]
fn issue_1761_a_distro_opens_a_terminal_through_the_host_that_knows_it(cx: &mut TestAppContext) {
    let (view, host, _log, cx) = sheet(cx);
    look(cx);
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

fn results(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |this, _| {
        this.shell.hosts_sheet.sources.notes().cloned().collect()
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
        let asked = sources(this);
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
    look(cx);
    assert_eq!(stopped(), [false], "one host is asked");
    assert!(cx.debug_bounds("suggest-look-0").is_none());
    tap(cx, "suggest-look");
    assert_eq!(stopped(), [true], "the command is told to stop");
    cx.executor().advance_clock(late);
    cx.run_until_parked();
    assert!(results(&view, cx).is_empty(), "a late answer is dropped");
    // The same button asks again, and closing the sheet stops that too.
    look(cx);
    view.update(cx, |this, cx| this.hosts_close(cx));
    assert_eq!(stopped(), [true, true]);
}

#[gpui::test]
fn issue_1761_each_asked_host_has_one_line_with_its_result(cx: &mut TestAppContext) {
    let (view, _host, _log, cx) = sheet(cx);
    look(cx);
    assert_eq!(results(&view, cx), ["win-pc: 3 machines"]);
    assert!(cx.debug_bounds("host-suggestions-result-0").is_some());
    view.update(cx, |this, _| {
        sources(this).runner = Some(Arc::new(|_, _, _| Err(crate::Error::Ssh("away".into()))));
    });
    look(cx);
    let silent = "Herdr on win-pc did not answer.";
    assert_eq!(results(&view, cx), ["win-pc: no machines", silent]);
    // Without python3 there the files are not read; Herdr still answers.
    let no_files = |this: &mut Smoke| {
        let why = || crate::Error::Ssh("python3 is needed there".into());
        sources(this).run = Some(Arc::new(move |_, _| Err(why())));
    };
    view.update(cx, |this, _| no_files(this));
    look(cx);
    let [line] = <[String; 1]>::try_from(results(&view, cx)).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(line.starts_with("Could not look on win-pc: "), "{line}");
    view.update(cx, |this, _| {
        sources(this).runner = Some(Arc::new(|_, _, _| Ok(answer())));
    });
    look(cx);
    let unread = "SSH config not read: python3 is needed there";
    assert_eq!(results(&view, cx), ["win-pc: 3 machines", unread]);
    let not_running = "box: Herdr 2 is not running";
    for (running, count, text) in [
        (true, 0, "box: no machines".to_owned()),
        (true, 1, "box: 1 machine".to_owned()),
        (false, 0, not_running.to_owned()),
        (false, 2, format!("{not_running}, 2 machines")),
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
        look(cx);
        pump(&view, cx, |this| !this.shell.hosts_sheet.sources.looks());
        let script = suggestions::script(session).unwrap_or_default();
        assert_eq!(asked(&log).pop(), Some((ONLY.to_owned(), script)));
        let said = results(&view, cx).join("\n");
        assert_eq!(said.contains("not running"), session.is_none(), "{said}");
    }
    let _ = std::fs::remove_dir_all(root);
}

/// Cancel while the files are read: the check for a running Herdr 2 would be
/// one more connection to the host.
#[test]
fn issue_2076_after_a_cancel_the_host_is_not_even_checked() {
    let root = std::env::temp_dir().join(format!("yebisu-only-stop-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    const ONLY: &str = "me@only-stop.invalid";
    running_only::set(&root, ONLY, true).unwrap_or_else(|e| panic!("{e}"));
    let checks = Arc::new(Mutex::new(0));
    let count = checks.clone();
    let check = move |_: &str| {
        *count.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Ok(["default".to_owned()].into())
    };
    running_only::fake::answer(ONLY, root.clone(), Arc::new(check));
    let asker = Asker {
        host: ONLY.into(),
        session: Some("default".into()),
        generation: 1,
    };
    let runner: Runner = Arc::new(|_, _, _| Ok(answer()));
    for (stopped, answered) in [(true, false), (false, true)] {
        let stop = Arc::new(AtomicBool::new(stopped));
        let known = ask(&asker, &[], &stop, Some(&runner));
        assert_eq!(known.answered, answered);
        let checks = *checks.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(checks, usize::from(!stopped));
    }
    let _ = std::fs::remove_dir_all(root);
}

/// Without a saved host there is nothing to look on; one that is not
/// connected is asked for its files alone.
#[gpui::test]
fn no_connected_host_and_no_herdr_is_asked(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1600.)));
    let log = Log::default();
    let written = log.clone();
    view.update(cx, |this, cx| {
        this.hosts_open_add(SheetMode::Add, "", cx);
        sources(this).run = Some(Arc::new(|_, _| Ok(b"{}".to_vec())));
        sources(this).runner = Some(Arc::new(move |host, script, _| {
            let mut log = written.lock().unwrap_or_else(PoisonError::into_inner);
            log.push((host.into(), script.into()));
            Ok(answer())
        }));
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("suggest-look").is_none());
    view.update(cx, |this, cx| {
        this.setup.hosts = vec![HOST.into()];
        cx.notify();
    });
    cx.run_until_parked();
    look(cx);
    assert_eq!(results(&view, cx), ["win-pc: no machines"]);
    assert!(asked(&log).is_empty());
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
        sources(this).runner = Some(Arc::new(move |_, _, _| Ok(answer.clone())));
    });
    look(cx);
    (view, host, cx)
}

fn shown(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<(String, &'static str)> {
    view.read_with(cx, |this, _| {
        let rows = this.suggested_machines().rows;
        let state = |row: &_| this.shell.hosts_sheet.sources.state(row);
        rows.iter()
            .map(|row| (row.name.clone(), state(row)))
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
    assert_eq!(rows, [("b".to_owned(), ""), ("build".to_owned(), "")]);
    tap(cx, "nearby-device-1");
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
        assert_eq!(this.setup.started, ["scan me@c.invalid:2222"]);
        assert!(this.setup.pending.is_none());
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
            ("old".to_owned(), " · offline"),
            ("studio".to_owned(), " · online")
        ]
    );
    tap(cx, "nearby-device-1");
    view.read_with(cx, |this, _| {
        assert_eq!(this.setup_input.text, "100.64.0.2");
        assert!(this.nearby_needs_username() && this.setup.started.is_empty());
    });
    // Anything else than the status suggests nothing, and is no error.
    let cut = answer(&tailnet[..tailnet.len() / 2]).into_bytes();
    view.update(cx, |this, _| {
        sources(this).runner = Some(Arc::new(move |_, _, _| Ok(cut.clone())));
    });
    look(cx);
    assert!(shown(&view, cx).is_empty());
    assert_eq!(results(&view, cx), ["win-pc: no machines"]);
}

/// The files of a host and its Herdr name the same machine: one row, with
/// Herdr's name for it.
#[gpui::test]
fn issue_1761_one_look_gives_one_list(cx: &mut TestAppContext) {
    let (view, _host, _log, cx) = sheet(cx);
    let files = serde_json::json!({
        "config": "Host lab\n  HostName lab.invalid\n",
        "machines": ["sam@box:2222"],
        "tailscale": {"BackendState": "Running", "Peer": {"a": {
            "DNSName": "work-pro.t.ts.net.", "OS": "macOS", "Online": true,
            "TailscaleIPs": ["100.64.0.7"]}}},
    });
    // The person calls it "desk" in Herdr; the files have only its address.
    let named = String::from_utf8_lossy(&answer()).replace(r#""name":"box""#, r#""name":"desk""#);
    view.update(cx, |this, _| {
        sources(this).run = Some(Arc::new(move |_, _| Ok(files.to_string().into_bytes())));
        sources(this).runner = Some(Arc::new(move |_, _, _| Ok(named.clone().into_bytes())));
    });
    look(cx);
    let rows = view.read_with(cx, |this, _| {
        let rows = this.suggested_machines().rows;
        let text = rows.iter().map(|row| {
            let state = this.shell.hosts_sheet.sources.state(row);
            let from = row.sources_text();
            format!("{}: {} [{from}{state}]", row.name, row.address.text())
        });
        text.collect::<Vec<_>>()
    });
    assert_eq!(
        rows,
        [
            "desk: sam@box:2222 [Herdr · online]",
            "lab: me@lab.invalid [SSH config]",
            "work-pro: work-pro.t.ts.net [Tailscale · online]",
        ]
    );
    assert_eq!(
        results(&view, cx),
        ["win-pc: 4 machines"],
        "ubuntu is the 4th"
    );
    assert!(cx.debug_bounds("host-suggestion-0").is_some());
    assert!(cx.debug_bounds("host-suggestion-1").is_none());
}
