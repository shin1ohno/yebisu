//! The Add host sheet's fields must look like text fields (owner report
//! 2026-12-07) and take UIKit's selection (HS-4). Borders and carets are
//! read from the painted scene.
use super::*;
use crate::{
    input_port::tests::support::{insert, tap},
    shell::{add_host::AddHostStep, hosts_sheet::view},
};
use gpui::{
    Bounds, Context, Entity, EntityInputHandler, Pixels, Point, ScaledPixels, TestAppContext,
    VisualTestContext, size,
};

const HOST: &str = "target-field";
const NAME: &str = "host-name-field";

fn open(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    view.update(cx, |this, cx| this.hosts_open_add(SheetMode::Add, "", cx));
    cx.run_until_parked();
    (view, cx)
}

/// The field's painted border colour, and its caret when it has one.
#[track_caller]
fn painted(
    cx: &mut VisualTestContext,
    selector: &'static str,
) -> (gpui::Hsla, Option<Bounds<ScaledPixels>>) {
    let field = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is missing"));
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let snap = |at: Point<Pixels>| at.map(|value| window.pixel_snap(value).scale(scale));
        let outline = Bounds::from_corners(snap(field.origin), snap(field.bottom_right()));
        let quads = window.painted_quads();
        let border = quads
            .iter()
            .find(|quad| quad.bounds == outline && quad.border_widths.top > px(0.).scale(scale))
            .unwrap_or_else(|| panic!("{selector} has no border"))
            .border_color;
        let caret = quads
            .iter()
            .find(|quad| {
                quad.bounds != outline
                    && quad.background == rgb(color::ACCENT).into()
                    && quad.bounds.is_contained_within(&outline)
            })
            .map(|quad| quad.bounds);
        (border, caret)
    })
}

fn drawn(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> (String, String) {
    view.read_with(cx, |this, _| {
        let text = |id| this.drawn_in_field(id).unwrap_or_default().to_owned();
        (text(field::HOST), text(field::HOST_NAME))
    })
}

#[gpui::test]
fn the_tapped_field_has_the_accent_border_and_the_caret(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    for (tapped, other) in [(HOST, NAME), (NAME, HOST), (HOST, NAME)] {
        tap(cx, tapped);
        let (border, caret) = painted(cx, tapped);
        assert_eq!(border, rgb(color::ACCENT).into(), "{tapped} border");
        assert!(caret.is_some(), "{tapped} has no caret");
        let (border, caret) = painted(cx, other);
        assert_eq!(border, rgb(color::SLATE).into(), "{other} border");
        assert!(caret.is_none(), "{other} has a caret");
        // Both placeholders stay until the first character.
        assert_eq!(
            drawn(&view, cx),
            (
                view::HOST_PLACEHOLDER.to_owned(),
                NAME_PLACEHOLDER.to_owned()
            )
        );
    }
    insert(&view, cx, "me@mini");
    tap(cx, NAME);
    insert(&view, cx, "Mini");
    assert_eq!(drawn(&view, cx), ("me@mini".to_owned(), "Mini".to_owned()));
}

/// While a job runs the fields refuse text, so neither looks active.
#[gpui::test]
fn a_busy_sheet_shows_no_active_field(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    for tapped in [HOST, NAME] {
        tap(cx, tapped);
        view.update(cx, |this, cx| {
            this.setup.busy = true;
            cx.notify();
        });
        cx.run_until_parked();
        let (border, caret) = painted(cx, tapped);
        assert_eq!(border, rgb(color::SLATE).into(), "{tapped} border");
        assert!(caret.is_none(), "{tapped} has a caret");
        view.update(cx, |this, cx| {
            this.setup.busy = false;
            cx.notify();
        });
        cx.run_until_parked();
    }
}

/// The flow puts a trusted host's text back, so the field must not look active.
#[gpui::test]
fn a_trusted_host_is_not_an_active_field(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    tap(cx, HOST);
    assert!(painted(cx, HOST).1.is_some());
    view.update(cx, |this, cx| {
        let session = this.shell.hosts_sheet.add.as_mut();
        let session = session.unwrap_or_else(|| panic!("the sheet is closed"));
        session.flow.step = AddHostStep::SignIn;
        cx.notify();
    });
    cx.run_until_parked();
    let (border, caret) = painted(cx, HOST);
    assert_eq!(border, rgb(color::SLATE).into());
    assert!(caret.is_none());
}

/// AGENTS.md: IME candidate bounds and rendering use the same coordinates.
#[gpui::test]
fn a_fields_ime_bounds_are_the_painted_carets(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    tap(cx, HOST);
    let long = "長い".repeat(120);
    for text in ["", "日本😀a", long.as_str()] {
        view.update(cx, |this, cx| {
            this.set_host_text(text, cx);
            cx.notify();
        });
        cx.run_until_parked();
        let mut last = None;
        let mut at = 0;
        let stops = std::iter::once(0).chain(text.chars().map(|c| {
            at += c.len_utf16();
            at
        }));
        for index in stops.collect::<Vec<_>>() {
            cx.update(|window, cx| {
                view.update(cx, |this, cx| {
                    this.set_selected_text_range(index..index, window, cx);
                })
            });
            cx.run_until_parked();
            let (_, caret) = painted(cx, HOST);
            let caret = caret.unwrap_or_else(|| panic!("no caret at {index}"));
            let ime = cx.update(|window, cx| {
                view.update(cx, |this, cx| {
                    let bounds = this
                        .bounds_for_range(index..index, Bounds::default(), window, cx)
                        .unwrap_or_else(|| panic!("no IME bounds at {index}"));
                    // GPUI answers the end of the line for any x past the
                    // last glyph's start, so ask just before the caret.
                    let before = bounds.origin - gpui::point(px(0.01), px(0.));
                    assert_eq!(
                        this.character_index_for_point(before, window, cx),
                        Some(index)
                    );
                    window
                        .pixel_snap(bounds.left())
                        .scale(window.scale_factor())
                })
            });
            assert_eq!(ime, caret.left(), "caret {index}");
            if text.chars().count() < 10 {
                assert!(last < Some(ime), "caret {index} did not move");
                last = Some(ime);
            }
        }
    }
}

/// A line drawn for other text gives no coordinates for the new text.
#[gpui::test]
fn changed_text_has_no_ime_bounds_until_it_is_drawn(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    tap(cx, HOST);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            let mut at = |this: &mut Smoke, cx: &mut Context<Smoke>| {
                (
                    this.bounds_for_range(0..0, Bounds::default(), window, cx),
                    this.character_index_for_point(Point::default(), window, cx),
                )
            };
            assert!(at(this, cx).0.is_some());
            this.set_host_text("me@mini", cx);
            assert_eq!(at(this, cx), (None, None));
        })
    });
}

/// HS-4: the Name and SSH options fields take UIKit's selection
/// (`setSelectedTextRange:`), the call the software keyboard's trackpad
/// makes with no hardware keyboard, and the next typed text replaces the
/// selected range.
#[gpui::test]
fn hs_4_the_fields_take_the_uikit_selection(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    for (element, id, typed, expected) in [
        (NAME, field::HOST_NAME, "pro-dev", "proX"),
        ("host-options-field", field::HOST_OPTIONS, "-J jump", "-J X"),
    ] {
        tap(cx, element);
        insert(&view, cx, typed);
        let picked = cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.set_selected_text_range(3..7, window, cx);
                this.selected_text_range(false, window, cx)
                    .map(|selection| selection.range)
            })
        });
        assert_eq!(picked, Some(3..7), "{element}");
        insert(&view, cx, "X");
        view.read_with(cx, |this, _| {
            assert_eq!(this.field_text(id), Some(expected), "{element}");
        });
    }
}

/// Return and Escape in a field below Host keep the sheet, the text and the
/// cursor (they lower the software keyboard), and Tab goes round the fields.
#[gpui::test]
fn return_and_escape_keep_the_field_and_tab_goes_on(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    tap(cx, NAME);
    insert(&view, cx, "Mini");
    cx.simulate_keystrokes("enter escape");
    insert(&view, cx, "2");
    view.read_with(cx, |this, _| {
        assert!(this.shell.hosts_sheet.visible(), "the sheet closed");
        assert_eq!(this.field_text(field::HOST_NAME), Some("Mini2"));
    });
    cx.simulate_keystrokes("tab");
    view.read_with(cx, |this, _| assert!(this.field_has_cursor(field::HOST)));
    cx.simulate_keystrokes("tab");
    view.read_with(cx, |this, _| {
        assert!(this.field_has_cursor(field::HOST_OPTIONS));
    });
}

/// Tab into the empty Name field is no typing: a nearby device the person
/// picks then still gives its name.
#[gpui::test]
fn tab_into_the_name_leaves_it_to_a_nearby_device(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    tap(cx, HOST);
    cx.simulate_keystrokes("shift-tab");
    view.read_with(cx, |this, _| {
        assert!(this.field_has_cursor(field::HOST_NAME));
    });
    view.update(cx, |this, cx| {
        this.suggest_host_name("mini.local", "Mini".into(), cx);
        assert_eq!(this.field_text(field::HOST_NAME), Some("Mini"));
    });
}

/// A name typed by the person is saved, a suggested one only for the device
/// it came with, and one the person did not touch not at all.
#[test]
fn a_suggested_name_is_saved_for_its_device_only() {
    let mut name = NameEdit::new(None);
    assert_eq!(name.name_to_save("me@mini.local"), None);
    assert!(name.suggest("mini.local", "Mini".into()));
    assert_eq!(name.name_to_save("me@mini.local"), Some("Mini".into()));
    assert_eq!(name.name_to_save("me@other.local"), None);
    name.typed(" Desk ");
    assert_eq!(name.name_to_save("me@other.local"), Some("Desk".into()));
    assert!(!name.suggest("mini.local", "Mini".into()), "typed over");
    assert!(!NameEdit::new(Some("Old".into())).suggest("mini.local", "Mini".into()));
}
