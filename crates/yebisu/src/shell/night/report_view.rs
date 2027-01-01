//! The Night Report as drawn: the numbers with their names, one block per
//! task whose every sentence opens its evidence, and beside or below them the
//! night of each terminal, what was not recorded and how fresh the copy is.
use super::{
    cover::{self, Area},
    parts::{self, Glyph},
    period::Period,
    report::{Group, Headline, groups, headline},
    status::{self, Tone},
    words::{self, Zone},
};
use crate::{
    app::Smoke,
    qa_ax::{self, ids},
    recordings::{Night, state::Shelf},
    shell::{
        style::{color, metric, radius, text, tint, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Context, Div, ElementId, Rgba, Role, SharedString, div, prelude::*, px, rgb,
};
use std::{rc::Rc, sync::Arc};
use yebisu_recall::{
    model::{Moment, TerminalUid},
    report::{Outcome, Report, Row, Statement},
};

/// The width of the column with the numbers.
const NUMBER: f32 = 36.;
/// The second column of a wide window.
const SIDE_COLUMN: f32 = 440.;
/// A block is no wider than its sentences can be read at a glance.
const MAIN_COLUMN: f32 = 860.;
/// Names after a number; the blocks below have them all.
const NAMES: usize = 16;
const TIME: f32 = 48.;
/// Above the first group in the scrolled column: the period and the numbers.
const BEFORE_GROUPS: usize = 2;

impl Smoke {
    pub(super) fn report_refresh(&self, cx: &mut Context<Self>) -> AnyElement {
        parts::icon("night-refresh", Glyph::Refresh, "Ask the hosts again")
            .on_click(cx.listener(|this, _, _, cx| {
                this.ask_for_report(true);
                cx.notify();
            }))
            .children(qa_ax::mark(ids::NIGHT_REFRESH, "Refresh"))
            .into_any_element()
    }

    pub(super) fn render_report(&mut self, area: Area, cx: &mut Context<Self>) -> AnyElement {
        let night = self.shell.night.report.night.clone();
        let top = self.report_top(night.as_deref(), area, cx);
        // Zeros are news; without any report they would be made up.
        let Some(night) = night.filter(|night| answered(night)) else {
            return div()
                .id("night-report")
                .debug_selector(|| "night-report".into())
                .size_full()
                .p(px(area.side()))
                .child(top)
                .child(self.report_copies(None, cx))
                .into_any_element();
        };
        let report = &night.joined;
        let mut main = vec![top, self.report_numbers(report, cx)];
        for group in groups(report) {
            main.push(self.report_group(&night, &group, area, cx));
        }
        main.push(report_foot(report));
        let side = vec![
            self.report_lanes(&night, cx),
            self.report_missing(report),
            self.report_copies(Some(&night), cx),
        ];
        let view = &self.shell.night.report;
        let column = |id: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .h_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(metric::GAP))
                .p(px(area.side()))
                .overflow_y_scroll()
        };
        if !area.wide() {
            return column("night-report")
                .track_scroll(view.main.handle())
                .children(main)
                .children(side)
                .child(view.main.thumb())
                .into_any_element();
        }
        div()
            .size_full()
            .flex()
            .child(
                column("night-report")
                    .flex_1()
                    .track_scroll(view.main.handle())
                    .children(
                        main.into_iter()
                            .map(|part| div().w_full().max_w(px(MAIN_COLUMN)).child(part)),
                    )
                    .child(view.main.thumb()),
            )
            .child(
                column("night-side")
                    .w(px(SIDE_COLUMN))
                    .flex_shrink_0()
                    .border_l_1()
                    .border_color(rgb(color::RAISED))
                    .track_scroll(view.side.handle())
                    .children(side)
                    .child(view.side.thumb()),
            )
            .into_any_element()
    }

    /// The period, what to choose instead, and what the numbers lack.
    fn report_top(&self, night: Option<&Night>, area: Area, cx: &mut Context<Self>) -> AnyElement {
        let state = &self.shell.night;
        let (zone, now) = (state.zone, state.now());
        let asked = state.report.asked.unwrap_or((now, now));
        let shown = night
            .filter(|night| answered(night))
            .map_or(asked, |night| (night.joined.from, night.joined.to));
        let mut chips = div().flex().flex_wrap().gap_x(px(metric::INLINE_GAP));
        for (index, period) in Period::ALL.into_iter().enumerate() {
            chips = chips.child(
                parts::chip(
                    ("night-period", index),
                    period.label(),
                    period == state.report.period,
                )
                .debug_selector(move || format!("night-period-{index}"))
                .on_click(cx.listener(move |this, _, _, cx| this.choose_period(period, cx)))
                .children(period_mark(period)),
            );
        }
        let mut about = Vec::new();
        if state.report.period == Period::LastNight && state.diary.used.knows(now) {
            about.push("Since you last used yebisu".to_owned());
        }
        if let Some(night) = night {
            about.extend(night.hosts.iter().filter_map(|host| {
                let at = host.report.as_ref().and(host.received_at)?;
                Some(format!(
                    "{} as of {}",
                    words::clean(&host.name),
                    zone.near(at, now)
                ))
            }));
        }
        let asking = night.is_some_and(|night| night.hosts.iter().any(|host| host.asking));
        let warnings = status::warnings(&state.state, night, asked, now, zone);
        let period = div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(
                div()
                    .id("night-shown-period")
                    .role(Role::Heading)
                    .text_points(text::PAGE_TITLE)
                    .font_weight(weight::SEMIBOLD)
                    .child(zone.period(shown.0, shown.1)),
            )
            .when(!about.is_empty(), |period| {
                period.child(
                    div()
                        .text_points(text::SECONDARY)
                        .text_color(rgb(color::MUTED))
                        .child(about.join(" · ")),
                )
            });
        div()
            .flex()
            .flex_col()
            .gap(px(metric::TIGHT_GAP))
            .child(
                div()
                    .flex()
                    .when(!area.wide(), |row| row.flex_col())
                    .when(area.wide(), |row| row.items_center().justify_between())
                    .gap(px(metric::TIGHT_GAP))
                    .child(period)
                    .child(chips),
            )
            .children(asking.then(|| parts::note("Asking the hosts for this period…", Tone::Busy)))
            .children(
                warnings
                    .into_iter()
                    .map(|words| parts::note(words, Tone::Bad)),
            )
            .into_any_element()
    }

    /// The headline: each number, what it counts, and whose it is.
    fn report_numbers(&self, report: &Report, cx: &mut Context<Self>) -> AnyElement {
        let groups = groups(report);
        let mut card = card("night-numbers").debug_selector(|| "night-numbers".into());
        let names = &self.shell.night.report.names;
        for (index, line) in headline(report, names).into_iter().enumerate() {
            let target = groups
                .iter()
                .position(|group| group.outcome == line.outcome && group.unknown == line.unknown);
            card = card.child(number_row(index, &line, target, cx));
        }
        let counts = &report.counts;
        let mut facts = vec![
            words::many(counts.terminals, "terminal"),
            words::many(counts.commits, "commit"),
            words::many(counts.pull_requests, "pull request"),
        ];
        if counts.unwatched == 0 && !report.supervisors.is_empty() {
            facts.push("supervision never stopped for 30 minutes or more".into());
        }
        let gaps = words::gaps(report);
        card.child(
            div()
                .py(px(metric::TIGHT_GAP))
                .px(px(metric::INSET))
                .text_color(rgb(color::MUTED))
                .child(facts.join(" · ")),
        )
        .child(
            div()
                .id("night-gaps")
                .px(px(metric::INSET))
                .pb(px(metric::TIGHT_GAP))
                .child(match gaps {
                    Some(gaps) => parts::note(gaps, Tone::Bad),
                    None => parts::note("No gap in the recording", Tone::Good),
                }),
        )
        .into_any_element()
    }

    fn report_group(
        &self,
        night: &Night,
        group: &Group,
        area: Area,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = parts::outcome_ink(group.outcome, group.unknown);
        let count = group.rows.len();
        let mut part = div().flex().flex_col().gap(px(metric::INLINE_GAP)).child(
            parts::heading(
                format!(
                    "{} · {count}{}",
                    words::heading(group.outcome, group.unknown),
                    if count > 1 {
                        words::order(group.outcome)
                    } else {
                        ""
                    },
                ),
                ink,
            )
            .id(("night-group", group.rows.start))
            .role(Role::Heading),
        );
        for index in group.rows.clone() {
            if let Some(row) = night.joined.rows.get(index) {
                part = part.child(self.report_block(night, index, row, area, cx));
            }
        }
        part.into_any_element()
    }

    /// One task: its name, whose it is and when, and its facts.
    fn report_block(
        &self,
        night: &Night,
        index: usize,
        row: &Row,
        area: Area,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let zone = self.shell.night.zone;
        let ink = parts::outcome_ink(row.outcome, row.is_unknown());
        let names = &self.shell.night.report.names;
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
            whose.push(format!("not recorded after {}", zone.clock(since)));
        }
        let mut block = card(("night-task", index))
            .debug_selector(move || format!("night-task-{index}"))
            .child(
                div()
                    .px(px(metric::INSET))
                    .pt(px(metric::ROW_GAP))
                    .pb(px(metric::TIGHT_GAP))
                    .flex()
                    .items_start()
                    .gap(px(metric::ROW_GAP))
                    .child(div().pt(px(6.)).child(parts::dot(ink)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_points(text::NAME)
                                    .font_weight(weight::BOLD)
                                    .line_clamp(2)
                                    .child(words::clean(&row.task)),
                            )
                            .when(!whose.is_empty(), |name| {
                                name.child(
                                    div()
                                        .text_points(text::SECONDARY)
                                        .text_color(rgb(color::MUTED))
                                        .child(whose.join(" · ")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_points(text::SECONDARY)
                            .text_color(rgb(color::MUTED))
                            .child(words::when(row, zone)),
                    ),
            );
        for (number, statement) in row.facts.iter().enumerate() {
            let id = (index, number);
            let mut line = fact_row(id, row, statement, zone, area.compact, cx);
            if self.shell.night.report.chosen == Some(id) {
                let view = &self.shell.night.report;
                let reveal = Rc::clone(&view.reveal);
                line = line
                    .bg::<Rgba>(tint::CURRENT_ROW.into())
                    .child(cover::in_view(view.main.handle().clone(), reveal));
            }
            block = block.child(line);
        }
        block.pb(px(metric::TIGHT_GAP / 2.)).into_any_element()
    }

    /// The stretches that were not recorded, each with its reason.
    fn report_missing(&self, report: &Report) -> AnyElement {
        let zone = self.shell.night.zone;
        if report.missing.is_empty() {
            return div().into_any_element();
        }
        let names = &self.shell.night.report.names;
        let mut list = card("night-missing").py(px(metric::TIGHT_GAP));
        for one in &report.missing {
            let (what, whose) = words::missing(one, &|uid| names.whole(uid), zone);
            list = list.child(
                div()
                    .px(px(metric::INSET))
                    .py(px(metric::TIGHT_GAP))
                    .flex()
                    .flex_col()
                    .child(what)
                    .child(
                        div()
                            .text_points(text::SECONDARY)
                            .text_color(rgb(color::MUTED))
                            .child(whose),
                    ),
            );
        }
        section("NOT RECORDED", color::YELLOW, list)
    }

    /// How fresh the copy is, host by host.
    fn report_copies(&self, night: Option<&Night>, cx: &mut Context<Self>) -> AnyElement {
        let view = &self.shell.night;
        let (zone, now) = (view.zone, view.now());
        let mut list = card("night-copies").py(px(metric::TIGHT_GAP));
        if view.state.hosts.is_empty() {
            list = list.child(
                div()
                    .px(px(metric::INSET))
                    .py(px(metric::TIGHT_GAP))
                    .text_color(rgb(color::MUTED))
                    .child(
                        "No host is saved. Add one under Hosts, then install the recorder there.",
                    ),
            );
        }
        for (index, host) in view.state.hosts.iter().enumerate() {
            let fresh = status::freshness(host, night, now, zone);
            let target: Arc<str> = host.target.as_str().into();
            list = list.child(
                div()
                    .px(px(metric::INSET))
                    .py(px(metric::TIGHT_GAP))
                    .flex()
                    .items_start()
                    .gap(px(metric::ROW_GAP))
                    .child(
                        div()
                            .pt(px(5.))
                            .child(parts::dot(parts::tone_ink(fresh.tone))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .font_weight(weight::BOLD)
                                    .child(words::clean(&host.name)),
                            )
                            .child(fresh.line)
                            .children(fresh.lacks.into_iter().map(|words| {
                                div()
                                    .text_points(text::SECONDARY)
                                    .text_color(rgb(color::YELLOW))
                                    .child(words::sentence(&words))
                            })),
                    )
                    .when(fresh.retry, |row| {
                        row.child(
                            parts::control(
                                ("night-retry", index),
                                format!("Try {} again", host.name),
                            )
                            .debug_selector(move || format!("night-retry-{index}"))
                            .px(px(metric::INSET))
                            .text_color(rgb(color::ACCENT))
                            .child("Try again")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.shell.night.feed.retry(&this.recordings, &target);
                                cx.notify();
                            }))
                            .children(
                                (index == 0)
                                    .then(|| qa_ax::mark(ids::NIGHT_RETRY, "Try again"))
                                    .flatten(),
                            ),
                        )
                    }),
            );
        }
        let used = (view.state.limit_bytes > 0).then(|| {
            div()
                .px(px(metric::INSET))
                .py(px(metric::TIGHT_GAP))
                .text_points(text::SECONDARY)
                .text_color(rgb(color::MUTED))
                .child(format!(
                    "{} of {} used on this iPad",
                    words::bytes(view.state.stored_bytes),
                    words::bytes(view.state.limit_bytes)
                ))
        });
        // Nothing can read the copies without their key: only the owner may
        // give them up.
        let over = (view.state.shelf == Shelf::KeyLost).then(|| {
            div().p(px(metric::INSET)).flex().child(
                parts::button("night-start-over", "Fetch everything again", color::ACCENT)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.shell.night.feed.start_over(&this.recordings);
                        cx.notify();
                    }))
                    .children(qa_ax::mark(ids::NIGHT_START_OVER, "Fetch everything again")),
            )
        });
        section(
            "COPIES ON THIS IPAD",
            color::MUTED,
            list.children(used).children(over),
        )
    }

    /// A touch on a terminal's night opens that moment.
    pub(super) fn open_moment(
        &mut self,
        uid: TerminalUid,
        at: Moment,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.open_player(
            uid,
            crate::recordings::play::Command::Seek(at),
            None,
            window,
            cx,
        );
    }
}

fn answered(night: &Night) -> bool {
    night.hosts.iter().any(|host| host.report.is_some())
}

pub(super) fn card(id: impl Into<ElementId>) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .w_full()
        .flex()
        .flex_col()
        .rounded(px(radius::CARD))
        .bg(rgb(color::SURFACE))
        .border_1()
        .border_color(rgb(color::RAISED))
}

pub(super) fn section(words: &'static str, ink: u32, content: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .child(parts::heading(words, ink))
        .child(content)
        .into_any_element()
}

fn number_row(
    index: usize,
    line: &Headline,
    group: Option<usize>,
    cx: &mut Context<Smoke>,
) -> AnyElement {
    let ink = if line.count == 0 {
        color::MUTED
    } else {
        parts::outcome_ink(line.outcome, line.unknown)
    };
    let label = words::counted(line.outcome, line.unknown, line.count);
    let mut names = line.names.iter().take(NAMES).cloned().collect::<Vec<_>>();
    if line.names.len() > NAMES {
        names.push(format!("and {} more", line.names.len() - NAMES));
    }
    let names = names.join(", ");
    let spoken: SharedString = format!("{} {label}: {names}", line.count).into();
    parts::control(("night-number", index), spoken)
        .debug_selector(move || format!("night-number-{index}"))
        .justify_start()
        .items_start()
        .px(px(metric::INSET))
        .py(px(metric::TIGHT_GAP))
        .gap(px(metric::ROW_GAP))
        .border_b_1()
        .border_color(rgb(color::RAISED))
        .child(
            div()
                .w(px(NUMBER))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .text_points(text::PAGE_TITLE)
                .line_height(px(text::PAGE_TITLE_LINE))
                .font_weight(weight::BOLD)
                .text_color(rgb(ink))
                .child(line.count.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_points(text::SHEET_TITLE)
                        .line_height(px(text::PAGE_TITLE_LINE))
                        .when(line.count == 0, |label| label.text_color(rgb(color::MUTED)))
                        .when(line.count > 0, |label| label.font_weight(weight::SEMIBOLD))
                        .child(label),
                )
                .when(!names.is_empty(), |text| {
                    text.child(div().text_color(rgb(color::MUTED)).child(names))
                }),
        )
        .when_some(group, |row, group| {
            row.on_click(cx.listener(move |this, _, _, cx| {
                this.shell
                    .night
                    .report
                    .main
                    .handle()
                    .scroll_to_top_of_item(BEFORE_GROUPS + group);
                cx.notify();
            }))
        })
        .children(number_mark(line.outcome, line.unknown, label))
        .into_any_element()
}

fn number_mark(outcome: Outcome, unknown: bool, label: &'static str) -> Option<AnyElement> {
    match outcome {
        Outcome::Unwatched => qa_ax::mark(ids::NIGHT_COUNT_UNWATCHED, label),
        Outcome::Waits => qa_ax::mark(ids::NIGHT_COUNT_WAITS, label),
        Outcome::Failed => qa_ax::mark(ids::NIGHT_COUNT_FAILED, label),
        Outcome::Stopped => qa_ax::mark(ids::NIGHT_COUNT_STOPPED, label),
        Outcome::Finished => qa_ax::mark(ids::NIGHT_COUNT_FINISHED, label),
        Outcome::Working if !unknown => qa_ax::mark(ids::NIGHT_COUNT_WORKING, label),
        _ => None,
    }
}

fn period_mark(period: Period) -> Option<AnyElement> {
    match period {
        Period::LastNight => qa_ax::mark(ids::NIGHT_PERIOD_LAST, "Last night"),
        Period::Hours(3) => qa_ax::mark(ids::NIGHT_PERIOD_3, "3 hours"),
        Period::Hours(12) => qa_ax::mark(ids::NIGHT_PERIOD_12, "12 hours"),
        Period::Hours(_) => qa_ax::mark(ids::NIGHT_PERIOD_24, "24 hours"),
    }
}

/// One sentence and its time; the whole row opens the moment that shows it.
fn fact_row(
    id: (usize, usize),
    row: &Row,
    statement: &Statement,
    zone: Zone,
    compact: bool,
    cx: &mut Context<Smoke>,
) -> gpui::Stateful<Div> {
    let said = words::said(&statement.fact, zone);
    let proof = words::proof(&said, &statement.evidence);
    let at = zone.clock(statement.evidence.place.at);
    let spoken = format!(
        "{}: {said}, at {at}. Opens the recording",
        words::clean(&row.task)
    );
    let (task, number) = id;
    parts::control(
        ElementId::Name(format!("night-fact-{task}-{number}").into()),
        spoken,
    )
    .debug_selector(move || format!("night-fact-{task}-{number}"))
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
                    .when(number == 0, |fact| fact.font_weight(weight::MEDIUM))
                    .line_clamp(if compact { 5 } else { 3 })
                    .child(said),
            )
            .children(proof.map(|proof| {
                div()
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::MUTED))
                    .line_clamp(2)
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
        (id == (0, 0))
            .then(|| qa_ax::mark(ids::NIGHT_FACT_FIRST, "First fact"))
            .flatten(),
    )
}

/// What is not listed, so that the reader knows it exists.
fn report_foot(report: &Report) -> AnyElement {
    let counts = &report.counts;
    let mut lines = Vec::new();
    for one in &report.supervisors {
        let counts = &one.counts;
        let mut line = format!(
            "{}: {}, {} wait, {} failed, {} stopped, {} finished, {} still working",
            words::clean(&one.terminal),
            words::many(counts.terminals, "helper"),
            counts.waits,
            counts.failed,
            counts.stopped,
            counts.finished,
            counts.working,
        );
        if counts.unknown > 0 {
            line.push_str(&format!(", {} not known", counts.unknown));
        }
        lines.push(line);
    }
    if counts.unlisted > 0 {
        lines.push(format!(
            "{} not listed",
            words::many(counts.unlisted, "small command")
        ));
    }
    if report.omitted > 0 {
        lines.push(format!(
            "{} not shown: the report would be too long. The counts include them",
            words::many(report.omitted, "more task")
        ));
    }
    if report.dropped > 0 {
        lines.push(format!(
            "{} left out: the recording did not show their evidence",
            words::many(report.dropped, "task")
        ));
    }
    div()
        .flex()
        .flex_col()
        .gap(px(metric::TIGHT_GAP))
        .text_color(rgb(color::MUTED))
        .children(lines)
        .into_any_element()
}
