use super::*;
use gpui::{
    Entity, Modifiers, ScrollDelta, ScrollEvent, ScrollSource, TestAppContext, TouchPhase,
    VisualTestContext, point, size,
};
use std::{
    sync::mpsc::{self, Sender},
    thread,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(2);

struct FakeBrowser {
    snapshots: Sender<(Status, Vec<Device>)>,
    stopped: mpsc::Receiver<()>,
    worker: thread::ThreadId,
}

fn open(cx: &mut TestAppContext) -> (FakeBrowser, Entity<Smoke>, &mut VisualTestContext) {
    let (snapshots, incoming) = mpsc::channel::<(Status, Vec<Device>)>();
    let (stop, stopped) = mpsc::channel();
    let (started, worker) = mpsc::channel();
    let (entity, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    entity.update(cx, |this, cx| {
        this.hosts_open_add(SheetMode::Add, "", cx);
        this.start_nearby_with(
            move |mailbox| {
                let _ = started.send(thread::current().id());
                while !mailbox.cancelled() {
                    match incoming.recv_timeout(Duration::from_millis(5)) {
                        Ok((status, devices)) => mailbox.publish(status, devices),
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
                let _ = stop.send(());
            },
            cx,
        );
    });
    let worker = worker
        .recv_timeout(TIMEOUT)
        .unwrap_or_else(|error| panic!("{error}"));
    (
        FakeBrowser {
            snapshots,
            stopped,
            worker,
        },
        entity,
        cx,
    )
}

fn device(name: &str, address: &str) -> Device {
    Device {
        name: name.into(),
        address: address.into(),
    }
}

fn pump(cx: &mut VisualTestContext, mut received: impl FnMut(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        cx.run_until_parked();
        cx.background_executor.advance_clock(POLL_INTERVAL);
        cx.run_until_parked();
        if received(cx) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "fake browser update did not reach the sheet"
        );
        thread::sleep(Duration::from_millis(1));
    }
}

#[gpui::test]
fn nearby_rows_appear_and_disappear(cx: &mut TestAppContext) {
    let (fake, _, cx) = open(cx);
    assert_ne!(fake.worker, thread::current().id());
    fake.snapshots
        .send((Status::WaitingForPermission, vec![]))
        .unwrap_or_else(|error| panic!("{error}"));
    fake.snapshots
        .send((Status::Searching, vec![device("Studio", "studio.local")]))
        .unwrap_or_else(|error| panic!("{error}"));
    pump(cx, |cx| cx.debug_bounds("nearby-device-0").is_some());
    assert_eq!(
        cx.debug_bounds("nearby-device-0")
            .map(|row| row.size.height),
        Some(px(56.))
    );
    fake.snapshots
        .send((Status::Unavailable, vec![]))
        .unwrap_or_else(|error| panic!("{error}"));
    pump(cx, |cx| cx.debug_bounds("nearby-device-0").is_none());
}

#[gpui::test]
fn nearby_tap_fills_host_and_name_but_preserves_hand_typed_name(cx: &mut TestAppContext) {
    let (fake, view, cx) = open(cx);
    view.update(cx, |this, cx| {
        this.setup_input.set_text("alex@".into());
        cx.notify();
    });
    fake.snapshots
        .send((
            Status::Finished,
            vec![
                device("Mini", "mini.local"),
                device("Studio", "studio.local:2222"),
            ],
        ))
        .unwrap_or_else(|error| panic!("{error}"));
    pump(cx, |cx| cx.debug_bounds("nearby-device-1").is_some());
    let first = cx
        .debug_bounds("nearby-device-0")
        .unwrap_or_else(|| panic!("first row missing"));
    cx.simulate_click(first.center(), Modifiers::default());
    view.update(cx, |this, cx| {
        assert_eq!(this.setup_input.text, "alex@mini.local");
        assert_eq!(
            this.shell
                .hosts_sheet
                .name
                .as_ref()
                .and_then(|field| field.read(cx).name_to_save("alex@mini.local"))
                .as_deref(),
            Some("Mini")
        );
        assert!(!this.setup.busy);
        assert!(this.setup.pending.is_none() && !this.terminal.open);
    });

    let name = cx
        .debug_bounds("host-name-field")
        .unwrap_or_else(|| panic!("Name field missing"));
    cx.simulate_click(name.center(), Modifiers::default());
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("Workshop");
    let second = cx
        .debug_bounds("nearby-device-1")
        .unwrap_or_else(|| panic!("second row missing"));
    cx.simulate_click(second.center(), Modifiers::default());
    view.update(cx, |this, cx| {
        assert_eq!(this.setup_input.text, "alex@studio.local:2222");
        assert_eq!(
            this.shell
                .hosts_sheet
                .name
                .as_ref()
                .and_then(|field| field.read(cx).name_to_save("alex@studio.local:2222"))
                .as_deref(),
            Some("Workshop")
        );
        assert!(!this.setup.busy);
        assert!(this.setup.pending.is_none() && !this.terminal.open);
    });
}

#[gpui::test]
fn closing_add_host_stops_browsing(cx: &mut TestAppContext) {
    let (fake, _, cx) = open(cx);
    fake.snapshots
        .send((Status::Searching, vec![device("Studio", "studio.local")]))
        .unwrap_or_else(|error| panic!("{error}"));
    pump(cx, |cx| cx.debug_bounds("nearby-device-0").is_some());
    let cancel = cx
        .debug_bounds("hosts-add-cancel")
        .unwrap_or_else(|| panic!("Cancel is missing"));
    cx.simulate_click(cancel.center(), Modifiers::default());
    fake.stopped
        .recv_timeout(TIMEOUT)
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(cx.debug_bounds("nearby-device-0").is_none());
}

#[gpui::test]
fn nearby_snapshot_caps_rows_and_excludes_saved_hosts(cx: &mut TestAppContext) {
    let (fake, view, cx) = open(cx);
    view.update(cx, |this, _| {
        this.setup.hosts.push("other@mac-00.local".into())
    });
    let devices = (0..MAX_DEVICES + 8)
        .map(|index| device(&format!("Mac {index:02}"), &format!("mac-{index:02}.local")))
        .collect();
    fake.snapshots
        .send((Status::Finished, devices))
        .unwrap_or_else(|error| panic!("{error}"));
    pump(cx, |cx| cx.debug_bounds("nearby-device-0").is_some());
    view.update(cx, |this, _| {
        let sheet = &this.shell.hosts_sheet.nearby;
        assert_eq!(sheet.snapshot.devices.len(), MAX_DEVICES);
        assert_eq!(
            sheet.visible_devices(&this.setup.hosts).count(),
            MAX_DEVICES - 1
        );
    });
}

fn row(cx: &mut VisualTestContext, name: &'static str) -> gpui::Bounds<gpui::Pixels> {
    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is not drawn"))
}

fn addresses(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |this, _| {
        this.shell
            .hosts_sheet
            .nearby
            .visible_devices(&this.setup.hosts)
            .map(|device| device.address.clone())
            .collect()
    })
}

/// Issue 1504: every machine of a long list can be reached by touch.
#[gpui::test]
fn issue_1504_the_last_of_20_machines_can_be_scrolled_to_and_tapped(cx: &mut TestAppContext) {
    let (fake, view, cx) = open(cx);
    let devices = (1..=20)
        .map(|index| {
            device(
                &format!("test-{index:02}"),
                &format!("test-{index:02}.local"),
            )
        })
        .collect();
    fake.snapshots
        .send((Status::Finished, devices))
        .unwrap_or_else(|error| panic!("{error}"));
    pump(cx, |cx| cx.debug_bounds("nearby-device-19").is_some());
    let list = row(cx, "nearby-rows");
    assert!(
        row(cx, "nearby-device-19").top() >= list.bottom(),
        "the last machine starts below the list"
    );
    let offset = |cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| {
            this.shell.indicators.nearby.handle().offset().y
        })
    };
    loop {
        let before = offset(cx);
        // The sheet scrolls under the same finger, so aim at the list again.
        let list = row(cx, "nearby-rows");
        cx.simulate_event(ScrollEvent {
            position: list.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-100.))),
            modifiers: Modifiers::none(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Touch,
        });
        cx.run_until_parked();
        if offset(cx) == before {
            break;
        }
    }
    let list = row(cx, "nearby-rows");
    let last = row(cx, "nearby-device-19");
    assert!(
        last.top() >= list.top() && last.bottom() <= list.bottom(),
        "{last:?} is not inside {list:?}"
    );
    cx.simulate_click(last.center(), Modifiers::default());
    view.read_with(cx, |this, _| {
        assert_eq!(this.setup_input.text, "test-20.local");
    });
}

/// Issue 29: a machine found later never moves the row under the finger.
#[gpui::test]
fn issue_29_a_machine_found_later_does_not_move_the_rows(cx: &mut TestAppContext) {
    let (fake, view, cx) = open(cx);
    fake.snapshots
        .send((Status::Searching, vec![device("Studio", "studio.local")]))
        .unwrap_or_else(|error| panic!("{error}"));
    pump(cx, |cx| cx.debug_bounds("nearby-device-0").is_some());
    let before = row(cx, "nearby-device-0");
    fake.snapshots
        .send((
            Status::Searching,
            vec![
                device("Mini", "mini.local"),
                device("Studio", "studio.local"),
            ],
        ))
        .unwrap_or_else(|error| panic!("{error}"));
    pump(cx, |cx| cx.debug_bounds("nearby-device-1").is_some());
    assert_eq!(addresses(&view, cx), ["studio.local", "mini.local"]);
    assert_eq!(row(cx, "nearby-device-0"), before);
    cx.simulate_click(before.center(), Modifiers::default());
    view.read_with(cx, |this, _| {
        assert_eq!(this.setup_input.text, "studio.local");
    });
}

/// Issue 29: the machines found last time are there when the sheet opens
/// again; the new search confirms each or, at its end, takes it away.
#[gpui::test]
fn issue_29_the_sheet_opens_again_with_the_machines_found_before(cx: &mut TestAppContext) {
    let (fake, view, cx) = open(cx);
    fake.snapshots
        .send((
            Status::Finished,
            vec![
                device("Mini", "mini.local"),
                device("Studio", "studio.local"),
            ],
        ))
        .unwrap_or_else(|error| panic!("{error}"));
    pump(cx, |cx| cx.debug_bounds("nearby-device-1").is_some());
    view.update(cx, |this, cx| {
        this.hosts_close(cx);
        assert!(this.shell.hosts_sheet.nearby.chosen.is_none());
        this.hosts_open_add(SheetMode::Add, "", cx);
    });
    let (snapshots, incoming) = mpsc::channel::<(Status, Vec<Device>)>();
    view.update(cx, |this, cx| {
        this.start_nearby_with(
            move |mailbox| {
                while let Ok((status, devices)) = incoming.recv() {
                    mailbox.publish(status, devices);
                }
            },
            cx,
        );
    });
    assert_eq!(addresses(&view, cx), ["mini.local", "studio.local"]);
    let publish = |status, devices| {
        snapshots
            .send((status, devices))
            .unwrap_or_else(|error| panic!("{error}"));
    };
    let studio = || device("Studio", "studio.local");
    publish(
        Status::Searching,
        vec![device("Air", "air.local"), studio()],
    );
    pump(cx, |cx| cx.debug_bounds("nearby-device-2").is_some());
    assert_eq!(
        addresses(&view, cx),
        ["mini.local", "studio.local", "air.local"]
    );
    publish(Status::Finished, vec![device("Air", "air.local"), studio()]);
    pump(cx, |cx| cx.debug_bounds("nearby-device-2").is_none());
    assert_eq!(addresses(&view, cx), ["studio.local", "air.local"]);
}
