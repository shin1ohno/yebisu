//! Owner report 2026-12-07: the Add host sheet's fields must look like text
//! fields. Borders and carets are read from the painted scene.
use super::*;
use crate::{
    app::Smoke,
    shell::{
        add_host::{AddHostStep, SheetMode},
        hosts_sheet::{name_field, view},
    },
};
use gpui::{
    Entity, EntityInputHandler, Modifiers, ScaledPixels, TestAppContext, VisualTestContext,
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

#[track_caller]
fn field(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is missing"))
}

#[track_caller]
fn tap(cx: &mut VisualTestContext, selector: &'static str) {
    let center = field(cx, selector).center();
    cx.simulate_click(center, Modifiers::default());
    cx.run_until_parked();
}

/// The field's painted border colour, and its caret when it has one.
#[track_caller]
fn painted(
    cx: &mut VisualTestContext,
    selector: &'static str,
) -> (gpui::Hsla, Option<Bounds<ScaledPixels>>) {
    let field = field(cx, selector);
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
    view.update(cx, |this, cx| {
        let sheet = &this.shell.hosts_sheet;
        let name = sheet
            .name
            .as_ref()
            .unwrap_or_else(|| panic!("the Name field is missing"));
        let text = |paint: &FieldPaint| paint.drawn().unwrap_or_default().to_owned();
        (text(&sheet.host_field), text(&name.read(cx).painted))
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
                name_field::PLACEHOLDER.to_owned()
            )
        );
    }
    cx.simulate_input("me@mini");
    cx.run_until_parked();
    tap(cx, NAME);
    cx.simulate_input("Mini");
    cx.run_until_parked();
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
fn the_host_fields_ime_bounds_are_the_painted_carets(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    tap(cx, HOST);
    let long = "長い".repeat(120);
    for text in ["", "日本😀a", long.as_str()] {
        view.update(cx, |this, cx| {
            this.setup_input.set_text(text.to_owned());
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
            view.update(cx, |this, cx| {
                this.setup_input.selected = index..index;
                cx.notify();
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
                    let before = bounds.origin - point(px(0.01), px(0.));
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
    view.update(cx, |this, _| {
        let host = this.shell.hosts_sheet.host_field.clone();
        assert!(host.bounds_for_range(&this.setup_input, 0..0).is_some());
        this.setup_input.set_text("me@mini".into());
        assert!(host.bounds_for_range(&this.setup_input, 0..0).is_none());
        assert!(
            host.index_for_point(&this.setup_input, Point::default())
                .is_none()
        );
    });
}

/// The taps of a device session in the sheet's three fields.
#[gpui::test]
fn a_session_misses_a_silent_tap_in_the_sheet(cx: &mut TestAppContext) {
    use crate::device_check::recorder::{
        self,
        rig::{Rig, h1},
        tours::{prove, turn},
    };
    let _turn = turn();
    let files = [
        "input.rs@asked_line",
        "shell/hosts_sheet/name_field.rs",
        "shell/hosts_sheet/options_field.rs",
    ];
    prove(&files, &[], || {
        let mut rig = Rig::in_turn(cx, &h1());
        rig.ui(|this, _, cx| this.hosts_open_add(SheetMode::Add, "", cx));
        rig.events();
        recorder::afresh();
        // The session asks for this text, so a form may be recorded with it.
        recorder::shows("kyouhanihongowo");
        tap(rig.cx, HOST);
        rig.frame();
        let view = rig.view.clone();
        rig.edit_field(&view, true);
        let (name, options) = view.update(rig.cx, |this, _| {
            let sheet = &this.shell.hosts_sheet;
            let fields = sheet.name.clone().zip(sheet.options.clone());
            fields.unwrap_or_else(|| panic!("the sheet is closed"))
        });
        tap(rig.cx, NAME);
        rig.frame();
        rig.edit_field(&name, true);
        tap(rig.cx, "host-options-field");
        rig.frame();
        rig.edit_field(&options, true);
        rig.leave()
    });
}
