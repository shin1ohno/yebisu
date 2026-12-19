//! HS-4: the Name and SSH options fields take UIKit's selection
//! (`setSelectedTextRange:`), the call the software keyboard's trackpad
//! makes with no hardware keyboard, and the next typed text replaces the
//! selected range. NC: `NoFieldSelection` drops the call, as GPUI's default
//! handler did, and the typed text lands after the old caret instead.
use crate::{
    app::Smoke,
    hosts::mutants::{self, Mutant},
    shell::add_host::SheetMode,
};
use gpui::{Entity, EntityInputHandler, Modifiers, TestAppContext, VisualTestContext, px, size};
use std::ops::Range;

type Row = Result<(), String>;

/// What UIKit selects: "-dev" of "pro-dev", "jump" of "-J jump".
const PICKED: Range<usize> = 3..7;

fn open(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    view.update(cx, |this, cx| this.hosts_open_add(SheetMode::Add, "", cx));
    cx.run_until_parked();
    (view, cx)
}

/// Taps the field as a finger does: focus and the software keyboard.
fn tap(cx: &mut VisualTestContext, selector: &'static str) -> Row {
    let bounds = cx
        .debug_bounds(selector)
        .ok_or_else(|| format!("{selector} is drawn"))?;
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
    Ok(())
}

/// UIKit's `setSelectedTextRange:` through the field's input handler, as
/// herdr-uikit's text view forwards it; the selection the field reports
/// back afterwards.
fn select<T: EntityInputHandler>(
    field: &Entity<T>,
    cx: &mut VisualTestContext,
    range: Range<usize>,
) -> Option<Range<usize>> {
    let picked = cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.set_selected_text_range(range, window, cx);
            field
                .selected_text_range(false, window, cx)
                .map(|selection| selection.range)
        })
    });
    cx.run_until_parked();
    picked
}

/// The field's whole text, read through its input handler.
fn text<T: EntityInputHandler>(field: &Entity<T>, cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.text_for_range(0..usize::MAX, &mut None, window, cx)
        })
    })
}

/// Types `typed` into the tapped field, has UIKit select `PICKED`, types
/// "X" over it and expects `expected`.
fn row<T: EntityInputHandler>(
    cx: &mut TestAppContext,
    selector: &'static str,
    field: fn(&Smoke) -> Option<Entity<T>>,
    typed: &str,
    expected: &str,
) -> Row {
    let (view, cx) = open(cx);
    tap(cx, selector)?;
    cx.simulate_input(typed);
    cx.run_until_parked();
    let entity = view
        .read_with(cx, |this, _| field(this))
        .ok_or_else(|| format!("{selector} has no field"))?;
    let picked = select(&entity, cx, PICKED);
    cx.simulate_input("X");
    cx.run_until_parked();
    let after = text(&entity, cx);
    if picked == Some(PICKED) && after.as_deref() == Some(expected) {
        Ok(())
    } else {
        Err(format!(
            "{selector}: selected {picked:?}, then typed over to {after:?}"
        ))
    }
}

fn name_row(cx: &mut TestAppContext) -> Row {
    row(
        cx,
        "host-name-field",
        |this| this.shell.hosts_sheet.name.clone(),
        "pro-dev",
        "proX",
    )
}

fn options_row(cx: &mut TestAppContext) -> Row {
    row(
        cx,
        "host-options-field",
        |this| this.shell.hosts_sheet.options.clone(),
        "-J jump",
        "-J X",
    )
}

#[gpui::test]
fn hs_4_the_name_field_takes_the_uikit_selection(cx: &mut TestAppContext) {
    assert_eq!(name_row(cx), Ok(()));
}

#[gpui::test]
fn hs_4_nc_a_name_field_that_drops_the_selection_types_after_the_caret(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::NoFieldSelection, || name_row(cx)),
        Err(r#"host-name-field: selected Some(7..7), then typed over to Some("pro-devX")"#.into())
    );
}

#[gpui::test]
fn hs_4_the_ssh_options_field_takes_the_uikit_selection(cx: &mut TestAppContext) {
    assert_eq!(options_row(cx), Ok(()));
}

#[gpui::test]
fn hs_4_nc_an_options_field_that_drops_the_selection_types_after_the_caret(
    cx: &mut TestAppContext,
) {
    assert_eq!(
        mutants::with(Mutant::NoFieldSelection, || options_row(cx)),
        Err(
            r#"host-options-field: selected Some(7..7), then typed over to Some("-J jumpX")"#
                .into()
        )
    );
}
