//! A path in a pane shows the file it names (parity #958, #452, #228).
use super::{
    copy::core_text,
    core_open,
    tap::{command, press},
    touch::{card, hold, lift, pane_context_mut, tap_button},
};
use crate::{
    app::Smoke,
    host_files::{Error, reader::Output, script::START},
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use image::{ExtendedColorType, ImageEncoder as _, codecs::png::PngEncoder};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

type Asked = Arc<Mutex<Vec<(String, String)>>>;

/// What is asked of a host, and 400 numbered lines as its answer.
fn reader(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Asked {
    let asked = Asked::default();
    let seen = asked.clone();
    view.update(cx, |this, _| {
        let host = this.terminal.reconnect.target.clone();
        this.setup.hosts.push(host);
        this.shell.files_sheet.run = Some(Arc::new(move |host, script, _, _| {
            // The first line of a script names the path.
            let path = script.lines().next().unwrap_or_default();
            let path = path.trim_start_matches("p='").trim_end_matches('\'');
            if let Ok(mut seen) = seen.lock() {
                seen.push((host.to_owned(), path.to_owned()));
            }
            let answer = |bytes: &[u8]| {
                Ok(Output {
                    code: Some(0),
                    bytes: [b"motd\n", START, bytes].concat(),
                })
            };
            if path.ends_with(".md") {
                return answer(
                    b"# Plan\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```mermaid\ngraph TD;\n```\n",
                );
            }
            if path.ends_with(".png") {
                let mut png = Vec::new();
                PngEncoder::new(&mut png)
                    .write_image(&[9; 2 * 2 * 4], 2, 2, ExtendedColorType::Rgba8)
                    .unwrap_or_else(|e| panic!("{e}"));
                return answer(&png);
            }
            // Line 300 is far wider than the sheet.
            let wide = |n| {
                if n == 300 {
                    "wide ".repeat(300)
                } else {
                    String::new()
                }
            };
            let text = (1..=400).map(|n| format!("hello {n}{}\n", wide(n)));
            answer(text.collect::<String>().as_bytes())
        }));
    });
    asked
}

fn asked(asked: &Asked) -> Vec<(String, String)> {
    asked.lock().map(|asked| asked.clone()).unwrap_or_default()
}

fn wait_read(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Result<Vec<String>, Error> {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let read = view.update(cx, |this, cx| {
            this.poll_files_sheet(cx);
            cx.notify();
            this.files_sheet_lines()
        });
        cx.run_until_parked();
        if let Some(read) = read {
            return read;
        }
        assert!(Instant::now() < until, "nothing was read");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn listed() -> serde_json::Value {
    serde_json::json!([{"address": "t1", "cwd": "/home/u", "state": "live",
        "foreground": {"pid": 7, "cwd": "/home/u/proj"}}])
}

#[gpui::test]
fn issue_452_a_command_press_on_a_path_shows_the_file_at_its_line(cx: &mut TestAppContext) {
    let (view, cx, wire, (x, y)) = core_text(cx, "at ./src/main.rs:300, and", listed());
    let asks = reader(&view, cx);
    let at = core_open::at(&view, cx, (x + 6, y));
    press(cx, at, command());
    let lines = wait_read(&view, cx);
    let host = view.read_with(cx, |this, _| this.terminal.reconnect.target.clone());
    assert_eq!(asked(&asks), [(host, "/home/u/proj/src/main.rs".into())]);
    assert_eq!(lines.map(|lines| lines.len()), Ok(400));
    let marked = cx.debug_bounds("files-line-marked");
    assert!(marked.is_some(), "line 300 is not marked and in view");
    assert_eq!(cx.opened_url(), None);
    // The keys are the sheet's: Down scrolls, Escape closes it.
    cx.simulate_keystrokes("a down escape");
    cx.run_until_parked();
    assert!(!view.read_with(cx, |this, _| this.files_sheet_open()));
    assert_eq!(
        core_open::sent(&view, cx, &wire),
        [],
        "the terminal got input"
    );
}

#[gpui::test]
fn issue_958_touch_and_hold_a_path_then_show_file(cx: &mut TestAppContext) {
    let (view, cx, wire, (x, y)) = core_text(cx, "see /home/u/.bashrc now", listed());
    let asks = reader(&view, cx);
    let at = core_open::at(&view, cx, (x + 6, y));
    hold(cx, at);
    lift(cx, at);
    assert!(card(&view, cx).is_some());
    assert_eq!(asked(&asks), [], "read before the tap on Show File");
    tap_button(cx, "url-card-file");
    assert!(wait_read(&view, cx).is_ok());
    assert_eq!(asked(&asks).len(), 1);
    assert_eq!(asked(&asks)[0].1, "/home/u/.bashrc");
    assert!(card(&view, cx).is_none());
    tap_button(cx, "files-close");
    assert!(!view.read_with(cx, |this, _| this.files_sheet_open()));
    assert_eq!(core_open::sent(&view, cx, &wire), []);
}

/// A label that is not the path: the press names the path and asks first.
#[gpui::test]
fn issue_958_a_labelled_file_link_names_the_file_first(cx: &mut TestAppContext) {
    let (view, cx, _wire) = super::touch::connected(cx);
    let asks = reader(&view, cx);
    let at = super::tap::target(&view, cx, "osc8");
    super::gates::edit_surface(&view, cx, |surface| {
        let links = surface.frame.hyperlinks.iter_mut();
        let mut links = links.filter(|link| *link == crate::terminal_links::qa::OSC8);
        let link = links.next().unwrap_or_else(|| panic!("fixture hyperlink"));
        *link = "file:///home/u/AGENTS.md".into();
    });
    press(cx, at, command());
    let shown = card(&view, cx).unwrap_or_else(|| panic!("no card"));
    assert_eq!(shown.shown_target(), Some("/home/u/AGENTS.md"));
    assert!(shown.label.is_some(), "the text drawn is not named");
    assert_eq!(asked(&asks), [], "read before the person saw the path");
    tap_button(cx, "url-card-file");
    assert!(wait_read(&view, cx).is_ok());
    assert_eq!(asked(&asks)[0].1, "/home/u/AGENTS.md");
}

/// A path yebisu cannot place on the host is not guessed at.
#[gpui::test]
fn issue_228_a_path_without_a_known_folder_is_not_read(cx: &mut TestAppContext) {
    let nothing = serde_json::json!([{"address": "t1", "state": "live"}]);
    let (view, cx, _wire, (x, y)) = core_text(cx, "at src/main.rs:12, and", nothing);
    let asks = reader(&view, cx);
    let at = core_open::at(&view, cx, (x + 5, y));
    press(cx, at, command());
    view.read_with(cx, |this, _| {
        assert!(!this.files_sheet_open());
        let status = this.terminal_status();
        assert!(status.contains("whose folder is not known"), "{status}");
    });
    // Nor is a Windows path one of this host.
    hold(cx, at);
    let mut windows = card(&view, cx).unwrap_or_else(|| panic!("no card"));
    windows.path = Some(r"C:\a.txt".into());
    let why = windows.file_problem();
    assert!(why.is_some_and(|why| why.contains("Windows")), "{why:?}");
    assert_eq!(asked(&asks), []);
}

/// `box/t7` runs on a machine the Herdr core added: its files are not here.
/// Nor is anything asked of a host that is not saved.
#[gpui::test]
fn issue_958_only_the_panes_own_saved_host_is_read(cx: &mut TestAppContext) {
    let (view, cx, _wire, (x, y)) = core_text(cx, "see /home/u/.bashrc now", listed());
    let _asks = reader(&view, cx);
    let at = core_open::at(&view, cx, (x + 6, y));
    hold(cx, at);
    let mut card = card(&view, cx).unwrap_or_else(|| panic!("no card"));
    assert!(!card.ready_file(), "before the finger lifts");
    view.update(cx, |this, _| {
        assert!(this.host_file(&card).is_ok());
        let hosts = std::mem::take(&mut this.setup.hosts);
        assert!(this.host_file(&card).is_err(), "not saved");
        this.setup.hosts = hosts;
        if let Some((pane, ..)) = &mut pane_context_mut(&mut card).pane {
            *pane = "box/t7".into();
        }
        assert!(this.host_file(&card).is_err(), "another machine");
    });
}

/// `ls --hyperlink` after `ssh` in the pane names the machine it ran on.
#[gpui::test]
fn issue_958_a_link_to_another_machine_says_so_first(cx: &mut TestAppContext) {
    let (view, cx, _wire) = super::touch::connected(cx);
    let asks = reader(&view, cx);
    let at = super::tap::target(&view, cx, "osc8");
    super::gates::edit_surface(&view, cx, |surface| {
        for link in &mut surface.frame.hyperlinks {
            if *link == crate::terminal_links::qa::OSC8 {
                *link = "file://otherbox/etc/hosts".into();
            }
        }
    });
    press(cx, at, command());
    let shown = card(&view, cx).unwrap_or_else(|| panic!("no card"));
    assert_eq!(shown.machine.as_deref(), Some("otherbox"));
    assert!(cx.debug_bounds("url-card-machine").is_some());
    assert_eq!(asked(&asks), []);
    use crate::terminal_links::file::other_machine_named as other;
    for same in [
        "file:///a",
        "file://localhost/a",
        "file://LocalHost/a",
        "file://localhost:22/a",
        "file://devbox/a",
        "file://DevBox.lan/a",
    ] {
        assert_eq!(other(same, "me@devbox.example:22"), None, "{same}");
    }
    // Two addresses of one network are two machines.
    for (link, host, same) in [
        ("file://10.0.0.6/a", "me@10.0.0.5:22", false),
        ("file://10.0.0.5/a", "me@10.0.0.5:22", true),
        ("file://[fe80::2]/a", "me@[fe80::1]:22", false),
        ("file://[fe80::1]/a", "fe80::1", true),
    ] {
        assert_eq!(other(link, host).is_none(), same, "{link} {host}");
    }
}

/// The address stands in the pane as it is: the card still comes first. One
/// whose end is not certain says that, not that its characters are hidden.
#[gpui::test]
fn issue_958_a_plain_address_of_another_machine_asks_first(cx: &mut TestAppContext) {
    let text = "see file://otherbox/etc/hosts now";
    let (view, cx, _wire, (x, y)) = core_text(cx, text, listed());
    let asks = reader(&view, cx);
    let at = core_open::at(&view, cx, (x + 6, y));
    press(cx, at, command());
    let Some(mut shown) = card(&view, cx) else {
        panic!("no card")
    };
    assert_eq!(shown.label, None);
    assert_eq!(shown.machine.as_deref(), Some("otherbox"));
    assert_eq!(asked(&asks), []);
    tap_button(cx, "url-card-file");
    assert!(wait_read(&view, cx).is_ok());
    assert_eq!(asked(&asks).len(), 1);
    shown.path = None;
    let shows = shown.file_problem();
    assert!(shows.is_some_and(|why| why.contains("do not show")));
    if let Some(link) = &mut pane_context_mut(&mut shown).link {
        link.unproven = true;
    }
    let uncertain = shown.file_problem();
    assert!(uncertain.is_some_and(|why| why.contains("not certain")));
}

/// A card whose screen changed reads nothing.
#[gpui::test]
fn issue_958_a_card_of_an_older_screen_reads_nothing(cx: &mut TestAppContext) {
    let (view, cx, _wire, (x, y)) = core_text(cx, "see /home/u/.bashrc now", listed());
    let asks = reader(&view, cx);
    let at = core_open::at(&view, cx, (x + 6, y));
    hold(cx, at);
    lift(cx, at);
    let token = card(&view, cx).map_or(0, |card| card.token);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.board.selection += 1;
            this.url_card_file(token, window, cx);
            assert!(!this.files_sheet_open());
        });
    });
    assert_eq!(asked(&asks), []);
}

/// The sheet holds the keys: arrows scroll, a wide line scrolls sideways,
/// Settings over it gives them back, and the terminal has them after it.
#[gpui::test]
fn issue_452_the_sheet_scrolls_and_gives_the_keys_back(cx: &mut TestAppContext) {
    let (view, cx, _wire) = super::touch::connected(cx);
    let _asks = reader(&view, cx);
    let at = super::tap::target(&view, cx, "path");
    press(cx, at, command());
    assert!(wait_read(&view, cx).is_ok());
    cx.simulate_keystrokes("end");
    cx.run_until_parked();
    assert!(cx.debug_bounds("files-line-399").is_some(), "End");
    cx.simulate_keystrokes("home");
    cx.run_until_parked();
    let first = |cx: &mut VisualTestContext| cx.debug_bounds("files-line-0").map(|b| b.origin);
    let before = first(cx).unwrap_or_else(|| panic!("no line 1"));
    let delta = gpui::ScrollDelta::Pixels(gpui::point(gpui::px(-200.), gpui::px(0.)));
    let over = before + gpui::point(gpui::px(80.), gpui::px(30.));
    cx.simulate_mouse_move(over, None, gpui::Modifiers::none());
    cx.simulate_event(gpui::ScrollEvent {
        position: over,
        delta,
        modifiers: gpui::Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Touch,
    });
    cx.run_until_parked();
    let after = first(cx).unwrap_or_else(|| panic!("no line 1"));
    assert_eq!((after.x - before.x, after.y), (gpui::px(-200.), before.y));
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    assert!(first(cx).is_none_or(|line| line.y < before.y), "Down");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.begin_settings_modal(window, cx);
            this.end_settings_modal(window, cx);
        });
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!view.read_with(cx, |this, _| this.files_sheet_open()));
    press(cx, at, command());
    assert!(wait_read(&view, cx).is_ok());
    let back = cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            // The picture under the sheet fits the pane, so it takes keys.
            this.terminal.size = None;
            this.close_files_sheet(window, cx);
            this.terminal_focus.is_focused(window)
        })
    });
    assert!(back, "the terminal has no keys");
}

/// Polls until `selector` is painted.
fn wait_drawn(view: &Entity<Smoke>, cx: &mut VisualTestContext, selector: &'static str) {
    let until = Instant::now() + Duration::from_secs(10);
    while cx.debug_bounds(selector).is_none() {
        assert!(Instant::now() < until, "{selector} is not drawn");
        view.update(cx, |this, cx| {
            this.poll_files_sheet(cx);
            cx.notify();
        });
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A Markdown path opens formatted, or as its source where the path names a
/// line; both views are one tap apart.
#[gpui::test]
fn issue_1577_a_markdown_path_opens_formatted_or_at_its_line(cx: &mut TestAppContext) {
    let text = "see docs/plan.md and docs/plan.md:3 now";
    let (view, cx, wire, (x, y)) = core_text(cx, text, listed());
    let asks = reader(&view, cx);
    let at = core_open::at(&view, cx, (x + 6, y));
    press(cx, at, command());
    wait_drawn(&view, cx, "files-heading-0");
    assert_eq!(asked(&asks).len(), 1, "read once");
    assert_eq!(asked(&asks)[0].1, "/home/u/proj/docs/plan.md");
    tap_button(cx, "files-source");
    assert!(cx.debug_bounds("files-lines").is_some());
    assert!(cx.debug_bounds("files-heading-0").is_none());
    cx.simulate_keystrokes("x escape");
    let at = core_open::at(&view, cx, (x + 25, y));
    press(cx, at, command());
    wait_drawn(&view, cx, "files-lines");
    tap_button(cx, "files-formatted");
    assert!(cx.debug_bounds("files-heading-0").is_some());
    tap_button(cx, "files-close");
    assert_eq!(cx.opened_url(), None);
    assert_eq!(core_open::sent(&view, cx, &wire), []);
}

/// What an agent draws as `[Image #1]` with a link to the picture.
#[gpui::test]
fn issue_365_a_link_to_a_picture_shows_it(cx: &mut TestAppContext) {
    let (view, cx, _wire) = super::touch::connected(cx);
    let asks = reader(&view, cx);
    let at = super::tap::target(&view, cx, "osc8");
    super::gates::edit_surface(&view, cx, |surface| {
        for link in &mut surface.frame.hyperlinks {
            if *link == crate::terminal_links::qa::OSC8 {
                *link = "file:///tmp/shot.png".into();
            }
        }
    });
    hold(cx, at);
    lift(cx, at);
    assert_eq!(asked(&asks), [], "read before the tap");
    tap_button(cx, "url-card-file");
    wait_drawn(&view, cx, "files-picture");
    assert_eq!(asked(&asks).len(), 1);
    assert_eq!(asked(&asks)[0].1, "/tmp/shot.png");
    assert_eq!(cx.opened_url(), None);
}

/// A pane that shows another terminal (`hc attach`) has that one's files.
#[gpui::test]
fn issue_958_a_viewer_has_the_files_of_the_terminal_it_shows(cx: &mut TestAppContext) {
    let viewer = |shows: &str| {
        serde_json::json!([
            {"address": "t1", "state": "live", "argv": ["hc", "attach", shows],
             "foreground": {"pid": 7, "cwd": "/viewer", "argv": ["hc", "attach", shows]}},
            {"address": "t2", "state": "live", "foreground": {"pid": 8, "cwd": "/shown"}},
            {"address": "box/t9", "state": "live", "foreground": {"pid": 9, "cwd": "/there"}},
        ])
    };
    let (view, cx, _wire, _) = core_text(cx, "see a/b.rs now", viewer("t2"));
    let place = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| this.pane_files(Some("t1")))
    };
    assert_eq!(place(&view, cx), Ok(Some("/shown".into())));
    let far: Vec<sheprd_core_client::wire::Terminal> =
        serde_json::from_value(viewer("box/t9")).unwrap_or_else(|e| panic!("{e}"));
    view.update(cx, |this, _| {
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("no core"));
        core.statuses_mailbox().publish_list(&far);
    });
    assert!(place(&view, cx).is_err());
}
