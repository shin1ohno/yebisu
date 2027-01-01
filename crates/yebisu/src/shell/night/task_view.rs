//! The block of a task as drawn: its name, whose it is and when, and under it a few
//! lines, or each of its sentences once it is open. Every line opens the moment that
//! shows it.
use super::{
    cover::{self, Area},
    parts::{self, Glyph},
    report_view::{MAIN_COLUMN, SIDE_COLUMN, card},
    told::{Key, Sentence},
    words,
};
use crate::{
    app::Smoke,
    qa_ax::{self, ids},
    recordings::Night,
    shell::{
        style::{color, metric, text, tint, weight},
        text_size::{TextPoints as _, drawn},
    },
};
use gpui::{AnyElement, Context, Div, ElementId, Rgba, div, prelude::*, px, rgb};
use std::{rc::Rc, sync::Arc};
use yebisu_recall::report::Row;

/// The column of the times.
const TIME: f32 = 48.;
/// Text lines of a sentence in a closed block. The first one says why the task stands
/// as it does, and a question has its choices.
const FIRST: usize = 5;
const LINES: usize = 3;
/// How wide a letter is on the average, for its size; a Japanese one is two columns.
const COLUMN: f32 = 0.52;
/// Columns that stay empty at the end of a line, for words are not broken.
const LOST: usize = 4;

/// Columns of text in one line of a block.
fn columns(area: Area) -> usize {
    let window = f32::from(area.bounds.size.width) - 2. * area.side();
    let block = if area.wide() {
        (window - SIDE_COLUMN).min(MAIN_COLUMN)
    } else {
        window
    };
    let beside = metric::INSET
        + metric::DOT
        + 3. * metric::ROW_GAP
        + TIME
        + parts::GLYPH
        + metric::SMALL_INSET
        + 2. * metric::LINE;
    let letter = f32::from(drawn(text::BASE)) * COLUMN;
    ((block - beside) / letter).max(0.) as usize
}

/// A line of a block: the sentence, as much of it as is shown, and whether that is
/// all.
type Line<'a> = (&'a Sentence, String, bool);

impl Smoke {
    /// One task: its name, whose it is and when, and what there is to say about it.
    pub(super) fn report_block(
        &self,
        night: &Night,
        index: usize,
        row: &Row,
        area: Area,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let zone = self.shell.night.zone;
        let view = &self.shell.night.report;
        let words = Arc::clone(&view.words);
        let Some(told) = words.tasks.get(index) else {
            return div().into_any_element();
        };
        let open = self.is_task_open(index);
        let columns = columns(area).saturating_sub(LOST);
        let closed = told.shown(false).iter().enumerate().map(|(at, one)| {
            let lines = match at == 0 && one.is_single() {
                true => FIRST,
                false => LINES,
            };
            let (said, whole) = one.cut(columns * lines);
            (one, said, whole)
        });
        let closed: Vec<Line<'_>> = closed.collect();
        let hides = told.whole.len() > closed.len() || closed.iter().any(|(.., whole)| !whole);
        let lines = if open {
            let whole = told.whole.iter();
            whole.map(|one| (one, one.whole(), true)).collect()
        } else {
            closed
        };
        let whose = self.whose(night, row, told.again.as_deref());
        let more = hides.then_some((told.whole.len(), open));
        let mut block = card(("night-task", index))
            .debug_selector(move || format!("night-task-{index}"))
            .child(task_head(
                index,
                row,
                &whose,
                words::when(row, zone),
                more,
                cx,
            ));
        for (number, line) in lines.iter().enumerate() {
            let id = (index, line.0.key);
            let time = zone.clock(line.0.at());
            let mut drawn = sentence_row(id, number == 0, row, line, time, open, cx);
            if view.chosen == Some(id) {
                let reveal = Rc::clone(&view.reveal);
                drawn = drawn
                    .bg::<Rgba>(tint::CURRENT_ROW.into())
                    .child(cover::in_view(view.main.handle().clone(), reveal));
            }
            block = block.child(drawn);
        }
        block.pb(px(metric::TIGHT_GAP / 2.)).into_any_element()
    }

    /// The line under a task's name.
    fn whose(&self, night: &Night, row: &Row, again: Option<&str>) -> String {
        let names = &self.shell.night.report.words.names;
        let mut whose = Vec::new();
        if row.terminal != row.task {
            whose.push(names.whole(row.uid));
        }
        if !row.program.is_empty() && row.program != row.task {
            whose.push(words::clean(&row.program));
        }
        if let Some(under) = row.under {
            whose.push(format!("under {}", names.whole(under)));
        }
        if night.hosts.len() > 1
            && let Some(host) = night.host_of(row.uid)
        {
            whose.push(words::clean(&host.name));
        }
        if row.commits > 1 {
            whose.push(words::many(row.commits, "commit"));
        }
        if let Some(since) = row.unknown_since {
            let since = self.shell.night.zone.clock(since);
            whose.push(format!("not recorded after {since}"));
        }
        whose.extend(again.map(str::to_owned));
        whose.join(" · ")
    }
}

/// The head of a block. Where the block hides something, a touch on it shows all;
/// `more` is how many sentences there are and whether they are shown.
fn task_head(
    index: usize,
    row: &Row,
    whose: &str,
    when: String,
    more: Option<(usize, bool)>,
    cx: &mut Context<Smoke>,
) -> AnyElement {
    let ink = parts::outcome_ink(row.outcome, row.is_unknown());
    let task = words::clean(&row.task);
    let does = more.map(|(count, open)| match (count, open) {
        (_, true) => "Less".to_owned(),
        (1, false) => "All of it".to_owned(),
        (count, false) => format!("All {count}"),
    });
    let time = div()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .items_end()
        .text_points(text::SECONDARY)
        .child(div().text_color(rgb(color::MUTED)).child(when.clone()))
        .children(does.zip(more).map(|(does, (_, open))| {
            let glyph = if open { Glyph::Fold } else { Glyph::Unfold };
            div()
                .flex()
                .items_center()
                .gap(px(metric::TIGHT_GAP / 2.))
                .text_color(rgb(color::ACCENT))
                .child(does)
                .child(glyph.draw(color::ACCENT))
        }));
    let name = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            div()
                .text_points(text::NAME)
                .font_weight(weight::BOLD)
                .line_clamp(2)
                .child(task.clone()),
        )
        .when(!whose.is_empty(), |name| {
            name.child(
                div()
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::MUTED))
                    .child(whose.to_owned()),
            )
        });
    let line = |head: gpui::Stateful<Div>| {
        head.px(px(metric::INSET))
            .pt(px(metric::ROW_GAP))
            .pb(px(metric::TIGHT_GAP))
            .flex()
            .justify_start()
            .items_start()
            .gap(px(metric::ROW_GAP))
            .child(div().pt(px(6.)).child(parts::dot(ink)))
            .child(name)
            .child(time)
    };
    let id = ElementId::from(("night-more", index));
    let Some((count, open)) = more else {
        return line(div().id(id)).into_any_element();
    };
    let what = match (count, open) {
        (_, true) => "Shows less".to_owned(),
        (1, false) => "Shows all of it".to_owned(),
        (count, false) => format!("Shows all {count} sentences"),
    };
    line(parts::control(
        id,
        format!("{task}, {whose}, {when}. {what}"),
    ))
    .debug_selector(move || format!("night-more-{index}"))
    .aria_expanded(open)
    .hover(|head| head.bg(rgb(color::RAISED)))
    .on_click(cx.listener(move |this, _, _, cx| this.open_task(index, !open, cx)))
    .into_any_element()
}

/// One sentence and its time; the whole row opens the moment that shows it.
fn sentence_row(
    id: (usize, Key),
    first: bool,
    row: &Row,
    (sentence, said, _): &Line<'_>,
    at: String,
    open: bool,
    cx: &mut Context<Smoke>,
) -> gpui::Stateful<Div> {
    let task = words::clean(&row.task);
    let spoken = format!("{task}: {said}, at {at}. Opens the recording");
    let name = id.1.selector(id.0);
    parts::control(ElementId::Name(name.clone().into()), spoken)
        .debug_selector(move || name)
        .justify_start()
        .gap(px(metric::ROW_GAP))
        .pl(px(metric::INSET + metric::DOT + metric::ROW_GAP))
        .pr(px(metric::SMALL_INSET))
        .py(px(metric::TIGHT_GAP))
        .hover(|row| row.bg(rgb(color::RAISED)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .when(first, |fact| fact.font_weight(weight::MEDIUM))
                        .child(said.clone()),
                )
                .children(sentence.proof.clone().map(|proof| {
                    div()
                        .text_points(text::SECONDARY)
                        .text_color(rgb(color::MUTED))
                        .when(!open, |proof| proof.line_clamp(2))
                        .child(proof)
                })),
        )
        .child(
            div()
                .w(px(TIME))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .text_points(text::SECONDARY)
                .text_color(rgb(color::ACCENT))
                .child(at),
        )
        .child(Glyph::Open.draw(color::MUTED))
        .on_click(cx.listener(move |this, _, window, cx| this.open_fact(id, window, cx)))
        .children(
            (first && id.0 == 0)
                .then(|| qa_ax::mark(ids::NIGHT_FACT_FIRST, "First fact"))
                .flatten(),
        )
}
