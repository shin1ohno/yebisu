//! Rows of the sidebar and of the Theme page at every app zoom step.
use super::{STEPS, Screen, choose, shown};
use crate::{
    app::Smoke,
    p15_settings_view::theme_row::theme_row,
    palette::tests::support::connected,
    settings::SettingsHost,
    settings_pages::Page,
    shell::{
        sidebar::SPACE_ROW_HEIGHT,
        style::{text, tint},
        text_size::TextPoints as _,
    },
};
use gpui::{
    Bounds, Context, Hsla, Pixels, Render, TestAppContext, VisualTestContext, Window, div,
    prelude::*, px,
};
use std::{path::PathBuf, sync::Arc};

#[track_caller]
fn bounds(cx: &mut VisualTestContext, selector: &str) -> Bounds<Pixels> {
    cx.debug_bounds(selector.to_owned().leak())
        .unwrap_or_else(|| panic!("{selector} is not painted"))
}

const SPACES: [&str; 3] = ["w1", "w2", "w3"];
const AGENTS: [&str; 2] = ["w1:p1", "w1:p9"];

/// Sidebar rows neither overlap nor outgrow their box at any zoom step, and
/// the current space's fill is as tall as its row.
#[gpui::test]
fn issue_307_sidebar_rows_stay_apart_at_every_zoom_step(cx: &mut TestAppContext) {
    let screen = Screen::new(1376.0, 1032.0);
    let (view, cx, _wire) = connected(cx, false);
    view.update(cx, |this, cx| {
        let live = &mut this.terminal.live;
        let mut snapshot = live
            .snapshot
            .as_deref()
            .cloned()
            .unwrap_or_else(|| panic!("no snapshot"));
        let first = snapshot.workspaces[0].clone();
        snapshot.workspaces = SPACES
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let mut space = first.clone();
                space.workspace_id = (*id).into();
                space.number = index + 1;
                space.focused = index == 0;
                space
            })
            .collect();
        let agent = snapshot.agents[0].clone();
        let pane = snapshot.panes[0].clone();
        for id in &AGENTS[1..] {
            let (mut agent, mut pane) = (agent.clone(), pane.clone());
            agent.pane_id = (*id).into();
            agent.focused = false;
            pane.pane_id = (*id).into();
            pane.focused = false;
            snapshot.agents.push(agent);
            snapshot.panes.push(pane);
        }
        live.snapshot = Some(Arc::new(snapshot));
        cx.notify();
    });
    let spaces = SPACES.map(|id| format!("sidebar-space-sandbox-{id}"));
    let agents = AGENTS.map(|id| format!("sidebar-agent-sandbox-{id}"));
    for step in STEPS {
        choose(&view, cx, step);
        screen.frame(&view, cx);
        screen.frame(&view, cx);
        assert_eq!(shown(&view, cx), step);
        let mut rows = vec![("host".to_owned(), bounds(cx, "sidebar-host-sandbox"))];
        for id in &spaces {
            let row = bounds(cx, id);
            let detail = bounds(cx, &format!("{id}-detail"));
            let name = bounds(cx, &id.replace("sidebar-space", "sidebar-space-name"));
            assert!(
                row.top() <= name.top()
                    && name.bottom() <= detail.top()
                    && detail.bottom() <= row.bottom(),
                "{step}% {id}: {name:?} and {detail:?} leave {row:?}"
            );
            rows.push((id.clone(), row));
        }
        // Text shrinks below 100%; the rows keep the height they are tapped at.
        for (id, row) in &rows[1..] {
            assert_eq!(row.size.height, px(SPACE_ROW_HEIGHT), "{step}% {id}");
        }
        let mut listed: Vec<_> = agents
            .iter()
            .map(|id| (id.clone(), bounds(cx, id)))
            .collect();
        listed.sort_by(|a, b| a.1.top().as_f32().total_cmp(&b.1.top().as_f32()));
        rows.extend(listed);
        for pair in rows.windows(2) {
            assert!(
                pair[1].1.top() >= pair[0].1.bottom(),
                "{step}%: {} at {:?} overlaps {} at {:?}",
                pair[1].0,
                pair[1].1,
                pair[0].0,
                pair[0].1
            );
        }
        let current = rows[1].1;
        cx.update(|window, _| {
            let scale = window.scale_factor();
            let snap =
                |at: gpui::Point<Pixels>| at.map(|value| window.pixel_snap(value).scale(scale));
            let row = Bounds::from_corners(snap(current.origin), snap(current.bottom_right()));
            let fill = Hsla::from(tint::CURRENT_ROW).into();
            let fills: Vec<_> = window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background == fill && quad.bounds.origin == row.origin)
                .map(|quad| quad.bounds)
                .collect();
            assert_eq!(fills, [row], "{step}%: the current row's fill");
        });
    }
}

/// One Theme row in a sheet `width` wide.
struct OneRow {
    width: Pixels,
    label: &'static str,
}

impl Render for OneRow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().text_points(text::BASE).child(
            div()
                .debug_selector(|| "sheet".into())
                .w(self.width)
                .flex()
                .flex_col()
                .child(theme_row("long", self.label, true)),
        )
    }
}

/// The name and the mark of the chosen theme are both whole inside `row`.
#[track_caller]
fn assert_marked(cx: &mut VisualTestContext, id: &str, case: &str) {
    let row = bounds(cx, id);
    let label = bounds(cx, &format!("{id}-label"));
    let mark = bounds(cx, &format!("{id}-mark"));
    for (part, name) in [(label, "name"), (mark, "mark")] {
        assert!(part.size.width > px(0.), "{case}: no {name}");
        assert!(
            part.is_contained_within(&row),
            "{case}: the {name} {part:?} leaves the row {row:?}"
        );
    }
    assert!(!label.intersects(&mark), "{case}: the mark is on the name");
}

/// A long theme name never hides which theme is chosen, in a narrow window
/// with the text at 200%.
#[gpui::test]
fn issue_371_a_long_theme_name_keeps_its_mark(cx: &mut TestAppContext) {
    let screen = Screen::new(375.0, 700.0);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/settings-tests")
        .join(format!("yebisu-theme-row-{}", std::process::id()));
    let host = SettingsHost::open(root).unwrap_or_else(|e| panic!("settings: {e}"));
    let row = {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.settings = Some(host);
                this.settings_page = Page::Appearance;
                this.begin_settings_modal(window, cx);
            });
        });
        choose(&view, cx, 200);
        screen.frame(&view, cx);
        screen.frame(&view, cx);
        assert_marked(cx, "owner-default", "the Theme page");
        let row = bounds(cx, "owner-default");
        assert!(row.right() <= bounds(cx, "settings-panel").right());
        row
    };
    // The app holds the zoom at what the window has room for; 120 pt is less
    // than a sheet in this window at a full 200%.
    for width in [row.size.width, px(120.)] {
        for label in [
            "catppuccin macchiato",
            "catppuccinmacchiatohighcontrastdark",
        ] {
            let (_, cx) = cx.add_window_view(|_, _| OneRow { width, label });
            cx.run_until_parked();
            let case = format!("{label} in {width:?}");
            assert_marked(cx, "long", &case);
            assert!(
                bounds(cx, "long").right() <= bounds(cx, "sheet").right(),
                "{case}: the row leaves the sheet"
            );
        }
    }
}
