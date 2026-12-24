//! A tab's map at 24 x 16 points: before its name in the tab row, in the
//! narrow layout's tab list and header, and in the space rows.
use super::model::SpaceMaps;
use crate::shell::style::{color, metric, text};
use gpui::{AnyElement, Bounds, Hsla, Pixels, canvas, div, fill, point, prelude::*, px, rgb, size};
use yebisu_parity::map::{Drawn, MapPane, MapSpec, Mark, TabMap, spoken};

const SPEC: MapSpec = MapSpec::MINI;
/// How much of its ink a pane that a zoomed one covers keeps.
const COVERED: f32 = 0.45;

/// A pane's colour: red while it waits for the person or failed, the accent
/// for the focused pane of the tab on the screen, else slate.
fn ink(pane: &MapPane, current: bool) -> u32 {
    match pane.mark {
        Mark::NeedsYou | Mark::Error => color::RED,
        _ if pane.focused && current => color::ACCENT,
        _ if pane.focused => color::MUTED,
        _ => color::SLATE,
    }
}

/// The colour of a number that stands for several panes.
pub(super) fn count_ink(mark: Mark) -> u32 {
    match mark {
        Mark::NeedsYou | Mark::Error => color::RED,
        _ => color::MUTED,
    }
}

/// Draws `map`; `current` is the tab on the screen.
pub(crate) fn mini(map: &TabMap, current: bool) -> AnyElement {
    let frame = div()
        .flex_none()
        .w(px(SPEC.width))
        .h(px(SPEC.height))
        .debug_selector(|| "shell-mini-map".into());
    let (count, mark) = match &map.drawn {
        Drawn::Panes(panes) => {
            let quads = panes
                .iter()
                .map(|pane| {
                    let ink = Hsla::from(rgb(ink(pane, current)));
                    let covered = map.zoomed && !pane.focused;
                    let ink = if covered { ink.opacity(COVERED) } else { ink };
                    ((pane.x, pane.y, pane.w, pane.h), ink)
                })
                .collect::<Vec<_>>();
            return frame
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds: Bounds<Pixels>, (), window, _| {
                            for ((x, y, w, h), ink) in quads {
                                let at = bounds.origin + point(px(x), px(y));
                                let pane = Bounds::new(at, size(px(w), px(h)));
                                window.paint_quad(fill(pane, ink).corner_radii(px(metric::LINE)));
                            }
                        },
                    )
                    .size_full(),
                )
                .into_any_element();
        }
        Drawn::TooMany { count, mark } | Drawn::Unknown { count, mark } => (*count, *mark),
    };
    let ink = count_ink(mark);
    frame
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(crate::shell::style::radius::BADGE))
        .border_1()
        .border_color(rgb(ink))
        .text_size(px(text::SMALL))
        .line_height(px(SPEC.height - 2. * metric::LINE))
        .text_color(rgb(ink))
        .child(count.to_string())
        .into_any_element()
}

/// The maps of a space's first tabs at the end of its row, then how many
/// more tabs it has.
pub(crate) fn space_maps(space: &SpaceMaps) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(metric::TIGHT_GAP))
        .debug_selector(|| "sidebar-space-maps".into())
        .children(space.maps.iter().map(|map| mini(map, false)))
        .when(space.more > 0, |maps| {
            maps.child(
                div()
                    .text_size(px(text::SMALL))
                    .text_color(rgb(color::MUTED))
                    .child(format!("+{}", space.more)),
            )
        })
        .into_any_element()
}

/// The map before a tab's name in the tab row.
pub(crate) fn tab_map(index: usize, map: &TabMap, current: bool) -> AnyElement {
    div()
        .id(("shell-tab-map", index))
        .debug_selector(move || format!("shell-tab-map-{index}"))
        .flex_none()
        .aria_label(spoken(map))
        .child(mini(map, current))
        .into_any_element()
}
