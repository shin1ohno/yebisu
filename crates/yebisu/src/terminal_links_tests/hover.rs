//! L66 Command underline (artboard OpenUrl): with Command held, the web
//! address under the resting pointer is underlined on every row it covers;
//! nothing is underlined without Command, during a drag, off the terminal,
//! or over a link that opens nothing.
use super::tap::{command, connected, target};
use crate::{app::Smoke, terminal_links::qa};
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};
use std::ops::Range;

fn underlined(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<(u16, Range<u16>)> {
    view.update(cx, |this, _| this.terminal.link_hover.underlined().to_vec())
}

fn hover(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>, modifiers: Modifiers) {
    cx.simulate_mouse_move(at, None, modifiers);
    cx.run_until_parked();
}

#[gpui::test]
fn command_underlines_the_hovered_web_address_while_held(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let at = target(&view, cx, "plain");
    hover(cx, at, Modifiers::default());
    assert_eq!(underlined(&view, cx), [], "underlined without Command");
    // Command pressed while the pointer rests there.
    cx.simulate_modifiers_change(command());
    cx.run_until_parked();
    let shown = underlined(&view, cx);
    let length = u16::try_from(qa::PLAIN.len()).unwrap_or(0);
    assert!(
        matches!(shown.as_slice(), [(12, columns)] if columns.len() == usize::from(length)),
        "the plain address's one row: {shown:?}"
    );
    cx.simulate_modifiers_change(Modifiers::default());
    cx.run_until_parked();
    assert_eq!(underlined(&view, cx), [], "Command released");
    // An address Herdr must still resolve has no known extent: no line.
    let wrapped = target(&view, cx, "wrapped");
    hover(cx, wrapped, command());
    assert_eq!(underlined(&view, cx), [], "an unproven address");
}

#[gpui::test]
fn only_a_resting_pointer_over_an_opening_link_is_underlined(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let osc8 = target(&view, cx, "osc8");
    hover(cx, osc8, command());
    let explicit = underlined(&view, cx);
    assert_eq!(explicit.len(), 1, "the OSC 8 link's one row: {explicit:?}");
    for name in ["mailto", "path"] {
        let at = target(&view, cx, name);
        hover(cx, at, command());
        assert_eq!(underlined(&view, cx), [], "{name} opens nothing");
    }
    let plain = target(&view, cx, "plain");
    cx.simulate_mouse_move(plain, Some(MouseButton::Left), command());
    cx.run_until_parked();
    assert_eq!(underlined(&view, cx), [], "a drag is no hover");
    hover(cx, plain, command());
    assert_eq!(underlined(&view, cx).len(), 1, "the plain address");
    hover(cx, gpui::point(gpui::px(1.), gpui::px(1.)), command());
    assert_eq!(underlined(&view, cx), [], "off the terminal");
}

/// F2: Ctrl-C ended a composition and C went up while Control was still
/// held, so the SDK refused retirement. Control's release is only a
/// modifiers change; it must submit the pending retirement again, or the
/// next typed character meets the fence. Host builds have no native
/// retirement and say so in the reason (`input_retirement.rs`).
#[gpui::test]
fn releasing_the_last_modifier_submits_the_pending_retirement(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let reason = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| this.retirement.reason)
    };
    view.update(cx, |this, _| {
        this.terminal.input.fresh_gesture();
        this.retirement.reason = None;
    });
    cx.simulate_modifiers_change(Modifiers::control());
    cx.run_until_parked();
    cx.simulate_modifiers_change(Modifiers::default());
    cx.run_until_parked();
    assert_eq!(reason(&view, cx), None, "no fence, nothing to retire");
    view.update(cx, |this, _| {
        this.terminal.input.mark("か", None);
        this.terminal.input.discard();
        assert!(this.terminal.input.requires_gesture());
    });
    cx.simulate_modifiers_change(Modifiers::control());
    cx.run_until_parked();
    view.update(cx, |this, _| this.retirement.reason = None);
    cx.simulate_modifiers_change(Modifiers::default());
    cx.run_until_parked();
    assert_eq!(
        reason(&view, cx),
        Some("Text input paused · native retirement unavailable"),
        "the Control release did not submit the retirement"
    );
}

/// #314: a link drawn as one address that opens another says where it goes
/// while Command is held, before the click.
#[gpui::test]
fn issue_314_a_labelled_link_shows_where_it_goes(cx: &mut TestAppContext) {
    const OTHER: &str = "https://other.example/x?y=1";
    let (view, cx, wire) = connected(cx);
    let at = target(&view, cx, "osc8");
    // The cells of the fixture's link, drawn as another site's address.
    view.update(cx, |this, _| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        let mut label = "https://good.exa".chars();
        let link = surface.frame.hyperlinks.iter().position(|l| l == qa::OSC8);
        for cell in &mut surface.frame.cells {
            if cell.hyperlink.map(|index| index as usize) == link {
                cell.symbol = label.next().unwrap_or(' ').to_string();
            }
        }
        for link in &mut surface.frame.hyperlinks {
            if link == qa::OSC8 {
                *link = OTHER.into();
            }
        }
        this.terminal.live.surface = Some(std::sync::Arc::new(surface));
    });
    let preview = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        let drawn = cx.debug_bounds("link-preview").is_some();
        let text = view.update(cx, |this, _| {
            this.terminal.link_hover.previewed().map(str::to_owned)
        });
        assert_eq!(drawn, text.is_some());
        text
    };
    hover(cx, at, Modifiers::default());
    assert_eq!(preview(&view, cx), None, "without Command");
    cx.simulate_modifiers_change(command());
    cx.run_until_parked();
    assert_eq!(preview(&view, cx).as_deref(), Some(OTHER));
    cx.simulate_modifiers_change(Modifiers::default());
    cx.run_until_parked();
    assert_eq!(preview(&view, cx), None, "Command released");
    // An address that shows itself needs no preview.
    let plain = target(&view, cx, "plain");
    hover(cx, plain, command());
    assert_eq!(preview(&view, cx), None, "a plain address");
    assert_eq!(cx.opened_url(), None);
    assert_eq!(super::tap::received(&view, cx, &wire), []);
}

/// The preview of one labelled link says nothing of another: a finger's
/// Command tap on that one still asks first. And a Command that the keyboard
/// has not reported since the app is back in front shows no preview.
#[gpui::test]
fn issue_314_a_preview_counts_for_its_own_link_only(cx: &mut TestAppContext) {
    const OTHER: &str = "https://other.example/";
    let (view, cx, _wire) = super::touch::connected(cx);
    let at = target(&view, cx, "osc8");
    let beside = view.update(cx, |this, cx| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        let cell = this.terminal.geometry.cell_at(&surface, at, None);
        let (column, row) = cell.unwrap_or_else(|| panic!("cell"));
        let index = u32::try_from(surface.frame.hyperlinks.len()).unwrap_or(0);
        surface.frame.hyperlinks.push(OTHER.into());
        let start = usize::from(row) * usize::from(surface.frame.width) + usize::from(column);
        for cell in &mut surface.frame.cells[start + 1..start + 4] {
            cell.symbol = "x".into();
            cell.hyperlink = Some(index);
        }
        let beside = this
            .terminal
            .geometry
            .cell_bounds(&surface, (column + 2, row));
        this.terminal.live.surface = Some(std::sync::Arc::new(surface));
        cx.notify();
        beside.unwrap_or_else(|| panic!("bounds")).center()
    });
    let previewed = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| {
            this.terminal.link_hover.previewed().map(str::to_owned)
        })
    };
    hover(cx, at, Modifiers::default());
    cx.simulate_modifiers_change(command());
    cx.run_until_parked();
    assert_eq!(previewed(&view, cx).as_deref(), Some(qa::OSC8), "fixture");
    super::tap::finger(cx, beside);
    assert_eq!(cx.opened_url(), None, "opened a target never shown");
    let shown = super::touch::card(&view, cx).unwrap_or_else(|| panic!("no card"));
    assert_eq!(shown.shown_target(), Some(OTHER));
    super::touch::tap_button(cx, "url-card-cancel");
    hover(cx, at, command());
    assert!(previewed(&view, cx).is_some(), "fixture");
    view.update(cx, |this, cx| {
        this.terminal.link_hover.observe_active(false);
        this.terminal.link_hover.observe_active(true);
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(previewed(&view, cx), None, "a Command nobody holds");
}
