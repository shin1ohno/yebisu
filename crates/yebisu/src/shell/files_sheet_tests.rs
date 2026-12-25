//! The files sheet over a connected terminal, its host this machine
//! (`host_files::test_support`) or a recorded answer.
use super::*;
use crate::{host_files::test_support::Host, mock_peer};
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, size};
use image::{ExtendedColorType, ImageEncoder as _, codecs::png::PngEncoder};
use std::{
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};

/// A connected terminal whose host runs scripts as `run` does.
fn terminal(cx: &mut TestAppContext, run: Run) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let (client, _wire) = mock_peer::connect_links().unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.shell.files_sheet.run = Some(run);
        this.select_host("sandbox");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    wait(&view, cx, "a connection", |this, cx| {
        this.poll_terminal(cx);
        this.terminal.live.connected
    });
    (view, cx)
}

fn wait(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    mut done: impl FnMut(&mut Smoke, &mut Context<Smoke>) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !view.update(cx, |this, cx| done(this, cx)) {
        assert!(Instant::now() < deadline, "{what} did not come");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(2));
    }
    cx.run_until_parked();
}

fn open(view: &Entity<Smoke>, cx: &mut VisualTestContext, ask: Ask) {
    let opened =
        cx.update(|window, cx| view.update(cx, |this, cx| this.open_files_sheet(ask, window, cx)));
    assert!(opened, "the sheet did not open");
    answered(view, cx);
}

/// Polls until the question that runs is answered.
fn answered(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    wait(view, cx, "an answer", |this, cx| {
        this.poll_files_sheet(cx);
        let sheet = this.shell.files_sheet.sheet.as_ref();
        sheet.is_some_and(|sheet| !sheet.reader.waiting())
    });
}

fn press(cx: &mut VisualTestContext, selector: &'static str) {
    cx.run_until_parked();
    let Some(bounds) = cx.debug_bounds(selector) else {
        panic!("{selector} not drawn")
    };
    let at = bounds.center();
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
}

#[gpui::test]
fn a_documents_link_shows_its_address_before_it_opens(cx: &mut TestAppContext) {
    let host = Host::new("link");
    host.write("a.md", "[docs](https://a.test/long?x=1)\n");
    let (view, cx) = terminal(cx, host.runner());
    open(&view, cx, Ask::File(host.path("a.md")));
    assert!(cx.debug_bounds("files-link").is_none());
    view.update(cx, |this, cx| {
        this.files_link("https://a.test/long?x=1", cx)
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("files-link").is_some());
    assert_eq!(cx.opened_url(), None, "opened without a confirmation");
    press(cx, "files-link-open");
    assert_eq!(cx.opened_url().as_deref(), Some("https://a.test/long?x=1"));
    assert!(cx.debug_bounds("files-link").is_none());
    // Anything else is no link, whoever asks.
    view.update(cx, |this, cx| this.files_link("file:///etc/passwd", cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("files-link").is_none());
}

#[gpui::test]
fn a_reconnect_refuses_the_old_answer_and_refresh_reads_anew(cx: &mut TestAppContext) {
    let host = Host::new("reconnect");
    host.write("a.txt", "one\n");
    let (view, cx) = terminal(cx, host.runner());
    open(&view, cx, Ask::File(host.path("a.txt")));
    let error = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| {
            let sheet = this.shell.files_sheet.sheet.as_ref();
            sheet.and_then(|sheet| sheet.pages.last()?.error.clone())
        })
    };
    view.update(cx, |this, cx| {
        this.files_refresh(cx);
        this.terminal.link.generation += 1;
        this.poll_files_sheet(cx);
    });
    assert_eq!(error(&view, cx), Some(Error::Changed));
    view.update(cx, |this, cx| this.files_refresh(cx));
    answered(&view, cx);
    assert_eq!(error(&view, cx), None);
}

#[gpui::test]
fn the_sheet_opens_only_over_a_connection_and_no_other_sheet(cx: &mut TestAppContext) {
    let host = Host::new("gate");
    let (view, cx) = terminal(cx, host.runner());
    let ask = Ask::File(host.path("a.txt"));
    for block in [
        |this: &mut Smoke| this.terminal.live.connected = false,
        |this: &mut Smoke| {
            this.terminal.live.connected = true;
            this.settings_modal = true;
        },
    ] {
        let opened = cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                block(this);
                this.open_files_sheet(ask.clone(), window, cx)
            })
        });
        assert!(!opened);
    }
    // The demo's host is no computer.
    view.update(cx, |this, _| {
        this.terminal.live.connected = true;
        let not_saved = Err("This host is not saved".into());
        assert_eq!(this.focused_folder(), not_saved);
        this.setup.hosts.push("sandbox".into());
        assert!(this.focused_folder().is_ok());
        this.terminal.reconnect.target = yebisu_parity::demo::HOST.into();
        assert_eq!(this.focused_folder(), Err("The demo has no files".into()));
    });
}

#[gpui::test]
fn issue_91_a_picture_is_drawn_and_its_texture_goes_with_the_sheet(cx: &mut TestAppContext) {
    let host = Host::new("picture");
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&[9; 4 * 64 * 32], 64, 32, ExtendedColorType::Rgba8)
        .unwrap_or_else(|e| panic!("{e}"));
    host.write("shot.md", png);
    let (view, cx) = terminal(cx, host.runner());
    open(&view, cx, Ask::File(host.path("shot.md")));
    assert!(cx.debug_bounds("files-picture").is_some());
    let texture = view.update(cx, |this, _| {
        let sheet = this.shell.files_sheet.sheet.as_ref();
        sheet.and_then(|sheet| sheet.pages.last()?.texture())
    });
    let texture = texture.unwrap_or_else(|| panic!("no texture"));
    assert!(cx.update(|window, _| window.has_image_atlas_entry(&texture)));
    press(cx, "files-close");
    assert!(cx.debug_bounds("files-picture").is_none());
    assert!(
        !cx.update(|window, _| window.has_image_atlas_entry(&texture)),
        "leaked"
    );
}

/// The rows the open folder shows.
fn rows(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<String> {
    view.update(cx, |this, _| {
        let sheet = this.shell.files_sheet.sheet.as_ref();
        match sheet.and_then(|sheet| Some(&sheet.pages.last()?.content)) {
            Some(Content::Folder(listing)) => listing
                .entries
                .iter()
                .map(|entry| entry.shown.clone())
                .collect(),
            other => panic!("no folder: {other:?}"),
        }
    })
}

/// The fault of #73: a build writes under an ignored folder. Nothing written
/// causes a read, however long the folder is open; Refresh asks once, and
/// shows the new file but not the ignored ones.
#[gpui::test]
fn issue_73_a_build_neither_rescans_nor_fills_an_open_folder(cx: &mut TestAppContext) {
    let host = Host::new("build");
    host.git("", &["init", "-q"]);
    host.write(".gitignore", "build/\n");
    host.write("src/a.rs", "x");
    let reads = Arc::new(AtomicUsize::new(0));
    let (count, inner) = (reads.clone(), host.runner());
    let run: Run = Arc::new(move |host, script, bounds, cancelled| {
        count.fetch_add(1, Ordering::SeqCst);
        inner(host, script, bounds, cancelled)
    });
    let (view, cx) = terminal(cx, run);
    open(&view, cx, Ask::Folder(host.path("")));
    let before = rows(&view, cx);
    assert_eq!(before, ["src", ".gitignore"]);
    host.write("src.txt", "x");
    for index in 0..100 {
        host.write(&format!("build/{index}.o"), "x");
        cx.executor().advance_clock(Duration::from_secs(60));
        view.update(cx, |this, cx| this.poll_files_sheet(cx));
    }
    assert_eq!(reads.load(Ordering::SeqCst), 1, "read without a tap");
    assert_eq!(rows(&view, cx), before);
    view.update(cx, |this, cx| {
        for _ in 0..100 {
            this.files_refresh(cx);
        }
    });
    answered(&view, cx);
    assert_eq!(reads.load(Ordering::SeqCst), 2, "one read for all taps");
    assert_eq!(rows(&view, cx), ["src", ".gitignore", "src.txt"]);
}

#[gpui::test]
fn a_tap_opens_a_folder_then_a_file_and_back_returns(cx: &mut TestAppContext) {
    let host = Host::new("walk");
    host.write("docs/plan.md", "# Plan\n");
    let (view, cx) = terminal(cx, host.runner());
    open(&view, cx, Ask::Folder(host.path("")));
    press(cx, "files-row-docs");
    answered(&view, cx);
    assert_eq!(rows(&view, cx), ["plan.md"]);
    press(cx, "files-row-plan.md");
    answered(&view, cx);
    assert!(cx.debug_bounds("files-heading-0").is_some());
    press(cx, "files-back");
    assert_eq!(rows(&view, cx), ["plan.md"]);
    press(cx, "files-row-Enclosing folder");
    answered(&view, cx);
    assert_eq!(rows(&view, cx), ["docs"]);
    cx.simulate_keystrokes("escape escape");
    assert_eq!(rows(&view, cx), ["docs"]);
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("files-sheet").is_none());
}

/// Lines of a file are copied with the pointer, with a tap and with
/// Command-C, tabs and all; the line the path named is marked and in view.
#[gpui::test]
fn a_line_is_selected_and_copied_as_the_file_has_it(cx: &mut TestAppContext) {
    let host = Host::new("copy");
    let text = "fn a() {}\n\tlet x = 1;\n".to_owned() + &"more\n".repeat(200) + "last";
    host.write("a.rs", text);
    let (view, cx) = terminal(cx, host.runner());
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            let ask = Ask::File(host.path("a.rs"));
            assert!(this.open_files_at(ask, Some(203), window, cx));
        });
    });
    answered(&view, cx);
    assert!(cx.debug_bounds("files-line-202").is_some(), "not in view");
    assert!(cx.debug_bounds("files-line-0").is_none());
    view.update(cx, |this, cx| {
        let sheet = this.shell.files_sheet.sheet.as_mut();
        let page = sheet.and_then(|sheet| sheet.pages.last_mut());
        let page = page.unwrap_or_else(|| panic!("no page"));
        page.lines.scroll_to_item_strict(0, ScrollStrategy::Top);
        cx.notify();
    });
    cx.run_until_parked();
    let clipboard = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
    };
    press(cx, "files-text-1");
    press(cx, "files-copy");
    assert_eq!(clipboard(cx).as_deref(), Some("\tlet x = 1;"));
    assert!(
        cx.debug_bounds("files-copy").is_none(),
        "the selection ended"
    );
    press(cx, "files-text-0");
    press(cx, "files-text-1");
    cx.simulate_keystrokes("cmd-c");
    assert_eq!(clipboard(cx).as_deref(), Some("fn a() {}\n\tlet x = 1;"));
    // The pointer selects from the middle of the line to past its end.
    let Some(line) = cx.debug_bounds("files-text-1") else {
        panic!("no line")
    };
    let glyph = line.size.width / 14.;
    let start = gpui::point(line.left() + glyph * 8.1, line.center().y);
    let end = gpui::point(line.right() + px(90.), line.center().y);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    press(cx, "files-copy");
    assert_eq!(clipboard(cx).as_deref(), Some("x = 1;"));
}

fn pages(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |this, _| {
        let sheet = this.shell.files_sheet.sheet.as_ref();
        sheet.map_or(0, |sheet| sheet.pages.len())
    })
}

/// Back from a picture frees its texture; the sheet stays open.
#[gpui::test]
fn issue_91_back_from_a_picture_frees_its_texture(cx: &mut TestAppContext) {
    let host = Host::new("back");
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&[7; 8 * 8 * 4], 8, 8, ExtendedColorType::Rgba8)
        .unwrap_or_else(|e| panic!("{e}"));
    host.write("shot.png", &png);
    let (view, cx) = terminal(cx, host.runner());
    open(&view, cx, Ask::Folder(host.path("")));
    press(cx, "files-row-shot.png");
    answered(&view, cx);
    let texture = view.read_with(cx, |this, _| {
        let sheet = this.shell.files_sheet.sheet.as_ref();
        sheet.and_then(|sheet| sheet.pages.last()?.texture())
    });
    let texture = texture.unwrap_or_else(|| panic!("no picture"));
    assert!(cx.update(|window, _| window.has_image_atlas_entry(&texture)));
    press(cx, "files-back");
    cx.run_until_parked();
    assert_eq!(pages(&view, cx), 1);
    assert!(!cx.update(|window, _| window.has_image_atlas_entry(&texture)));
}

/// A folder left before its names came is asked again on the way back, and
/// Escape there never reaches the terminal.
#[gpui::test]
fn back_to_a_page_that_never_came_reads_it(cx: &mut TestAppContext) {
    let host = Host::new("unread");
    host.write("a/b.txt", "x");
    let (view, cx) = terminal(cx, host.runner());
    open(&view, cx, Ask::Folder(host.path("a")));
    view.update(cx, |this, cx| {
        // Two quick taps: the first folder's answer is never taken.
        this.files_push(Ask::Folder(host.path("")), cx);
        this.files_push(Ask::File(host.path("a/b.txt")), cx);
    });
    answered(&view, cx);
    cx.simulate_keystrokes("escape");
    let consumed = view.read_with(cx, |this, _| this.actions.consumed.contains("escape"));
    assert!(consumed, "its release goes to the terminal");
    answered(&view, cx);
    assert_eq!(rows(&view, cx), ["a"]);
}

/// What is no file or folder cannot be opened, and a full folder says so.
#[gpui::test]
fn a_dangling_link_opens_nothing_and_a_cut_list_says_so(cx: &mut TestAppContext) {
    let host = Host::new("other");
    std::os::unix::fs::symlink("nowhere", host.0.join("0-dangling"))
        .unwrap_or_else(|e| panic!("{e}"));
    let (view, cx) = terminal(cx, host.runner());
    open(&view, cx, Ask::Folder(host.path("")));
    assert!(cx.debug_bounds("files-about").is_none());
    press(cx, "files-row-0-dangling");
    assert_eq!(pages(&view, cx), 1, "opened");
    for index in 0..host_files::script::MAX_NAMES + 1 {
        host.write(&format!("f{index}"), "");
    }
    press(cx, "files-refresh");
    answered(&view, cx);
    assert!(cx.debug_bounds("files-about").is_some(), "cut in silence");
}

/// Any number of folders walked through keeps the pages bounded.
#[gpui::test]
fn the_pages_behind_the_sheet_are_bounded(cx: &mut TestAppContext) {
    let host = Host::new("pages");
    let (view, cx) = terminal(cx, host.runner());
    open(&view, cx, Ask::Folder(host.path("")));
    view.update(cx, |this, cx| {
        for _ in 0..MAX_PAGES * 2 {
            this.files_push(Ask::Folder(host.path("")), cx);
        }
    });
    assert_eq!(pages(&view, cx), MAX_PAGES);
}
