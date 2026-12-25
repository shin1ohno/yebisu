//! Copy Link, Copy Path and the pointer's way to the card (parity #1362,
//! #1751, #426), and what a link may not carry.
use super::{
    core_open,
    tap::{command, connected as inactive, finger, press, received, target},
    touch::{activate, card, connected, hold, lift, show, tap_button},
};
use crate::{
    app::Smoke,
    core::{Session, status::PollPlan},
    edit_menu::{Availability, MenuPresenter, MenuToken},
    live::Live,
    shell::single_pane::Mailbox,
    terminal_links::{
        Refusal, Target,
        copy::path,
        plain, qa,
        touch::{CHANGED, Phase, Proof},
    },
};
use gpui::{
    AnyWindowHandle, ClipboardItem, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext,
    VisualTestContext,
};
use sheprd_client::protocol::{CellData, SurfaceRect};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

fn right_click(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
}

#[gpui::test]
fn issue_1362_copy_link_takes_the_address_and_not_the_label(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
    let at = target(&view, cx, "osc8");
    hold(cx, at);
    // Held: the button is there but takes nothing.
    let token = card(&view, cx).map(|card| card.token).unwrap_or_default();
    cx.update(|window, cx| view.update(cx, |this, cx| this.url_card_copy(token, window, cx)));
    assert_eq!(clipboard(cx).as_deref(), Some("sentinel"), "copied held");
    lift(cx, at);
    tap_button(cx, "url-card-copy-link");
    assert_eq!(clipboard(cx).as_deref(), Some(qa::OSC8));
    assert!(card(&view, cx).is_none(), "the card stayed");
    view.update(cx, |this, _| {
        assert_eq!(this.terminal_status(), "Link copied");
    });
    // A second callback of the same button copies nothing more.
    cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
    cx.update(|window, cx| view.update(cx, |this, cx| this.url_card_copy(token, window, cx)));
    assert_eq!(clipboard(cx).as_deref(), Some("sentinel"));
    assert_eq!(cx.opened_url(), None);
    assert_eq!(received(&view, cx, &wire), []);
}

/// A link yebisu does not open can still be taken elsewhere by hand; an
/// address nobody can say the end of cannot.
#[gpui::test]
fn issue_1362_a_refused_link_can_be_copied_when_it_is_whole(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let shown = show(&view, cx, "mailto");
    assert_eq!(shown.shown_target(), Some(qa::MAILTO), "the card names it");
    tap_button(cx, "url-card-copy-link");
    assert_eq!(clipboard(cx).as_deref(), Some(qa::MAILTO));
    view.update(cx, |this, _| {
        if let Ok(mut live) = this.terminal.link.inbox.lock() {
            live.methods.retain(|method| method != "pane.link.resolve");
        }
    });
    cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
    let unproven = show(&view, cx, "wrapped");
    assert_eq!(unproven.proof, Proof::Refused(Refusal::Unproven));
    tap_button(cx, "url-card-copy-link");
    assert_eq!(clipboard(cx).as_deref(), Some("sentinel"));
    assert_eq!(cx.opened_url(), None);
}

/// Counts the edit menus shown.
struct Menus(Arc<AtomicU64>);

impl MenuPresenter for Menus {
    fn publish(&mut self, _: AnyWindowHandle, _: Option<Availability>) {}
    fn present(&mut self, _: AnyWindowHandle, _: Point<Pixels>) -> Option<MenuToken> {
        let token = self.0.fetch_add(1, Ordering::Relaxed) + 1;
        Some(MenuToken::Recorded(token))
    }
    fn dismiss(&mut self, _: AnyWindowHandle, _: MenuToken) {}
    fn revoked(&self, _: AnyWindowHandle, _: MenuToken) -> Option<String> {
        None
    }
}

#[gpui::test]
fn issue_1751_a_secondary_click_on_a_link_offers_open_and_copy(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    let menus = Arc::new(AtomicU64::new(0));
    view.update(cx, |this, _| {
        this.edit_menu.presenter = Box::new(Menus(menus.clone()));
    });
    let at = target(&view, cx, "osc8");
    right_click(cx, at);
    let shown = card(&view, cx).unwrap_or_else(|| panic!("no card"));
    assert_eq!(shown.phase(), Phase::Ready, "Open is not enabled");
    assert_eq!(shown.ready_target(), Some(qa::OSC8));
    assert_eq!(menus.load(Ordering::Relaxed), 0, "the edit menu too");
    assert_eq!(cx.opened_url(), None, "the click opened");
    tap_button(cx, "url-card-copy-link");
    assert_eq!(clipboard(cx).as_deref(), Some(qa::OSC8));
    right_click(cx, at);
    tap_button(cx, "url-card-open");
    assert_eq!(cx.opened_url().as_deref(), Some(qa::OSC8));
    // Off a link: the edit menu, as before.
    let elsewhere = super::touch::outside(&view, cx);
    right_click(cx, elsewhere);
    assert!(card(&view, cx).is_none(), "a card without a link");
    assert_eq!(menus.load(Ordering::Relaxed), 1, "no edit menu");
    assert_eq!(received(&view, cx, &wire), []);
}

/// #314 for a finger: it has no hover, so its Command tap on a labelled link
/// says where it goes before anything opens.
#[gpui::test]
fn issue_314_a_command_tap_on_a_labelled_link_asks_first(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    cx.simulate_modifiers_change(command());
    let at = target(&view, cx, "osc8");
    finger(cx, at);
    assert_eq!(cx.opened_url(), None, "opened a target never shown");
    let shown = card(&view, cx).unwrap_or_else(|| panic!("no card"));
    assert_eq!(shown.shown_target(), Some(qa::OSC8));
    assert_eq!(shown.label.as_deref(), Some(qa::OSC8_TEXT));
    tap_button(cx, "url-card-open");
    assert_eq!(cx.opened_url().as_deref(), Some(qa::OSC8));
    assert_eq!(received(&view, cx, &wire), []);
}

/// A Herdr 2 session that never connects, for what the view reads of one.
pub(super) fn session() -> Session {
    Session::start_with(
        "sandbox".into(),
        1,
        Arc::new(Mutex::new(Live::default())),
        || Err(crate::Error::CoreState),
        None,
        Mailbox::default(),
        PollPlan::default(),
    )
    .unwrap_or_else(|error| panic!("{error}"))
}

/// Shows `text` from the pane's row 5 in a Herdr 2 view whose status poll
/// said `terminals`, and returns the point of its first letters.
pub(super) fn core_text<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    terminals: serde_json::Value,
) -> (
    Entity<Smoke>,
    &'a mut VisualTestContext,
    std::sync::mpsc::Receiver<sheprd_client::protocol::ClientMessage>,
    (u16, u16),
) {
    let (view, cx, wire, _) = core_open::core_view(cx);
    activate(&view, cx);
    let session = session();
    let listed: Vec<sheprd_core_client::wire::Terminal> =
        serde_json::from_value(terminals).unwrap_or_else(|error| panic!("{error}"));
    session.statuses_mailbox().publish_list(&listed);
    let cell = view.update(cx, |this, cx| {
        this.terminal.core = Some(session);
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        let whole = SurfaceRect {
            x: 0,
            y: 0,
            width: surface.frame.width,
            height: surface.frame.height,
        };
        surface.panes = vec![super::pane("t1", whole)];
        let (x, y) = (1, 2);
        let width = usize::from(surface.frame.width);
        for (index, ch) in text.chars().enumerate() {
            surface.frame.cells[usize::from(y) * width + usize::from(x) + index] = CellData {
                symbol: ch.to_string(),
                fg: 0,
                bg: 0,
                modifier: 0,
                skip: false,
                hyperlink: None,
            };
        }
        this.terminal.live.surface = Some(Arc::new(surface));
        cx.notify();
        (x, y)
    });
    cx.run_until_parked();
    (view, cx, wire, cell)
}

#[gpui::test]
fn issue_426_copy_path_goes_on_from_the_programs_folder(cx: &mut TestAppContext) {
    let (view, cx, wire, (x, y)) = core_text(
        cx,
        "at src/c.rs:12, and",
        serde_json::json!([{"address": "t1", "cwd": "/home/me", "state": "live",
            "foreground": {"pid": 7, "cwd": "/home/me/project"}}]),
    );
    let at = core_open::at(&view, cx, (x + 5, y));
    hold(cx, at);
    lift(cx, at);
    let shown = card(&view, cx).unwrap_or_else(|| panic!("no card"));
    assert_eq!(shown.shown_target(), Some("/home/me/project/src/c.rs"));
    assert_eq!(shown.ready_target(), None, "a path can be opened");
    tap_button(cx, "url-card-copy-path");
    assert_eq!(clipboard(cx).as_deref(), Some("/home/me/project/src/c.rs"));
    assert_eq!(cx.opened_url(), None);
    assert_eq!(core_open::sent(&view, cx, &wire), []);
}

#[test]
fn issue_452_the_line_after_a_path_is_read() {
    use crate::terminal_links::copy::line;
    for (text, want) in [
        ("a.rs:12", Some(12)),
        ("a.rs:12:3", Some(12)),
        ("a.rs#L12", Some(12)),
        ("a.rs#L12-L20", Some(12)),
        ("a.rs#L12C3", Some(12)),
        ("a.rs#L-", None),
        ("file:///a.rs#L12", Some(12)),
        ("file:///a.rs#12", Some(12)),
        ("file:///a.rs:12", Some(12)),
        ("a.rs", None),
        ("a#b", None),
    ] {
        assert_eq!(line(text), want, "{text}");
    }
}

#[test]
fn issue_426_a_path_is_read_as_its_host_would() {
    let folder = Some("/home/me/project/");
    for (text, folder, want) in [
        ("src/c.rs:12", folder, Some("/home/me/project/src/c.rs")),
        ("./src/c.rs:12:3", folder, Some("/home/me/project/src/c.rs")),
        ("../b.rs", folder, Some("/home/me/project/../b.rs")),
        ("/etc/hosts", folder, Some("/etc/hosts")),
        ("~/a.txt", folder, Some("~/a.txt")),
        // The host did not say where the program is: as shown, no guess.
        ("src/c.rs:12", None, Some("src/c.rs")),
        ("src/c.rs", Some("relative"), Some("src/c.rs")),
        ("file:///tmp/a%20b", None, Some("/tmp/a b")),
        ("file:///src/a.rs#L12", None, Some("/src/a.rs")),
        ("file:///src/a.rs:12", None, Some("/src/a.rs")),
        ("/src/a.rs#L12", None, Some("/src/a.rs")),
        ("/src/notes#12", None, Some("/src/notes#12")),
        ("file://devbox/tmp/a", folder, Some("/tmp/a")),
        // A line break would run in a shell once pasted.
        ("file:///tmp/a%0Areboot", folder, None),
        ("src/\u{202e}sr.c", folder, None),
        ("src/c.rs", Some("/home/\nme"), None),
        ("file://devbox", folder, None),
        // Whole already, as a program in WSL or a log names it.
        ("C:\\a\\b.rs:12:3", folder, Some("C:\\a\\b.rs")),
        ("E:/a/b.rs", folder, Some("E:/a/b.rs")),
        ("\\\\srv\\share\\b", folder, Some("\\\\srv\\share\\b")),
    ] {
        assert_eq!(path(text, folder).as_deref(), want, "{text:?} {folder:?}");
    }
}

/// An address with a user name or password would take them out of the app,
/// and reads as an address of another site. It is refused on every way in.
#[test]
fn an_address_with_credentials_or_unseen_characters_never_opens() {
    for text in [
        "https://bank.example@evil.example/",
        "https://me:secret@example.com/repo.git",
        "http://token@127.0.0.1:8080",
    ] {
        assert_eq!(
            plain::web(text).map(plain::target),
            Some(Target::Refused(Refusal::Credentials)),
            "{text}"
        );
    }
    assert_eq!(plain::web("https://bank.example\\@evil.example/"), None);
    // An at sign after the host is part of the page's address.
    let page = "https://example.com/@me?to=a@b.c";
    assert_eq!(
        plain::web(page).map(plain::target),
        Some(Target::Web(page.into()))
    );
    for hidden in [
        '\u{200b}', '\u{202e}', '\u{2066}', '\u{feff}', '\u{ad}',
        // Letters and signs that draw a blank: they push what follows away.
        '\u{34f}', '\u{115f}', '\u{1160}', '\u{2028}', '\u{2800}', '\u{3164}', '\u{ffa0}',
        '\u{fffa}',
    ] {
        let text = format!("https://example.com/{hidden}x");
        assert_eq!(plain::web(&text), None, "{hidden:?}");
        assert!(!plain::copyable(&text), "{hidden:?}");
        assert!(!super::super::all_shown(&text), "{hidden:?}");
    }
}

#[gpui::test]
fn a_pressed_address_with_credentials_opens_nothing(cx: &mut TestAppContext) {
    let (view, cx, _wire) = inactive(cx);
    let at = target(&view, cx, "osc8");
    view.update(cx, |this, _| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        for link in &mut surface.frame.hyperlinks {
            if link == qa::OSC8 {
                *link = "https://example.com@evil.example/".into();
            }
        }
        this.terminal.live.surface = Some(Arc::new(surface));
    });
    press(cx, at, command());
    assert_eq!(cx.opened_url(), None);
    view.update(cx, |this, _| {
        assert_eq!(this.terminal_status(), Refusal::Credentials.reason());
    });
}

/// The second half of a wide character may not carry the link: a press there
/// is a press on the character.
#[gpui::test]
fn a_refused_link_names_its_address_from_both_halves_of_a_character(cx: &mut TestAppContext) {
    let (view, cx, _wire, (x, y)) = core_text(cx, "??", serde_json::json!([]));
    view.update(cx, |this, cx| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        surface.frame.hyperlinks = vec!["ssh://devbox/".into()];
        let first = usize::from(y) * usize::from(surface.frame.width) + usize::from(x);
        surface.frame.cells[first].symbol = "\u{8cc7}".into();
        surface.frame.cells[first].hyperlink = Some(0);
        surface.frame.cells[first + 1].symbol = String::new();
        this.terminal.live.surface = Some(Arc::new(surface));
        cx.notify();
    });
    cx.run_until_parked();
    for half in [x, x + 1] {
        let at = core_open::at(&view, cx, (half, y));
        hold(cx, at);
        lift(cx, at);
        let shown = card(&view, cx).unwrap_or_else(|| panic!("no card"));
        assert_eq!(shown.shown_target(), Some("ssh://devbox/"), "{half}");
        tap_button(cx, "url-card-copy-link");
        assert_eq!(clipboard(cx).as_deref(), Some("ssh://devbox/"), "{half}");
        cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
    }
}

/// What the card copies is what the screen still shows, and only text whose
/// every character the card can show.
#[gpui::test]
fn issue_1362_a_card_copies_nothing_changed_or_hidden(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
    let at = target(&view, cx, "osc8");
    let shown = show(&view, cx, "osc8");
    assert!(shown.copies().is_some(), "fixture");
    // The tap meets a newer screen that no draw has seen yet.
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            let Some(drawn) = this.terminal.live.surface.as_ref() else {
                panic!("surface");
            };
            let mut surface = (**drawn).clone();
            for link in &mut surface.frame.hyperlinks {
                *link = "ssh://devbox/\u{202e}x".into();
            }
            this.terminal.live.surface = Some(Arc::new(surface));
            this.url_card_copy(shown.token, window, cx);
        });
    });
    assert_eq!(clipboard(cx).as_deref(), Some("sentinel"), "changed");
    view.update(cx, |this, _| assert_eq!(this.terminal_status(), CHANGED));
    right_click(cx, at);
    let shown = card(&view, cx).unwrap_or_else(|| panic!("no card"));
    assert_eq!(shown.proof, Proof::Refused(Refusal::Scheme("ssh".into())));
    assert_eq!(shown.copies(), None, "hidden characters");
}

/// Herdr 1 says both the folder a pane started in and the one its program is
/// in now.
#[gpui::test]
fn issue_426_a_herdr_1_path_goes_on_from_the_programs_folder(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let at = target(&view, cx, "path");
    view.update(cx, |this, _| {
        let live = &mut this.terminal.live;
        let (Some(surface), Some(snapshot)) = (&live.surface, &live.snapshot) else {
            panic!("no frame");
        };
        let (mut surface, mut snapshot) = ((**surface).clone(), (**snapshot).clone());
        let row = this.terminal.geometry.cell_at(&surface, at, None);
        let row = usize::from(row.unwrap_or_else(|| panic!("cell")).1);
        let width = usize::from(surface.frame.width);
        for cell in &mut surface.frame.cells[row * width..(row + 1) * width] {
            if cell.symbol == "/" {
                // `/etc/hosts` becomes `./tc/hosts`.
                cell.symbol = ".".into();
                break;
            }
        }
        let from = surface.frame.cells[row * width..(row + 1) * width]
            .iter()
            .position(|cell| cell.symbol == ".");
        let from = row * width + from.unwrap_or_else(|| panic!("no path"));
        surface.frame.cells[from + 1].symbol = "/".into();
        for pane in &mut snapshot.panes {
            pane.cwd = Some("/home/me".into());
            pane.foreground_cwd = Some("/home/me/project".into());
        }
        live.surface = Some(Arc::new(surface));
        live.snapshot = Some(Arc::new(snapshot));
    });
    hold(cx, at);
    lift(cx, at);
    let shown = card(&view, cx).unwrap_or_else(|| panic!("no card"));
    assert_eq!(shown.shown_target(), Some("/home/me/project/tc/hosts"));
}
