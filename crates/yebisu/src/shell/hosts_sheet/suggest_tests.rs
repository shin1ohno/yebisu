//! Suggestions as a person uses them: taps on the drawn sheet, a clipboard,
//! and a saved host that answers a look.
use super::*;
use gpui::{
    ClipboardItem, Entity, Pixels, Point, TestAppContext, TouchEvent, TouchId, TouchPhase,
    VisualTestContext, size,
};
use std::{
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

type Asked = Arc<Mutex<Vec<String>>>;

/// The Add host sheet with `saved` hosts; a look on any of them answers with
/// `answer`, and what was asked is kept.
fn sheet<'a>(
    cx: &'a mut TestAppContext,
    width: f32,
    saved: &[&str],
    answer: serde_json::Value,
) -> (Entity<Smoke>, Asked, &'a mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(width), px(2000.)));
    let asked = Asked::default();
    let record = asked.clone();
    view.update(cx, |this, cx| {
        this.setup.loaded = true;
        this.setup.hosts = saved.iter().map(|host| (*host).to_owned()).collect();
        this.hosts_open_add(SheetMode::Add, "", cx);
        this.shell.hosts_sheet.sources.run = Some(Arc::new(move |host, _| {
            let mut asked = record.lock().unwrap_or_else(PoisonError::into_inner);
            asked.push(host.to_owned());
            Ok(answer.to_string().into_bytes())
        }));
        cx.notify();
    });
    cx.run_until_parked();
    (view, asked, cx)
}

fn tap(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector);
    let at = bounds.unwrap_or_else(|| panic!("{selector} is not painted"));
    touch(cx, TouchPhase::Started, at.center());
    touch(cx, TouchPhase::Ended, at.center());
    cx.run_until_parked();
}

fn touch(cx: &mut VisualTestContext, phase: TouchPhase, position: Point<Pixels>) {
    cx.simulate_event(TouchEvent {
        id: TouchId(1),
        phase,
        position,
        predicted_position: None,
        force: None,
    });
}

fn rows(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |this, _| {
        let rows = this.suggested_machines().rows;
        rows.iter()
            .map(|row| format!("{} [{}]", row.address.text(), row.sources_text()))
            .collect()
    })
}

fn paste(cx: &mut VisualTestContext, text: &str) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
    tap(cx, "suggest-paste");
}

fn fields(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> (String, String) {
    view.read_with(cx, |this, _| {
        let flow = this.shell.hosts_sheet.add.as_ref().map(|s| &s.flow);
        let options = flow.map(|flow| flow.options_text.clone());
        (this.setup_input.text.clone(), options.unwrap_or_default())
    })
}

/// Whether the host key of the form was asked for. A host test has no SSH, so
/// its job ends at once with a failed scan.
fn scanning(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |this, _| {
        let session = this.shell.hosts_sheet.add.as_ref();
        session.is_some_and(|session| {
            session.flow.scanning || matches!(session.notice, Some(Notice::ScanFailed(_)))
        })
    })
}

const CONFIG: &str = "Host db\n  HostName db.example\n  ProxyJump me@studio.example\n  User sam\n\
    Host plain\n  HostName plain.example\n";

fn paste_and_choose(cx: &mut TestAppContext, width: f32) {
    let saved = ["me@studio.example"];
    let (view, asked, cx) = sheet(cx, width, &saved, serde_json::json!({}));
    assert!(rows(&view, cx).is_empty());
    paste(cx, CONFIG);
    assert_eq!(
        rows(&view, cx),
        ["sam@db.example [SSH config]", "plain.example [SSH config]"]
    );
    // No account is known for `plain`: the tap fills and reads nothing.
    tap(cx, "nearby-device-1");
    assert_eq!(fields(&view, cx), ("plain.example".into(), String::new()));
    assert!(!scanning(&view, cx));
    // `db` is complete: the tap fills the route too and reads the host key.
    tap(cx, "nearby-device-0");
    assert_eq!(
        fields(&view, cx),
        ("sam@db.example".into(), "-J me@studio.example".into())
    );
    assert!(
        asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    );
    view.read_with(cx, |this, _| {
        assert!(this.setup.pending.is_none(), "nothing is trusted by a tap");
        assert_eq!(this.setup.hosts, saved);
    });
}

#[gpui::test]
fn a_pasted_config_fills_the_form(cx: &mut TestAppContext) {
    paste_and_choose(cx, 1376.);
}

#[gpui::test]
fn a_pasted_config_fills_the_form_in_a_narrow_window(cx: &mut TestAppContext) {
    paste_and_choose(cx, 320.);
}

#[gpui::test]
fn a_host_is_asked_only_after_two_taps_and_only_that_one(cx: &mut TestAppContext) {
    let answer = serde_json::json!({
        "config": "Host web\n  HostName web.example\n",
        "machines": ["sam@lab.example"],
        "tailscale": {"BackendState": "Running", "Peer": {
            "a": {"DNSName": "web.example.", "OS": "linux", "Online": true},
            "b": {"DNSName": "studio.example.", "OS": "linux", "Online": true},
        }},
    });
    let saved = ["me@studio.example", "me@other.example"];
    let (view, asked, cx) = sheet(cx, 1376., &saved, answer);
    let asked =
        |_: &mut VisualTestContext| asked.lock().unwrap_or_else(PoisonError::into_inner).clone();
    tap(cx, "suggest-look");
    assert!(asked(cx).is_empty(), "opening the choice asked a host");
    tap(cx, "suggest-look-0");
    let deadline = Instant::now() + Duration::from_secs(5);
    while rows(&view, cx).is_empty() {
        assert!(Instant::now() < deadline, "no answer");
        cx.run_until_parked();
    }
    assert_eq!(asked(cx), ["me@studio.example"]);
    // The computer itself is saved, and one machine from two sources is one.
    assert_eq!(
        rows(&view, cx),
        [
            "sam@lab.example [Herdr]",
            "me@web.example [SSH config · Tailscale]"
        ]
    );
}

#[gpui::test]
fn closing_the_sheet_cancels_a_look_and_forgets_the_machines(cx: &mut TestAppContext) {
    let (view, _, cx) = sheet(cx, 1376., &["me@studio.example"], serde_json::json!({}));
    paste(cx, CONFIG);
    let stop = Arc::new(AtomicBool::new(false));
    view.update(cx, |this, cx| {
        this.shell.hosts_sheet.sources.looking = Some(Looking {
            name: "studio".into(),
            stop: stop.clone(),
            _task: Task::ready(()),
        });
        this.hosts_close(cx);
        this.hosts_open_add(SheetMode::Add, "", cx);
    });
    cx.run_until_parked();
    assert!(stop.load(Ordering::Acquire), "the look goes on");
    assert!(rows(&view, cx).is_empty());
}

#[gpui::test]
fn options_typed_by_hand_are_kept_and_no_key_is_read(cx: &mut TestAppContext) {
    let (view, _, cx) = sheet(cx, 1376., &["me@studio.example"], serde_json::json!({}));
    let options = view.read_with(cx, |this, _| this.shell.hosts_sheet.options.clone());
    let options = options.unwrap_or_else(|| panic!("no options field"));
    options.update(cx, |field, cx| {
        field.set_text("-o HostKeyAlias=mine".into());
        cx.notify();
    });
    paste(cx, CONFIG);
    tap(cx, "nearby-device-0");
    assert_eq!(
        fields(&view, cx),
        ("sam@db.example".into(), "-o HostKeyAlias=mine".into())
    );
    assert!(!scanning(&view, cx));
}

#[gpui::test]
fn choosing_another_machine_takes_the_first_ones_route_away(cx: &mut TestAppContext) {
    let (view, _, cx) = sheet(cx, 1376., &["me@studio.example"], serde_json::json!({}));
    paste(cx, CONFIG);
    tap(cx, "nearby-device-0");
    view.update(cx, |this, cx| {
        // The key read ended without an answer.
        this.setup.busy = false;
        if let Some(session) = this.shell.hosts_sheet.add.as_mut() {
            session.cancel_scan();
        }
        cx.notify();
    });
    cx.run_until_parked();
    tap(cx, "nearby-device-1");
    let (host, options) = fields(&view, cx);
    // Neither the route nor the account of the first machine moves over.
    assert_eq!((host.as_str(), options.as_str()), ("plain.example", ""));
}

#[gpui::test]
fn a_machine_that_cannot_be_reached_is_offered_through_its_computer(cx: &mut TestAppContext) {
    let answer = serde_json::json!({"config": "Host web\n  HostName web.internal\n"});
    let (view, _, cx) = sheet(cx, 1376., &["me@studio.example"], answer);
    tap(cx, "suggest-look");
    tap(cx, "suggest-look-0");
    assert_eq!(rows(&view, cx), ["me@web.internal [SSH config]"]);
    assert!(cx.debug_bounds("host-reach-through").is_none());
    tap(cx, "nearby-device-0");
    let deadline = Instant::now() + Duration::from_secs(5);
    while cx.debug_bounds("host-reach-through").is_none() {
        assert!(Instant::now() < deadline, "the way through is not offered");
        cx.run_until_parked();
    }
    tap(cx, "host-reach-through");
    assert_eq!(
        fields(&view, cx),
        ("me@web.internal".into(), "-J me@studio.example".into())
    );
    // It is tried once: the same way is not offered again.
    cx.run_until_parked();
    assert!(cx.debug_bounds("host-reach-through").is_none());
}

#[gpui::test]
fn an_account_typed_by_hand_is_kept_and_no_key_is_read(cx: &mut TestAppContext) {
    let (view, _, cx) = sheet(cx, 1376., &["me@studio.example"], serde_json::json!({}));
    view.update(cx, |this, cx| {
        this.setup_input.set_text("kim@".into());
        cx.notify();
    });
    paste(cx, CONFIG);
    tap(cx, "nearby-device-1");
    assert_eq!(fields(&view, cx).0, "kim@plain.example");
    assert!(!scanning(&view, cx));
}

#[gpui::test]
fn two_machines_at_one_private_address_are_told_apart(cx: &mut TestAppContext) {
    let saved = ["me@j1.example", "me@j2.example"];
    let (view, _, cx) = sheet(cx, 1376., &saved, serde_json::json!({}));
    paste(
        cx,
        "Host a\n  HostName 10.0.0.5\n  ProxyJump me@j1.example\n\
         Host b\n  HostName 10.0.0.5\n  ProxyJump me@j2.example\n",
    );
    for (row, jump) in [("nearby-device-1", "j2"), ("nearby-device-0", "j1")] {
        tap(cx, row);
        let expected = ("10.0.0.5".into(), format!("-J me@{jump}.example"));
        assert_eq!(fields(&view, cx), expected);
        let ticked = ["nearby-chosen-0", "nearby-chosen-1"];
        let ticked = ticked.map(|tick| cx.debug_bounds(tick).is_some());
        assert_eq!(ticked, [jump == "j1", jump == "j2"]);
    }
}

#[gpui::test]
fn the_last_paste_wins(cx: &mut TestAppContext) {
    let (view, _, cx) = sheet(cx, 1376., &[], serde_json::json!({}));
    cx.write_to_clipboard(ClipboardItem::new_string(CONFIG.into()));
    view.update(cx, |this, cx| this.paste_ssh_config(cx));
    let long = "x".repeat(MAX_CONFIG_BYTES + 1);
    cx.write_to_clipboard(ClipboardItem::new_string(long));
    view.update(cx, |this, cx| this.paste_ssh_config(cx));
    cx.run_until_parked();
    assert!(rows(&view, cx).is_empty());
}

#[gpui::test]
fn a_row_or_a_host_that_is_gone_does_nothing(cx: &mut TestAppContext) {
    let (view, asked, cx) = sheet(cx, 1376., &["me@studio.example"], serde_json::json!({}));
    paste(cx, CONFIG);
    view.update(cx, |this, cx| {
        let row = this.suggested_machines().rows[0].clone();
        this.setup.hosts.push("sam@db.example".into());
        this.choose_nearby(&row, cx);
        assert_eq!(this.setup_input.text, "");
        this.look_on("me@deleted.example", cx);
    });
    cx.run_until_parked();
    let asked = asked.lock().unwrap_or_else(PoisonError::into_inner);
    assert!(asked.is_empty(), "{asked:?}");
}

#[gpui::test]
fn a_second_look_on_a_host_replaces_its_first(cx: &mut TestAppContext) {
    let (view, asked, cx) = sheet(cx, 1376., &["me@studio.example"], serde_json::json!({}));
    for _ in 0..2 {
        tap(cx, "suggest-look");
        tap(cx, "suggest-look-0");
    }
    let asked = asked.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(asked.len(), 2);
    view.read_with(cx, |this, _| {
        assert_eq!(this.shell.hosts_sheet.sources.notes().count(), 1);
    });
}

#[gpui::test]
fn text_typed_like_a_row_is_the_persons(cx: &mut TestAppContext) {
    let (view, _, cx) = sheet(cx, 1376., &["me@studio.example"], serde_json::json!({}));
    let write = |view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str| {
        view.update(cx, |this, cx| {
            this.setup_input.set_text(text.into());
            this.hosts_sync_field();
            cx.notify();
        });
        cx.run_until_parked();
    };
    write(&view, cx, "kim@");
    paste(cx, CONFIG);
    tap(cx, "nearby-device-0");
    assert_eq!(fields(&view, cx).0, "sam@db.example");
    write(&view, cx, "");
    write(&view, cx, "sam@db.example");
    tap(cx, "nearby-device-1");
    assert_eq!(fields(&view, cx).0, "sam@plain.example");
}

#[gpui::test]
fn issue_586_a_machine_of_an_included_file_fills_the_host_and_the_way_there(
    cx: &mut TestAppContext,
) {
    let more = "Host behind\n  User ann\n  ProxyJump sam@gate.example\nHost gate\n  \
        User sam\n  HostName gate.example\n";
    let answer = serde_json::json!({
        "config": "Include \"config.d\\\\*\"\nHost box\n  HostName box.example\n",
        "includes": [["config.d\\*", [more]]],
    });
    let saved = ["me@studio.example", "sam@gate.example"];
    let (view, _, cx) = sheet(cx, 1376., &saved, answer);
    tap(cx, "suggest-look");
    tap(cx, "suggest-look-0");
    assert_eq!(
        rows(&view, cx),
        ["ann@behind [SSH config]", "me@box.example [SSH config]"],
        "the saved gate is not offered"
    );
    tap(cx, "nearby-device-0");
    let way = "-J sam@gate.example".to_owned();
    assert_eq!(fields(&view, cx), ("ann@behind".into(), way));
}

/// The form after a look on `studio` named a machine whose direct scan
/// failed: the way through studio is offered.
fn offered<'a>(cx: &'a mut TestAppContext) -> (Entity<Smoke>, &'a mut VisualTestContext) {
    let answer = serde_json::json!({"config": "Host web\n  HostName web.internal\n"});
    let (view, _, cx) = sheet(cx, 1376., &["me@studio.example"], answer);
    tap(cx, "suggest-look");
    tap(cx, "suggest-look-0");
    tap(cx, "nearby-device-0");
    let deadline = Instant::now() + Duration::from_secs(5);
    while cx.debug_bounds("host-reach-through").is_none() {
        assert!(Instant::now() < deadline, "the way through is not offered");
        cx.run_until_parked();
    }
    (view, cx)
}

#[gpui::test]
fn the_way_through_a_computer_waits_for_a_tap_and_trusts_nobody(cx: &mut TestAppContext) {
    let (view, cx) = offered(cx);
    let state = |cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| {
            assert!(this.setup.pending.is_none() && this.setup.fingerprints.is_empty());
            assert_eq!(this.setup.hosts, ["me@studio.example"], "a host was saved");
            assert!(this.setup.saved_options("me@studio.example").is_none());
            let flow = this.shell.hosts_sheet.add.as_ref().map(|s| &s.flow);
            let flow = flow.unwrap_or_else(|| panic!("no sheet"));
            assert!(!flow.can_trust());
            (this.setup.started.clone(), flow.options_text.clone())
        })
    };
    // Offered, it changes nothing for as long as nobody taps it.
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    let direct = "scan me@web.internal".to_owned();
    assert_eq!(state(cx), (vec![direct.clone()], String::new()));
    tap(cx, "host-reach-through");
    // One more scan with the jump, and neither a sign-in nor a trust.
    let way = "-J me@studio.example".to_owned();
    assert_eq!(state(cx), (vec![direct.clone(), direct], way));
}

/// The scan that the tap starts, over real pins: the computer keeps its key,
/// and the machine's new key is only shown.
#[gpui::test]
fn the_way_through_a_computer_changes_no_pin(cx: &mut TestAppContext) {
    use crate::{
        hosts::pin_support::{K1, K2, Root, host_key, save_pinned},
        setup::{Reply, RoutedFound, scan},
    };
    use sheprd_client::ssh::{HostKeyScan, NewHostKey};
    let (view, cx) = offered(cx);
    tap(cx, "host-reach-through");
    let pending = view.read_with(cx, |this, _| {
        this.shell
            .hosts_sheet
            .add
            .as_ref()
            .and_then(|s| s.pending())
    });
    let pending = pending.unwrap_or_else(|| panic!("the form has no route"));
    let done = (|| -> crate::Result<()> {
        let root = Root::new("reach-through")?;
        save_pinned(&root, &[("me@studio.example", K1)])?;
        let (hosts, pins) = (
            root.store().load_hosts()?,
            std::fs::read(root.known_hosts_path())?,
        );
        let offered = host_key(K2)?;
        let target = "me@web.internal".to_owned();
        let reply = scan(&hosts, target, &pending, |spec| {
            // The machine is looked up under its own name, not the computer's.
            assert!(!spec.pin_name().as_str().contains("studio"));
            // The computer's own key is asked for on the way, by its pins.
            let hops = spec.jumps().iter().map(|hop| hop.pin_name().as_str());
            assert_eq!(hops.collect::<Vec<_>>(), ["studio.example"]);
            let shown = vec![sheprd_client::ssh::HostKeyFingerprint {
                kind: offered.algorithm().to_owned(),
                bits: 256,
                fingerprint: offered.fingerprint(),
            }];
            let key = NewHostKey::fixture_for_tests(root.known_hosts_path(), shown);
            Ok(RoutedFound::New(key))
        })?;
        assert!(matches!(
            reply,
            Reply::Scanned(_, _, HostKeyScan::New(_), _)
        ));
        assert_eq!(std::fs::read(root.known_hosts_path())?, pins);
        assert_eq!(root.store().load_hosts()?, hosts);
        Ok(())
    })();
    done.unwrap_or_else(|error| panic!("{error}"));
}
