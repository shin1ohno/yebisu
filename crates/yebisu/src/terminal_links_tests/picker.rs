//! Links from the Command Palette, with keys only (parity #590).
use crate::{
    app::Smoke,
    palette::tests::support::connected,
    terminal_links::{SOFT_WRAP, ScreenLink},
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use sheprd_client::protocol::CellData;
use std::sync::Arc;

const LABELLED: &str = "https://example.com/a";
const PLAIN: &str = "https://example.org/b";

/// Replaces the shown Herdr 2 frame with three links: a labelled OSC 8 link,
/// a plain address, and one of 100 characters its marks prove wrapped. The
/// plain address is there twice. Returns the wrapped address.
pub(super) fn three_links(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> String {
    let long = format!("https://example.net/{}", "x".repeat(80));
    view.update(cx, |this, cx| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        let width = usize::from(surface.frame.width);
        surface.frame.hyperlinks = vec![LABELLED.into()];
        let blank = CellData {
            symbol: " ".into(),
            fg: 0,
            bg: 0,
            modifier: 0,
            skip: false,
            hyperlink: None,
        };
        surface.frame.cells.fill(blank);
        let mut put = |at: usize, text: &str, hyperlink| {
            for (index, ch) in text.chars().enumerate() {
                let cell = &mut surface.frame.cells[at + index];
                cell.symbol = ch.to_string();
                cell.hyperlink = hyperlink;
            }
        };
        put(width * 2 + 4, "docs", Some(0));
        put(width * 3 + 1, &format!("see {PLAIN}."), None);
        put(width * 5 - 50, &long, None);
        put(
            width * 7 + 1,
            &format!("again {PLAIN} mailto:a@b.test"),
            None,
        );
        surface.frame.cells[width * 5 - 1].modifier |= SOFT_WRAP;
        this.terminal.live.surface = Some(Arc::new(surface));
        cx.notify();
    });
    cx.run_until_parked();
    long
}

pub(super) fn open_palette(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.toggle_palette(window, cx)
                .unwrap_or_else(|error| panic!("palette: {error}"));
        });
    });
    cx.run_until_parked();
}

#[gpui::test]
fn issue_590_keys_choose_and_open_a_link_on_the_screen(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, true);
    let long = three_links(&view, cx);
    open_palette(&view, cx);
    let links = view.read_with(cx, |this, _| {
        this.actions
            .palette
            .session
            .as_ref()
            .map(|session| session.links.clone())
    });
    let link = |url: &str, label: Option<&str>| ScreenLink {
        url: url.into(),
        label: label.map(str::to_owned),
        machine: None,
    };
    assert_eq!(
        links,
        Some(vec![
            link(LABELLED, Some("docs")),
            link(PLAIN, None),
            link(&long, None),
        ]),
        "top to bottom, each once, the wrapped one whole"
    );
    cx.simulate_input("link");
    cx.run_until_parked();
    for index in 0..3 {
        let row: &'static str = format!("palette-link-{index}").leak();
        assert!(cx.debug_bounds(row).is_some(), "{row} not drawn");
    }
    assert_eq!(cx.opened_url(), None, "opened by typing");
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    assert_eq!(cx.opened_url().as_deref(), Some(PLAIN));
    view.read_with(cx, |this, _| {
        assert!(!this.actions.palette.is_open(), "the palette stayed");
        assert_eq!(this.terminal_status(), "Opening example.org in the browser");
    });
    let mut typed = String::new();
    wire.drain_text(&mut typed);
    assert_eq!(typed, "", "the terminal got input");
}

/// A link is found by what the pane draws for it, or by its address, and
/// without a query the links come after the commands.
#[gpui::test]
fn issue_590_a_link_is_found_by_its_text(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, true);
    three_links(&view, cx);
    open_palette(&view, cx);
    let first = view.read_with(cx, |this, _| {
        this.actions
            .palette
            .session
            .as_ref()
            .and_then(|session| session.selected)
    });
    assert!(
        matches!(first, Some(crate::palette::Selection::Command(_))),
        "a link before the commands: {first:?}"
    );
    cx.simulate_input("docs");
    cx.run_until_parked();
    assert!(cx.debug_bounds("palette-link-0").is_some());
    assert!(cx.debug_bounds("palette-link-1").is_none());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(cx.opened_url().as_deref(), Some(LABELLED));
}

/// A mod's panels stand between the commands and the links: Up and Down take
/// the rows in the order they are drawn, and the row taken is on the screen.
#[gpui::test]
fn issue_590_links_come_after_the_panels_of_mods(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, true);
    three_links(&view, cx);
    view.update(cx, |this, cx| {
        this.install_mod_scene(crate::mod_view::Fixture::Counter.adopt_as("Files"));
        cx.notify();
    });
    cx.run_until_parked();
    open_palette(&view, cx);
    // From the first command upwards: the last link, the two before it, then the panel.
    for row in [
        "palette-link-2",
        "palette-link-1",
        "palette-link-0",
        "palette-panel-0",
    ] {
        cx.simulate_keystrokes("up");
        cx.run_until_parked();
        let list = view.read_with(cx, |this, _| {
            let session = this.actions.palette.session.as_ref();
            session.map(|session| session.scroll.bounds())
        });
        let (Some(list), Some(drawn)) = (list, cx.debug_bounds(row)) else {
            panic!("{row}: list {list:?} or the row is not there");
        };
        assert!(
            drawn.top() >= list.top() && drawn.bottom() <= list.bottom(),
            "{row} at {drawn:?} is outside {list:?}"
        );
    }
}
