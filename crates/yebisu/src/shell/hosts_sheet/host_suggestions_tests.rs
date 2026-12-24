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
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1600.)));
    let host = crate::core_mock::Host::default();
    let backend = host.recorded(false).unwrap_or_else(|e| panic!("{e}")).0;
    view.update(cx, |this, cx| {
        this.setup.hosts = vec![HOST.into()];
        this.terminal.core_test_backend = Some(backend);
        this.connect_named_core(HOST.into(), "default".into(), None, cx)
            .unwrap_or_else(|e| panic!("{e}"));
    });
    pump(&view, cx, |this| this.terminal.live.connected);
    let log = Log::default();
    let written = log.clone();
    view.update(cx, |this, cx| {
        this.shell.hosts_sheet.over_terminal = true;
        this.shell.hosts_sheet.suggestions.runner = Some(Arc::new(move |host, script| {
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
    view.read_with(cx, |this, _| {
        // The user typed so far stays, as with a Bonjour row.
        assert_eq!(this.setup_input.text, "sam@100.64.0.7");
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
