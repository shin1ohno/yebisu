//! What the drawn Settings sheet looks like: its corners, and the font rows
//! while a choice is being saved.
use crate::{
    app::Smoke,
    settings::{SaveStatus, SettingsHost},
    settings_pages::Page,
    shell::style::{color, radius},
};
use gpui::{
    Background, Bounds, Entity, Pixels, Quad, TestAppContext, VisualTestContext, point, px, rgb,
    size,
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

fn open(
    cx: &mut TestAppContext,
    settings: Option<SettingsHost>,
    page: Page,
) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1180.), px(820.)));
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.settings = settings;
            this.settings_page = page;
            this.begin_settings_modal(window, cx);
        });
    });
    cx.run_until_parked();
    (view, cx)
}

#[track_caller]
fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"))
}

/// The panel is round at all four corners, and nothing drawn over it fills a
/// corner back in: GPUI clips children to the square.
#[gpui::test]
fn issue_496_every_corner_of_settings_is_round(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, None, Page::Fonts);
    for (width, height) in [(1180., 820.), (400., 800.)] {
        cx.simulate_resize(size(px(width), px(height)));
        for page in Page::ALL {
            view.update(cx, |this, cx| {
                this.settings_page = page;
                cx.notify();
            });
            cx.run_until_parked();
            let panel = bounds(cx, "settings-panel");
            cx.update(|window, _| {
                let case = format!("{} at {width}x{height}", page.id());
                let scale = window.scale_factor();
                let snap =
                    |at: gpui::Point<Pixels>| at.map(|value| window.pixel_snap(value).scale(scale));
                let panel = Bounds::from_corners(snap(panel.origin), snap(panel.bottom_right()));
                let quads = window.painted_quads();
                let at = quads
                    .iter()
                    .position(|quad| {
                        quad.bounds == panel && quad.background == rgb(color::SURFACE).into()
                    })
                    .unwrap_or_else(|| panic!("{case}: no panel"));
                let round = px(radius::SHEET).scale(scale);
                let radii = quads[at].corner_radii;
                for drawn in [
                    radii.top_left,
                    radii.top_right,
                    radii.bottom_left,
                    radii.bottom_right,
                ] {
                    assert_eq!(drawn, round, "{case}: {radii:?}");
                }
                // Three points in from each corner is outside the 18 pt curve
                // and inside the panel's border, where its children end.
                let inset = px(3.).scale(scale);
                let (near, far) = (panel.origin, panel.bottom_right());
                for corner in [
                    point(near.x + inset, near.y + inset),
                    point(far.x - inset, near.y + inset),
                    point(near.x + inset, far.y - inset),
                    point(far.x - inset, far.y - inset),
                ] {
                    let filled = quads[at + 1..].iter().find(|quad| {
                        !quad.background.is_transparent()
                            && quad.bounds.contains(&corner)
                            && quad.content_mask.bounds.contains(&corner)
                    });
                    assert!(filled.is_none(), "{case}: {corner:?} filled by {filled:?}");
                }
            });
        }
    }
}

/// What the Text and font page shows: which density is chosen, the line that
/// names the size, the height of its rows, and every quad under the header.
#[derive(Debug, PartialEq)]
struct FontRows {
    chosen: Vec<&'static str>,
    line: Bounds<Pixels>,
    rows: Bounds<Pixels>,
    notices: bool,
    quads: Vec<(Bounds<gpui::ScaledPixels>, Background)>,
}

#[track_caller]
fn font_rows(cx: &mut VisualTestContext, line: &'static str) -> FontRows {
    let header = bounds(cx, "settings-header");
    let panel = bounds(cx, "settings-panel");
    let segments = ["density-Regular", "density-Compact"].map(|id| (id, bounds(cx, id)));
    let line = bounds(cx, line);
    let rows = bounds(cx, "settings-font-rows");
    let notices = cx.debug_bounds("settings-save-failure").is_some();
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let quads: Vec<Quad> = window.painted_quads();
        let selected: Background = rgb(color::RAISED).into();
        let chosen = segments
            .into_iter()
            .filter(|(_, segment)| {
                let middle = segment.center().scale(scale);
                quads.iter().any(|quad| {
                    quad.background == selected
                        && quad.bounds.contains(&middle)
                        && quad.bounds.size.width
                            <= segment.size.width.scale(scale) + px(1.).scale(scale)
                })
            })
            .map(|(id, _)| id)
            .collect();
        let below = header.bottom().scale(scale);
        let panel = panel.scale(scale);
        let quads = quads
            .into_iter()
            .filter(|quad| quad.bounds.origin.y >= below && panel.contains(&quad.bounds.origin))
            .map(|quad| (quad.bounds, quad.background))
            .collect();
        FontRows {
            chosen,
            line,
            rows,
            notices,
            quads,
        }
    })
}

/// A font choice shows at once and nothing else appears while the writer has
/// not answered: only the header goes from Saving to Saved.
#[gpui::test]
fn issue_815_a_font_choice_draws_the_same_while_it_is_saved(cx: &mut TestAppContext) {
    const REGULAR: &str = "Current: 14 px / 20 line · Regular";
    const COMPACT: &str = "Current: 12 px / 17 line · Compact";
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/settings-tests")
        .join(format!("yebisu-font-rows-{}", std::process::id()));
    let host = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("settings: {e}"));
    let (view, cx) = open(cx, Some(host), Page::Fonts);
    // The writer's answers reach the view only through `poll_settings`, so
    // not polling is the writer held.
    let saved = |cx: &mut VisualTestContext| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !view.update(cx, |this, cx| {
            this.poll_settings(cx);
            this.settings.as_ref().is_some_and(SettingsHost::ready)
        }) {
            assert!(Instant::now() < deadline, "settings did not settle");
            std::thread::sleep(Duration::from_millis(2));
        }
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    };
    let status = |cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| {
            this.settings.as_ref().map(SettingsHost::save_status)
        })
    };
    saved(cx);
    assert_eq!(font_rows(cx, REGULAR).chosen, ["density-Regular"]);

    let compact = bounds(cx, "density-Compact").center();
    cx.simulate_click(compact, Default::default());
    cx.run_until_parked();
    assert_eq!(status(cx), Some(SaveStatus::Saving));
    let while_saving = font_rows(cx, COMPACT);
    assert_eq!(while_saving.chosen, ["density-Compact"]);
    assert!(cx.debug_bounds(REGULAR).is_none(), "the old size is shown");

    saved(cx);
    assert_eq!(status(cx), Some(SaveStatus::Saved));
    assert_eq!(font_rows(cx, COMPACT), while_saving);
    drop(view);
    std::fs::remove_dir_all(root).unwrap_or_else(|e| panic!("{e}"));
}
