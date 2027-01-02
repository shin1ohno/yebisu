//! Host-shaped production route/owner tests; never instantiate the live key provider.
use crate::{
    app::Smoke,
    settings::{
        SettingsHost,
        key_ops::{Failure, Owner, Provider, State},
    },
};
use gpui::{Entity, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px, size};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
const RAW: &str = "restrict ssh-ed25519 RkFLRV9QVUJMSUNfS0VZX1NFTlRJTkVM herdr-ipad-injected";
struct Injected {
    replaces: AtomicUsize,
    reads: AtomicUsize,
    reject: AtomicBool,
    release: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}
impl Provider for Injected {
    fn injected(&self) -> bool {
        true
    }
    fn supported(&self) -> bool {
        true
    }
    fn read_or_initialize(&self) -> Result<String, Failure> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        if self.reject.load(Ordering::SeqCst) {
            Ok("FAKE_PRIVATE_SENTINEL".into())
        } else {
            Ok(RAW.into())
        }
    }
    fn replace(&self) -> Result<String, Failure> {
        self.replaces.fetch_add(1, Ordering::SeqCst);
        if let Some(wait) = self
            .release
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            wait.recv_timeout(Duration::from_secs(30))
                .map_err(|_| Failure::Worker)?;
        }
        Ok(RAW.into())
    }
}
fn directory(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../target/p11-{name}-{}", std::process::id()))
}

#[gpui::test]
fn p11_production_font_button_persists_real_consumer(cx: &mut TestAppContext) {
    let root = directory("font-button");
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1100.), px(900.)));
    view.update(cx, |this, _| {
        this.settings = Some(SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}")));
        this.settings_fonts = vec!["SauceCodePro Nerd Font Mono".into()];
    });
    let until = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_settings(cx);
        this.settings.as_ref().is_some_and(SettingsHost::ready)
    }) {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(2));
    }
    cx.run_until_parked();
    let open = cx
        .debug_bounds("open-settings")
        .unwrap_or_else(|| panic!("production entry"));
    cx.simulate_click(open.center(), Default::default());
    cx.run_until_parked();
    let panel = cx
        .debug_bounds("settings-panel")
        .unwrap_or_else(|| panic!("production sheet"));
    assert_eq!(panel.size, size(px(1000.), px(760.)));
    let plus = cx
        .debug_bounds("font-plus")
        .unwrap_or_else(|| panic!("font control"));
    cx.simulate_click(plus.center(), Default::default());
    view.update(cx, |this, cx| {
        assert_eq!(this.terminal.font.size, Some(15.));
        this.settings_lifecycle(gpui::AppLifecyclePhase::Background);
        this.poll_settings(cx);
    });
    while !view.update(cx, |this, cx| {
        this.poll_settings(cx);
        this.settings.as_ref().is_some_and(SettingsHost::ready)
    }) {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(2));
    }
    let json: serde_json::Value = serde_json::from_slice(
        &std::fs::read(root.join("yebisu-settings.json")).unwrap_or_else(|e| panic!("{e}")),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(json["terminal_font_size"], 15.);
    let close = cx
        .debug_bounds("settings-close")
        .unwrap_or_else(|| panic!("close"));
    cx.simulate_click(close.center(), Default::default());
    assert!(!view.read_with(cx, |this, _| this.settings_modal));
    std::fs::remove_dir_all(root).unwrap_or_else(|e| panic!("{e}"));
}

#[gpui::test]
fn p11_f01_f03_f07_f18_f24_f25_actual_buttons_single_owner_and_nonsecret_receipts(
    cx: &mut TestAppContext,
) {
    let root = directory("keys-buttons");
    let (release, wait) = std::sync::mpsc::sync_channel(1);
    let fake = Arc::new(Injected {
        replaces: AtomicUsize::new(0),
        reads: AtomicUsize::new(0),
        reject: AtomicBool::new(false),
        release: Mutex::new(Some(wait)),
    });
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1100.), px(900.)));
    let (logs, records) = std::sync::mpsc::sync_channel(256);
    view.update(cx, |this, _| {
        let mut host = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}"));
        host.keys = Owner::new(fake.clone());
        this.settings = Some(host);
        this.select_host("injected-first-host");
        this.settings_fonts = vec!["SauceCodePro Nerd Font Mono".into()];
        this.observation = crate::observation::Observation::injected(logs);
        this.observation
            .record(serde_json::json!({"kind":"p11-positive-control"}));
    });
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.begin_settings_modal(window, cx);
            this.settings_page = crate::settings_pages::Page::DeviceKey;
        })
    });
    cx.run_until_parked();
    let read = cx
        .debug_bounds("settings-key-read")
        .unwrap_or_else(|| panic!("read"));
    cx.simulate_click(read.center(), Default::default());
    until_key_idle(&view, cx);
    cx.run_until_parked();
    let replace = cx
        .debug_bounds("settings-key-replace")
        .unwrap_or_else(|| panic!("replace"));
    cx.simulate_click(replace.center(), Default::default());
    cx.run_until_parked();
    let old_ticket = view.read_with(cx, |this, _| {
        this.key_ticket.unwrap_or_else(|| panic!("ticket"))
    });
    let cancel = cx
        .debug_bounds("settings-key-cancel")
        .unwrap_or_else(|| panic!("cancel"));
    cx.simulate_click(cancel.center(), Default::default());
    view.update(cx, |this, _| this.confirm_device_key(old_ticket, true));
    assert_eq!(fake.replaces.load(Ordering::SeqCst), 0);
    cx.simulate_click(replace.center(), Default::default());
    cx.run_until_parked();
    view.update(cx, |this, _| this.confirm_device_key(old_ticket, true));
    assert_eq!(fake.replaces.load(Ordering::SeqCst), 0);
    let confirm = cx
        .debug_bounds("settings-key-confirm")
        .unwrap_or_else(|| panic!("confirm"));
    cx.simulate_click(confirm.center(), Default::default());
    cx.simulate_click(confirm.center(), Default::default());
    view.update(cx, |this, _| {
        assert!(this.settings.as_ref().and_then(|h| h.keys.line()).is_none());
        this.select_host("injected-other-host");
        assert!(this.settings.as_ref().and_then(|h| h.keys.line()).is_none());
    });
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            assert!(this.settings.as_ref().is_some_and(|h| h.keys.busy()));
            this.end_settings_modal(window, cx);
            this.begin_settings_modal(window, cx);
            assert!(this.settings.as_ref().is_some_and(|h| h.keys.busy()));
            this.read_device_key(cx);
        })
    });
    // Opening Add host and copying must consult the same unresolved owner.
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("clipboard-positive".into()));
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.end_settings_modal(window, cx);
            this.terminal.open = false;
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("key-create").is_none());
    let copy = cx
        .debug_bounds("key-copy")
        .unwrap_or_else(|| panic!("Add host Copy"));
    cx.simulate_click(copy.center(), Default::default());
    assert_eq!(fake.reads.load(Ordering::SeqCst), 1);
    assert_eq!(
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some("clipboard-positive")
    );
    cx.update(|window, cx| view.update(cx, |this, cx| this.begin_settings_modal(window, cx)));
    release.send(()).unwrap_or_else(|e| panic!("{e}"));
    until_key_idle(&view, cx);
    assert_eq!(fake.replaces.load(Ordering::SeqCst), 1);
    view.update(cx, |this, _| {
        assert_eq!(
            this.settings.as_ref().map(|h| h.keys.state),
            Some(State::Unknown)
        );
    });
    cx.run_until_parked();
    fake.reject.store(true, Ordering::SeqCst);
    view.update(cx, |this, cx| this.read_device_key(cx));
    until_key_idle(&view, cx);
    cx.run_until_parked();
    let output = records
        .try_iter()
        .map(|r| r.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(output.contains("p11-positive-control"));
    assert!(!output.contains("RkFLRV9QVUJMSUNfS0VZX1NFTlRJTkVM"));
    assert!(!output.contains("FAKE_PRIVATE_SENTINEL"));
    assert!(!output.contains("key_line"));
    let leaked = format!("{output}FAKE_PRIVATE_SENTINEL");
    assert!(
        leaked.contains("FAKE_PRIVATE_SENTINEL"),
        "negative detector control"
    );
}

#[track_caller]
fn until_key_idle(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let until = Instant::now() + Duration::from_secs(5);
    while view.update(cx, |this, cx| {
        this.poll_settings(cx);
        this.settings.as_ref().is_some_and(|host| host.keys.busy())
    }) {
        assert!(Instant::now() < until, "device key worker did not settle");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn until_ready(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let until = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_settings(cx);
        this.settings.as_ref().is_some_and(SettingsHost::ready)
    }) {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(2));
    }
}
fn press(cx: &mut VisualTestContext, id: &str) {
    // debug_bounds takes a static selector; the radio ids are formatted.
    let id: &'static str = Box::leak(id.to_owned().into_boxed_str());
    let bounds = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing control {id}"));
    cx.simulate_click(bounds.center(), Default::default());
    cx.run_until_parked();
}

fn scroll_input_to_selection(cx: &mut VisualTestContext) {
    scroll_input_at("settings-japanese-candidates-0", cx);
}

/// Scrolls the Input page with the pointer on the row `anchor`.
fn scroll_input_at(anchor: &'static str, cx: &mut VisualTestContext) {
    let anchor = cx
        .debug_bounds(anchor)
        .unwrap_or_else(|| panic!("missing Input scroll anchor"));
    cx.simulate_event(ScrollEvent {
        position: anchor.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-230.))),
        ..ScrollEvent::default()
    });
    cx.run_until_parked();
}

/// Scrolls the page until the row `id`, which is below its end, is well in
/// the panel.
fn scroll_up_to(id: &'static str, cx: &mut VisualTestContext) {
    let bounds = |cx: &mut VisualTestContext, id| {
        cx.debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} is not drawn"))
    };
    for _ in 0..20 {
        let panel = bounds(cx, "settings-panel");
        if bounds(cx, id).bottom() < panel.bottom() - px(200.) {
            return;
        }
        cx.simulate_event(ScrollEvent {
            position: panel.center() + point(panel.size.width / 4., px(0.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-120.))),
            ..ScrollEvent::default()
        });
        cx.run_until_parked();
    }
    panic!("{id} is never reached");
}

#[gpui::test]
fn p11_sheet_smaller_keyboard_toggles_and_retry_press_their_own_fields(cx: &mut TestAppContext) {
    use crate::{settings::Values, settings_pages::choices};
    let root = directory("sheet-controls");
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1100.), px(900.)));
    view.update(cx, |this, _| {
        this.settings = Some(SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}")));
    });
    until_ready(&view, cx);
    press(cx, "open-settings");
    // Larger then Smaller returns to the default size, so Smaller really lowers it.
    press(cx, "font-plus");
    assert_eq!(
        view.read_with(cx, |this, _| this.terminal.font.size),
        Some(15.)
    );
    press(cx, "font-minus");
    assert_eq!(
        view.read_with(cx, |this, _| this.terminal.font.size),
        Some(14.)
    );
    // SH1-157 L1: the toggles moved to the Input and Connection radio rows;
    // Board stays a toggle on Display. Each press flips only its own field.
    press(cx, "settings-page-fonts");
    let before = view.read_with(cx, |this, _| this.settings_values());
    press(cx, "settings-board");
    let after = view.read_with(cx, |this, _| this.settings_values());
    assert_eq!(
        after,
        Values {
            board_hidden: !before.board_hidden,
            ..before.clone()
        },
        "settings-board must flip only its own value"
    );
    for (page, rows) in [
        ("settings-page-input", &choices::INPUT[..]),
        ("settings-page-connection", &choices::CONNECTION[..]),
        ("settings-page-keyboard", &choices::SHORTCUTS[..]),
    ] {
        press(cx, page);
        for &choice in rows {
            if choice == choices::Choice::StartSelection {
                scroll_input_to_selection(cx);
            }
            // The list of keys comes before them.
            if choice == choices::Choice::KeyHints {
                scroll_up_to("settings-key-hints-0", cx);
            }
            // The page's last rows stand below the first scroll's end.
            if choice == choices::Choice::ClipboardReads {
                scroll_input_at("settings-copy-0", cx);
            }
            let before = view.read_with(cx, |this, _| this.settings_values());
            let target = !choice.get(&before);
            let mut expected = before.clone();
            choice.set(&mut expected, target);
            press(
                cx,
                &format!("settings-{}-{}", choice.id(), u8::from(target)),
            );
            let after = view.read_with(cx, |this, _| this.settings_values());
            assert_eq!(after, expected, "{choice:?} must flip only its own value");
            assert_ne!(after, before, "{choice:?} must change a value");
        }
    }
    press(cx, "settings-page-input");
    scroll_input_to_selection(cx);
    // A failed write stays unsaved until Retry save is pressed.
    until_ready(&view, cx);
    let pending = root.join("yebisu-settings.pending");
    std::fs::create_dir(&pending).unwrap_or_else(|e| panic!("{e}"));
    let copy = view.read_with(cx, |this, _| this.settings_values().copy_on_select);
    press(cx, &format!("settings-copy-{}", u8::from(!copy)));
    let until = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_settings(cx);
        this.settings.as_ref().is_some_and(|h| h.error.is_some())
    }) {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(2));
    }
    std::fs::remove_dir(&pending).unwrap_or_else(|e| panic!("{e}"));
    view.update(cx, |this, cx| {
        this.poll_settings(cx);
        assert!(!this.settings.as_ref().is_some_and(SettingsHost::ready));
    });
    press(cx, "settings-retry");
    until_ready(&view, cx);
    assert!(view.read_with(cx, |this, _| {
        this.settings.as_ref().is_some_and(|h| h.error.is_none())
    }));
    std::fs::remove_dir_all(root).unwrap_or_else(|e| panic!("{e}"));
}

#[gpui::test]
fn p11_escape_cancels_a_pending_key_ticket_then_closes_the_sheet(cx: &mut TestAppContext) {
    let root = directory("escape");
    let fake = Arc::new(Injected {
        replaces: AtomicUsize::new(0),
        reads: AtomicUsize::new(0),
        reject: AtomicBool::new(false),
        release: Mutex::new(None),
    });
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1100.), px(900.)));
    // The key preflight must be admitted by a live observation sink, as in production QA.
    let (logs, _records) = std::sync::mpsc::sync_channel(256);
    view.update(cx, |this, _| {
        let mut host = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}"));
        host.keys = Owner::new(fake.clone());
        this.settings = Some(host);
        this.observation = crate::observation::Observation::injected(logs);
    });
    until_ready(&view, cx);
    cx.update(|window, cx| view.update(cx, |this, cx| this.begin_settings_modal(window, cx)));
    view.update(cx, |this, cx| this.read_device_key(cx));
    let until = Instant::now() + Duration::from_secs(5);
    while view.update(cx, |this, cx| {
        this.poll_settings(cx);
        this.settings.as_ref().is_some_and(|h| h.keys.busy())
    }) {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(2));
    }
    view.update(cx, |this, _| {
        this.key_ticket = this
            .settings
            .as_mut()
            .and_then(|host| host.keys.confirmation());
        assert!(this.key_ticket.is_some(), "confirmation must be pending");
    });
    // The key event travels the focused sheet's real handler, not a direct method call.
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    view.read_with(cx, |this, _| {
        assert!(this.settings_modal, "first Escape only cancels the ticket");
        assert!(this.key_ticket.is_none());
        let state = this.settings.as_ref().map(|host| host.keys.state);
        assert_eq!(state, Some(State::Ready));
    });
    cx.simulate_keystrokes("escape");
    assert!(!view.read_with(cx, |this, _| this.settings_modal));
    assert_eq!(fake.replaces.load(Ordering::SeqCst), 0);
    // No edit was made, so the settings directory may never have been created.
    let _ = std::fs::remove_dir_all(root);
}

/// herdr-app #990: copy on selection is a row of Settings: off at first, on
/// and off by its two buttons, and kept in the file.
#[gpui::test]
fn issue_990_copy_on_selection_is_turned_on_and_off_in_settings(cx: &mut TestAppContext) {
    use crate::settings::Values;
    let root = directory("copy-row");
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1100.), px(900.)));
    view.update(cx, |this, _| {
        this.settings = Some(SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}")));
    });
    until_ready(&view, cx);
    press(cx, "open-settings");
    press(cx, "settings-page-input");
    scroll_input_to_selection(cx);
    let first = view.read_with(cx, |this, _| this.settings_values());
    assert!(!first.copy_on_select);
    for on in [true, false] {
        press(cx, &format!("settings-copy-{}", u8::from(on)));
        view.read_with(cx, |this, _| {
            let expected = Values {
                copy_on_select: on,
                ..first.clone()
            };
            assert_eq!(this.settings_values(), expected);
            assert_eq!(this.handoff.copy_on_select, on, "the terminal follows");
        });
        until_ready(&view, cx);
        let saved = std::fs::read(root.join("yebisu-settings.json"));
        let saved = saved.unwrap_or_else(|e| panic!("{e}"));
        let saved: serde_json::Value =
            serde_json::from_slice(&saved).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(saved["copy_on_select"], on);
    }
    std::fs::remove_dir_all(root).unwrap_or_else(|e| panic!("{e}"));
}
