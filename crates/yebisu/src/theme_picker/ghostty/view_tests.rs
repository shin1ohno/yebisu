//! Settings › Theme by finger, on both kinds of host, with the SSH read
//! replaced by an injected one.
use super::{Colours, Error, parse, read::Offer};
use crate::{
    app::Smoke, palette::tests::support::connected, settings::SettingsHost, settings_pages::Page,
    theme::Theme, theme_picker::Palette,
};
use gpui::{Entity, TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, px, size};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

const REPLY: &[u8] =
    b"ghostty-colours 1\nbackground = #102030\nforeground = #c0ffee\ncursor-color = #ff8800\nend\n";

fn root(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!("ghostty-view-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    root
}

fn wait(view: &Entity<Smoke>, cx: &mut VisualTestContext, ready: impl Fn(&Smoke) -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !view.update(cx, |this, cx| {
        this.poll_settings(cx);
        ready(this)
    }) {
        assert!(Instant::now() < until, "settings page did not settle");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(2));
    }
    cx.run_until_parked();
}

fn saved(this: &Smoke) -> bool {
    this.settings.as_ref().is_some_and(SettingsHost::ready)
}

/// Opens the store at `root` and the Theme page.
fn open(view: &Entity<Smoke>, cx: &mut VisualTestContext, root: &Path) {
    view.update(cx, |this, _| {
        this.settings =
            Some(SettingsHost::open(root.to_owned()).unwrap_or_else(|error| panic!("{error}")));
    });
    wait(view, cx, saved);
    show(view, cx);
}

fn show(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.begin_settings_modal(window, cx);
            this.settings_page = Page::Appearance;
            cx.notify();
        })
    });
    cx.run_until_parked();
}

fn tap(cx: &mut VisualTestContext, selector: &'static str) {
    let position = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
        .center();
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        cx.simulate_event(TouchEvent {
            id: TouchId(1),
            phase,
            position,
            predicted_position: None,
            force: None,
        });
    }
    cx.run_until_parked();
}

/// Counts the reads and answers each with `reply`.
fn answer(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    reply: Result<Colours, Error>,
) -> Arc<Mutex<Vec<String>>> {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    view.update(cx, |this, _| {
        this.ghostty_import.reader = Arc::new(move |target, _| {
            log.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(target.to_owned());
            reply.clone()
        });
    });
    asked
}

fn asked(log: &Mutex<Vec<String>>) -> Vec<String> {
    log.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

fn colours() -> Colours {
    parse(REPLY).unwrap_or_else(|error| panic!("{error}"))
}

fn painted(cx: &mut VisualTestContext, colour: u32) -> bool {
    cx.update(|window, cx| {
        window.refresh();
        let _ = window.draw(cx);
        let wanted: gpui::Background = gpui::rgb(colour).into();
        window
            .painted_quads()
            .iter()
            .any(|quad| quad.background == wanted)
    })
}

fn a_tap_reads_draws_and_keeps_the_colours(cx: &mut TestAppContext, core: bool) {
    let root = root(if core { "h2" } else { "h1" });
    let (view, cx, _wire) = connected(cx, core);
    let log = answer(&view, cx, Ok(colours()));
    let target = view.read_with(cx, |this, _| this.terminal.reconnect.target.clone());
    open(&view, cx, &root);
    // Opening the page reads nothing from the host.
    assert!(asked(&log).is_empty());
    assert!(cx.debug_bounds("ghostty").is_none());
    assert!(!painted(cx, 0x102030));

    tap(cx, "ghostty-read");
    wait(&view, cx, |this| {
        this.theme_key() == "ghostty" && saved(this)
    });
    assert_eq!(asked(&log), [target]);
    assert!(painted(cx, 0x102030), "the open terminal is redrawn");
    view.read_with(cx, |this, _| {
        assert_eq!(this.terminal_theme().cursor, 0xff8800);
    });

    // The built-in choices are one tap away, and so is the way back, both
    // without another read.
    tap(cx, "high-contrast");
    view.read_with(cx, |this, _| {
        assert!(this.terminal_theme() == Theme::from_palette(Palette::HighContrast));
    });
    assert!(!painted(cx, 0x102030));
    tap(cx, "ghostty");
    wait(&view, cx, saved);
    assert!(painted(cx, 0x102030));
    assert_eq!(asked(&log).len(), 1);

    // A restart, with no host connected.
    let kept = view.read_with(cx, |this, _| this.settings_values());
    let (again, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    open(&again, cx, &root);
    again.read_with(cx, |this, _| {
        assert_eq!(this.settings_values().host_theme, kept.host_theme);
        assert_eq!(this.terminal_theme().background, 0x102030);
        // The built-in choice underneath stays for an older build.
        assert_eq!(this.local_theme, Palette::HighContrast);
    });
    assert!(cx.debug_bounds("ghostty").is_some());
    let _ = std::fs::remove_dir_all(root);
}

#[gpui::test]
fn herdr1_tap_reads_draws_and_keeps_the_colours(cx: &mut TestAppContext) {
    a_tap_reads_draws_and_keeps_the_colours(cx, false);
}

#[gpui::test]
fn herdr2_tap_reads_draws_and_keeps_the_colours(cx: &mut TestAppContext) {
    a_tap_reads_draws_and_keeps_the_colours(cx, true);
}

#[gpui::test]
fn without_a_host_the_row_says_why_and_reads_nothing(cx: &mut TestAppContext) {
    let root = root("offline");
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let log = answer(&view, cx, Ok(colours()));
    open(&view, cx, &root);
    assert!(cx.debug_bounds("ghostty-note").is_some());
    tap(cx, "ghostty-read");
    wait(&view, cx, saved);
    assert!(asked(&log).is_empty());
    assert!(view.read_with(cx, |this, _| this.host_theme.palette.is_none()));
    let _ = std::fs::remove_dir_all(root);
}

#[gpui::test]
fn a_host_without_ghostty_keeps_the_theme_and_says_so(cx: &mut TestAppContext) {
    let root = root("missing");
    let (view, cx, _wire) = connected(cx, false);
    answer(&view, cx, Err(Error::Missing));
    open(&view, cx, &root);
    assert!(cx.debug_bounds("ghostty-note").is_none());
    tap(cx, "ghostty-read");
    wait(&view, cx, |this| {
        this.ghostty_import
            .failure(&this.terminal.reconnect.target)
            .is_some()
    });
    assert!(cx.debug_bounds("ghostty-note").is_some());
    view.read_with(cx, |this, _| {
        let target = &this.terminal.reconnect.target;
        let name = this.setup.host_name(target);
        assert_eq!(
            this.ghostty_import.failure(target),
            Some(format!("No Ghostty colours found on {name}.").as_str())
        );
        assert_eq!(this.ghostty_import.failure("another"), None);
        assert_eq!(this.theme_key(), "owner-default");
    });
    let _ = std::fs::remove_dir_all(root);
}

/// Taps the row, runs `act` while the answer waits unread, then polls.
fn late(cx: &mut TestAppContext, name: &str, act: impl Fn(&mut Smoke, &mut gpui::Context<Smoke>)) {
    let root = root(name);
    let (view, cx, _wire) = connected(cx, false);
    let log = answer(&view, cx, Ok(colours()));
    open(&view, cx, &root);
    tap(cx, "ghostty-read");
    assert_eq!(asked(&log).len(), 1, "the tap started a read");
    view.update(cx, |this, cx| {
        assert_eq!(this.ghostty_import.offer(&this.terminal), Offer::Reading);
        act(this, cx);
        this.poll_settings(cx);
        assert!(this.host_theme.palette.is_none(), "a stale answer was used");
        assert_ne!(this.theme_key(), "ghostty");
        // The slot is free again.
        assert_ne!(this.ghostty_import.offer(&this.terminal), Offer::Ending);
    });
    let _ = std::fs::remove_dir_all(root);
}

#[gpui::test]
fn an_answer_for_another_host_is_dropped(cx: &mut TestAppContext) {
    late(cx, "other-host", |this, _| {
        this.terminal.reconnect.target = "another".into();
    });
}

#[gpui::test]
fn an_answer_for_an_earlier_connection_is_dropped(cx: &mut TestAppContext) {
    late(cx, "generation", |this, _| {
        this.terminal.link.generation += 1;
    });
}

#[gpui::test]
fn a_built_in_choice_made_while_reading_wins(cx: &mut TestAppContext) {
    late(cx, "choice", |this, cx| {
        this.choose_local_theme(Palette::HighContrast, cx);
    });
}

#[gpui::test]
fn a_built_in_choice_before_the_store_loads_beats_the_stored_palette(cx: &mut TestAppContext) {
    let root = root("before-load");
    let (view, cx, _wire) = connected(cx, false);
    answer(&view, cx, Ok(colours()));
    open(&view, cx, &root);
    tap(cx, "ghostty-read");
    wait(&view, cx, |this| {
        this.theme_key() == "ghostty" && saved(this)
    });
    let (again, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    again.update(cx, |this, cx| {
        this.settings =
            Some(SettingsHost::open(root.clone()).unwrap_or_else(|error| panic!("{error}")));
        this.choose_local_theme(Palette::OwnerDefault, cx);
    });
    wait(&again, cx, saved);
    again.read_with(cx, |this, _| {
        assert_eq!(this.theme_key(), "owner-default");
        assert!(
            this.host_theme.palette.is_some(),
            "one tap from coming back"
        );
    });
    let _ = std::fs::remove_dir_all(root);
}

/// The imported theme and a host's colours are kept side by side: choosing one
/// leaves the other a tap away, and only the one in use is marked.
#[gpui::test]
fn an_imported_theme_and_ghostty_colours_are_both_kept(cx: &mut TestAppContext) {
    let root = root("both");
    let (view, cx, _wire) = connected(cx, false);
    answer(&view, cx, Ok(colours()));
    open(&view, cx, &root);
    tap(cx, "ghostty-read");
    wait(&view, cx, |this| this.theme_key() == "ghostty");
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
        r##"{"name": "Paper", "background": "#fafafa", "foreground": "#101010"}"##.to_owned(),
    ));
    let ground = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| this.terminal_theme().background)
    };
    for (row, other, background) in [
        ("theme-import", "ghostty", 0xfafafa),
        ("ghostty", "imported", 0x102030),
        ("imported", "ghostty", 0xfafafa),
    ] {
        tap(cx, row);
        wait(&view, cx, saved);
        assert_eq!(ground(&view, cx), background, "after {row}");
        assert!(cx.debug_bounds(other).is_some(), "{other} is still offered");
        let marks = ["ghostty-mark", "imported-mark"].map(|mark| cx.debug_bounds(mark).is_some());
        assert_eq!(marks, [background == 0x102030, background == 0xfafafa]);
        assert!(painted(cx, background), "{row} is not drawn at once");
        // The same choice after a restart, with the other still kept.
        let again = cx.update(|_, cx| gpui::AppContext::new(cx, |cx| Smoke::new(cx)));
        again.update(cx, |this, _| {
            let host = SettingsHost::open(root.clone());
            this.settings = Some(host.unwrap_or_else(|error| panic!("{error}")));
        });
        wait(&again, cx, saved);
        assert_eq!(ground(&again, cx), background, "{row} after a restart");
        again.read_with(cx, |this, _| {
            assert!(this.host_theme.palette.is_some() && this.look.imported.is_some());
        });
    }
    let _ = std::fs::remove_dir_all(root);
}

/// The narrowest window that holds a terminal, so also the narrowest zoomed one.
#[gpui::test]
fn a_narrow_page_with_a_long_host_name_keeps_both_rows_in_reach(cx: &mut TestAppContext) {
    let root = root("narrow");
    let (view, cx, _wire) = connected(cx, false);
    cx.simulate_resize(size(px(280.), px(417.)));
    let log = answer(&view, cx, Ok(colours()));
    let target = "a-very-long-host-name-without-any-space.".repeat(4);
    view.update(cx, |this, _| {
        this.setup.hosts.push(target.clone());
        this.terminal.reconnect.target = target.clone();
    });
    open(&view, cx, &root);
    for (row, key) in [
        ("ghostty-read", "ghostty"),
        ("high-contrast", "high-contrast"),
        ("ghostty", "ghostty"),
    ] {
        view.update(cx, |this, cx| {
            let scroll = this.shell.indicators.settings_content.handle();
            scroll.set_offset(gpui::point(px(0.), -scroll.max_offset().y));
            cx.notify();
        });
        cx.run_until_parked();
        let at = cx.debug_bounds(row).unwrap_or_else(|| panic!("{row}"));
        let page = view.read_with(cx, |this, _| {
            this.shell.indicators.settings_content.handle().bounds()
        });
        assert!(
            page.left() <= at.left() && at.right() <= page.right(),
            "{row} {at:?} {page:?}"
        );
        view.update(cx, |this, cx| {
            let scroll = this.shell.indicators.settings_content.handle();
            let y = scroll.offset().y + page.center().y - at.center().y;
            scroll.set_offset(gpui::point(
                px(0.),
                y.min(px(0.)).max(-scroll.max_offset().y),
            ));
            cx.notify();
        });
        cx.run_until_parked();
        tap(cx, row);
        wait(&view, cx, |this| this.theme_key() == key && saved(this));
    }
    assert_eq!(asked(&log), [target]);
    let _ = std::fs::remove_dir_all(root);
}
