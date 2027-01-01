//! The night of every terminal, one lane each over the same hours. A touch on
//! a lane opens that terminal at the moment touched.
use super::{
    names::Name,
    report_view::{card, section},
    scrub::Track,
    words::Zone,
};
use crate::{
    app::Smoke,
    recordings::Night,
    shell::{
        style::{color, metric, text},
        text_size::{TextPoints as _, drawn},
    },
};
use gpui::{
    AnyElement, App, BorderStyle, Bounds, ClickEvent, Context, Pixels, Role, TextAlign, TextRun,
    Window, canvas, div, fill, outline, point, prelude::*, px, rgb, rgba, size,
};
use std::{cell::Cell, rc::Rc};
use yebisu_recall::{
    model::Moment,
    report::{Lane, State},
};

/// The names' column.
const NAME: f32 = 124.;
const AXIS: f32 = 20.;
const HOUR_MS: u64 = 3_600_000;
/// Between two hours written on the axis; the one at the end is moved in.
const HOUR_LABEL: f32 = 52.;
/// Helpers stand below their supervisor, this far in.
const UNDER: f32 = 12.;
/// Lanes drawn at most; the search and the blocks reach every terminal.
const MAX_LANES: usize = 200;
/// The alpha inside a hollow stretch.
const HOLLOW: u32 = 0x40;

/// How a stretch looks: its colour, as the sidebar's dots, and its height in
/// points. Waiting and failed share their colour there; here a failed one is
/// hollow ([`paint_block`]).
fn look(state: State) -> (u32, f32) {
    match state {
        State::Working => (color::YELLOW, 14.),
        State::Waits | State::Failed => (color::RED, 22.),
        State::Idle => (color::ACCENT, 6.),
        State::Ended | State::Other => (color::SEPARATOR, 2.),
        State::Gap => (color::MUTED, 14.),
    }
}

fn said(state: State) -> &'static str {
    match state {
        State::Working => "working",
        State::Waits => "waits for you",
        State::Failed => "failed",
        State::Idle => "idle",
        State::Ended => "ended",
        State::Gap => "not recorded",
        State::Other => "unknown",
    }
}

/// The hours to write, `every` so many, so that they do not touch.
fn hours(track: Track, zone: Zone, width: f32) -> Vec<Moment> {
    let whole = track.to.since(track.from);
    if width < HOUR_LABEL || whole == 0 {
        return Vec::new();
    }
    let fits = (width / HOUR_LABEL).floor().max(1.) as u64;
    let every = [1, 2, 3, 6, 12, 24]
        .into_iter()
        .find(|every| whole / (every * HOUR_MS) <= fits)
        .unwrap_or(24);
    // Full hours of the zone, which is not always whole hours from UTC.
    let minute = zone
        .clock(track.from)
        .split_once(':')
        .and_then(|(_, minute)| minute.parse::<u64>().ok())
        .unwrap_or(0);
    let past = track.from.0 % 60_000 + minute * 60_000;
    let mut at = Moment(track.from.0.saturating_sub(past));
    let mut out = Vec::new();
    while at <= track.to && out.len() < 100 {
        let hour = zone
            .clock(at)
            .get(..2)
            .and_then(|hour| hour.parse::<u64>().ok())
            .unwrap_or(0);
        if at >= track.from && hour.is_multiple_of(every) {
            out.push(at);
        }
        at = at.plus(HOUR_MS);
    }
    out
}

/// The night in words, for VoiceOver: the last three stretches.
fn spoken(lane: &Lane, name: &str, zone: Zone) -> String {
    let from = lane.spans.len().saturating_sub(3);
    let last: Vec<String> = lane.spans[from..]
        .iter()
        .map(|span| format!("{} from {}", said(span.0), zone.clock(span.1)))
        .collect();
    format!("{name}: {}", last.join(", "))
}

impl Smoke {
    pub(super) fn report_lanes(&self, night: &Night, cx: &mut Context<Self>) -> AnyElement {
        let report = &night.joined;
        if report.lanes.is_empty() {
            return div().into_any_element();
        }
        let zone = self.shell.night.zone;
        let track = Track::new(report.from, report.to);
        let mut list = card("night-lanes").child(
            div()
                .h(px(AXIS))
                .pl(px(metric::SMALL_INSET + NAME))
                .pr(px(metric::SMALL_INSET))
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, cx| paint_axis(track, zone, bounds, window, cx),
                    )
                    .size_full(),
                ),
        );
        for (index, lane) in report.lanes.iter().take(MAX_LANES).enumerate() {
            let name = self.shell.night.report.words.names.get(lane.uid);
            list = list.child(lane_row(index, lane, name, track, zone, cx));
        }
        let mut legend = div()
            .px(px(metric::SMALL_INSET))
            .py(px(metric::TIGHT_GAP))
            .flex()
            .flex_wrap()
            .gap_x(px(metric::GAP))
            .text_points(text::SMALL)
            .text_color(rgb(color::MUTED));
        for state in [
            State::Working,
            State::Waits,
            State::Failed,
            State::Idle,
            State::Gap,
        ] {
            let (_, high) = look(state);
            legend = legend.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(metric::TIGHT_GAP))
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, (), window, _| paint_block(state, bounds, window),
                        )
                        .w(px(metric::GAP))
                        .h(px(high / 2.)),
                    )
                    .child(said(state)),
            );
        }
        if report.lanes.len() > MAX_LANES {
            legend = legend.child(format!(
                "{} more terminals are not drawn",
                report.lanes.len() - MAX_LANES
            ));
        }
        section(
            "THE NIGHT, TOUCH ANY MOMENT",
            color::MUTED,
            list.child(legend),
        )
    }
}

fn lane_row(
    index: usize,
    lane: &Lane,
    name: Name,
    track: Track,
    zone: Zone,
    cx: &mut Context<Smoke>,
) -> AnyElement {
    let uid = lane.uid;
    let spans = lane.spans.clone();
    let drawn: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::default();
    let measured = Rc::clone(&drawn);
    div()
        .id(("night-lane", index))
        .debug_selector(move || format!("night-lane-{index}"))
        .role(Role::Button)
        .aria_label(spoken(lane, &name.clone().whole(), zone))
        .relative()
        .h(px(metric::TOUCH))
        .px(px(metric::SMALL_INSET))
        .flex()
        .items_center()
        .hover(|row| row.bg(rgb(color::RAISED)))
        .child(
            div()
                .w(px(NAME))
                .pr(px(metric::TIGHT_GAP))
                .when(lane.under.is_some(), |name| name.pl(px(UNDER)))
                .flex_shrink_0()
                .child(
                    div()
                        .truncate()
                        .text_points(text::SECONDARY)
                        .child(name.name),
                )
                .children(name.more.map(|more| {
                    div()
                        .truncate()
                        .text_points(text::SMALL)
                        .text_color(rgb(color::MUTED))
                        .child(more)
                })),
        )
        .child(
            canvas(
                move |bounds, _, _| measured.set(Some(bounds)),
                move |bounds, (), window, _| {
                    for span in &spans {
                        paint_span(*span, track, bounds, window);
                    }
                },
            )
            .flex_1()
            .h_full(),
        )
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            let Some(bar) = drawn.get() else { return };
            let x = event.position().x - bar.left();
            let at = track.moment(f32::from(x) / f32::from(bar.size.width).max(1.));
            this.open_moment(uid, at, window, cx);
        }))
        .children(
            (index == 0)
                .then(|| crate::qa_ax::mark(crate::qa_ax::ids::NIGHT_LANE_FIRST, "First lane"))
                .flatten(),
        )
        .into_any_element()
}

fn paint_span(
    span: yebisu_recall::report::Span,
    track: Track,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) {
    let yebisu_recall::report::Span(state, from, to) = span;
    let (_, high) = look(state);
    let left = bounds.size.width * track.fraction(from);
    let right = bounds.size.width * track.fraction(to);
    if to < track.from || from > track.to {
        return;
    }
    let quad = Bounds::new(
        point(
            bounds.left() + left,
            bounds.top() + (bounds.size.height - px(high)) / 2.,
        ),
        // A stretch of a minute is seen in a night of ten hours.
        size((right - left).max(px(1.5)), px(high)),
    );
    paint_block(state, quad, window);
}

fn paint_block(state: State, bounds: Bounds<Pixels>, window: &mut Window) {
    let (ink, _) = look(state);
    let hollow = match state {
        State::Gap => Some(BorderStyle::Dashed),
        State::Failed => Some(BorderStyle::Solid),
        _ => None,
    };
    if let Some(line) = hollow {
        window.paint_quad(fill(bounds, rgba((ink << 8) | HOLLOW)));
        window.paint_quad(outline(bounds, rgb(ink), line));
    } else {
        window.paint_quad(fill(bounds, rgb(ink)));
    }
}

/// The hours above the lanes; also above the player's time line.
pub(super) fn paint_axis(
    track: Track,
    zone: Zone,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let font = window.text_style().font();
    for at in hours(track, zone, bounds.size.width.into()) {
        let words = zone.clock(at);
        let run = TextRun {
            len: words.len(),
            font: font.clone(),
            color: rgb(color::MUTED).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(words.into(), drawn(text::SMALL), &[run], None);
        let x = bounds.left() + bounds.size.width * track.fraction(at);
        let left = (x - line.width / 2.)
            .min(bounds.right() - line.width)
            .max(bounds.left());
        let _ = line.paint(
            point(left, bounds.top()),
            bounds.size.height,
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }
}

#[cfg(test)]
#[path = "lanes_tests.rs"]
mod tests;
