use super::{super::style::text, TextPoints as _, set_factor, shrunk};
use gpui::{Context, IntoElement, Render, TestAppContext, Window, div, prelude::*};

#[test]
fn interface_text_shrinks_to_11_points_and_no_further() {
    for (points, at_90, at_80) in [
        (text::PAGE_TITLE, 16.2, 14.4),
        (text::SHEET_TITLE, 13.5, 12.0),
        (text::NAME, 12.6, 11.2),
        (text::BASE, 11.7, 11.0),
        (text::SECONDARY, 11.0, 11.0),
        (text::SMALL, 11.0, 11.0),
        // Already below the minimum: the rail menu's counts.
        (10.0, 10.0, 10.0),
    ] {
        for (factor, expected) in [(1.0, points), (0.9, at_90), (0.8, at_80)] {
            let size = shrunk(points, factor);
            assert!(
                (size - expected).abs() < 0.001,
                "{points} at {factor}: {size}"
            );
        }
    }
}

const SIZES: [(&str, f32); 5] = [
    ("title", text::PAGE_TITLE),
    ("name", text::NAME),
    ("secondary", text::SECONDARY),
    ("small", text::SMALL),
    ("count", 10.0),
];

struct Lines(f32);

impl Render for Lines {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        set_factor(self.0);
        let line = |name: &'static str| div().debug_selector(move || name.into()).child("Text");
        div()
            .text_points(text::BASE)
            .child(line("body"))
            .child(line("icon").icon_points(16.0))
            .children(SIZES.map(|(name, points)| line(name).text_points(points)))
    }
}

/// Every line inherits the body's line height unless it sets its own.
#[gpui::test]
fn every_line_keeps_its_height(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, _| Lines(1.0));
    let mut heights = [1.0, 0.9, 0.8].map(|factor| {
        view.update(cx, |this, cx| {
            this.0 = factor;
            cx.notify();
        });
        cx.run_until_parked();
        let names = ["body", "icon"].into_iter().chain(SIZES.map(|size| size.0));
        names
            .map(|name| {
                let bounds = cx.debug_bounds(name);
                let bounds = bounds.unwrap_or_else(|| panic!("{name} is not drawn"));
                (name, f32::from(bounds.size.height))
            })
            .collect::<Vec<_>>()
    });
    let full = std::mem::take(&mut heights[0]);
    for small in &heights[1..] {
        for ((name, full), (_, small)) in full.iter().zip(small) {
            assert!((full - small).abs() < 0.51, "{name}: {full} became {small}");
        }
    }
}
