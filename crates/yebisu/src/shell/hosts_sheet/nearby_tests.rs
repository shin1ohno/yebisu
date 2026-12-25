use super::{super::nearby::MAX_DEVICES, *};
use gpui::{
    Bounds, Entity, Modifiers, Pixels, Point, ScrollDelta, ScrollEvent, ScrollSource,
    TestAppContext, TouchPhase, VisualTestContext, point, size,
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

/// Add host in a short window with `count` devices found.
fn scrolling(
    cx: &mut TestAppContext,
    count: usize,
) -> (FakeBrowser, Entity<Smoke>, &mut VisualTestContext) {
    let (fake, view, cx) = open(cx);
    cx.simulate_resize(size(px(1032.), px(600.)));
    let devices = (0..count)
        .map(|index| device(&format!("Mac {index:02}"), &format!("mac-{index:02}.local")))
        .collect();
    fake.snapshots
        .send((Status::Finished, devices))
        .unwrap_or_else(|error| panic!("{error}"));
    pump(cx, |cx| cx.debug_bounds("nearby-device-0").is_some());
    // The list lies below the fold of a short sheet: bring it into view.
    view.update(cx, |this, cx| {
        let sheet = this.shell.indicators.add_host.handle();
        let list = this.shell.indicators.nearby.handle().bounds();
        let below = (list.bottom() - sheet.bounds().bottom()).max(px(0.));
        sheet.set_offset(point(px(0.), -below));
        cx.notify();
    });
    cx.run_until_parked();
    (fake, view, cx)
}

/// How far down the devices and the sheet around them are scrolled.
fn scrolled(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> (Pixels, Pixels) {
    view.read_with(cx, |this, _| {
        let indicators = &this.shell.indicators;
        (
            -indicators.nearby.handle().offset().y,
            -indicators.add_host.handle().offset().y,
        )
    })
}

fn pan(cx: &mut VisualTestContext, at: Point<Pixels>, y: f32) {
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(y))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Touch,
    });
    cx.run_until_parked();
}

/// The part of the sheet above the devices: the list's top, less a little.
fn above(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Point<Pixels> {
    view.read_with(cx, |this, _| {
        let list = this.shell.indicators.nearby.handle().bounds();
        let sheet = this.shell.indicators.add_host.handle().bounds();
        let at = point(list.center().x, (sheet.top() + list.top()) / 2.);
        assert!(sheet.contains(&at) && !list.contains(&at), "{at:?}");
        at
    })
}

/// herdr-app #1157: one swipe over a list moved the page around it too.
#[gpui::test]
fn issue_1157_a_swipe_over_the_devices_leaves_the_sheet_alone(cx: &mut TestAppContext) {
    let (_fake, view, cx) = scrolling(cx, 12);
    let (_, sheet) = scrolled(&view, cx);
    let at = view.read_with(cx, |this, _| {
        let indicators = &this.shell.indicators;
        assert!(indicators.nearby.handle().max_offset().y > px(60.));
        assert!(indicators.add_host.handle().max_offset().y > px(60.));
        indicators.nearby.handle().bounds().center()
    });
    pan(cx, at, -60.);
    assert_eq!(scrolled(&view, cx), (px(60.), sheet), "only the devices");
    // Beside the list the sheet scrolls as before.
    let outside = above(&view, cx);
    pan(cx, outside, 60.);
    assert_eq!(scrolled(&view, cx), (px(60.), sheet - px(60.)));
}

/// herdr-app #52: at the list's end the page behind it moved.
#[gpui::test]
fn issue_52_the_sheet_stays_when_the_devices_reach_their_end(cx: &mut TestAppContext) {
    let (_fake, view, cx) = scrolling(cx, 12);
    let (_, sheet) = scrolled(&view, cx);
    let (at, end) = view.read_with(cx, |this, _| {
        let list = this.shell.indicators.nearby.handle();
        (list.bounds().center(), list.max_offset().y)
    });
    pan(cx, at, 60.);
    assert_eq!(scrolled(&view, cx), (px(0.), sheet), "past the top");
    pan(cx, at, -f32::from(end));
    pan(cx, at, -60.);
    assert_eq!(scrolled(&view, cx), (end, sheet), "past the bottom");
}

/// A list that shows all its devices has nothing to scroll: a swipe that
/// starts on it still moves the sheet.
#[gpui::test]
fn issue_1157_a_swipe_over_two_devices_scrolls_the_sheet(cx: &mut TestAppContext) {
    let (_fake, view, cx) = scrolling(cx, 2);
    let (_, sheet) = scrolled(&view, cx);
    let at = view.read_with(cx, |this, _| {
        let list = this.shell.indicators.nearby.handle();
        assert_eq!(list.max_offset().y, px(0.));
        list.bounds().center()
    });
    let step = if sheet >= px(20.) { 20. } else { -20. };
    pan(cx, at, step);
    assert_eq!(scrolled(&view, cx), (px(0.), sheet - px(step)));
}

/// Names and addresses are cut only when the row has no room for both, and
/// then the address, which says which computer it is, goes last.
#[gpui::test]
fn issue_493_a_nearby_name_uses_the_rows_free_room(cx: &mut TestAppContext) {
    let (fake, _, cx) = open(cx);
    let long = "n".repeat(30);
    let longest = "o".repeat(200);
    fake.snapshots
        .send((
            Status::Finished,
            vec![
                device(&long, "mini.local"),
                device("z", "studio.local"),
                device(&longest, "workshop-computer.local:2222"),
            ],
        ))
        .unwrap_or_else(|error| panic!("{error}"));
    pump(cx, |cx| cx.debug_bounds("nearby-device-2").is_some());
    let full = |cx: &mut VisualTestContext, text: &str| {
        cx.update(|window, _| px(text_width(text, weight::REGULAR, window)))
    };
    let mut width = |selector: &'static str| {
        cx.debug_bounds(selector)
            .map(|bounds| bounds.size.width)
            .unwrap_or_else(|| panic!("{selector}"))
    };
    let names = ["nearby-name-0", "nearby-name-1", "nearby-name-2"].map(&mut width);
    let addresses = ["nearby-address-0", "nearby-address-1", "nearby-address-2"].map(width);
    assert!(
        full(cx, &long) > px(NAME_ROOM),
        "a name today's cap would cut"
    );
    assert_eq!(names[0], full(cx, &long));
    assert_eq!(names[2], full(cx, "z"));
    assert!(names[1] >= px(NAME_ROOM) && names[1] < full(cx, &longest));
    for (shown, address) in
        addresses
            .into_iter()
            .zip(["mini.local", "studio.local", "workshop-computer.local:2222"])
    {
        assert!(shown >= full(cx, address), "{address} is cut to {shown:?}");
    }
}

fn row(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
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
