//! Find in every open terminal (issue 1633), from the find bar's All.
//! Only that tap reads the other terminals: those of each connected Herdr 2,
//! by its own connection. A Herdr 1 daemon searches only the pane it draws,
//! so its host is named as not searched. A row opens its terminal with the
//! same search in it; nothing is kept once the list closes.
use crate::{
    app::Smoke,
    core::{
        Command,
        find_all::{AskAll, Entry, Outcome, Report},
    },
    shell::{
        HerdrKind,
        herdr2_frame::{session, sidebar::CoreRow},
        menu_hover::MenuHover as _,
        same_host::Folds,
        style::{color, metric, radius, shadow, text, tint},
        text_size::TextPoints as _,
    },
    terminal_view::TerminalView,
};
use gpui::{prelude::*, *};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const WIDTH: f32 = 440.;
const MAX_HEIGHT: f32 = 360.;
/// Stands for a match while Settings › Display hides the terminals' text.
const HIDDEN: &str = "Text hidden";
/// How long the terminal of a chosen row may take to open.
const JUMP: Duration = Duration::from_secs(10);

/// The connection a row was found on; a later one refuses the row.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Source {
    host: String,
    boot: String,
    generation: u64,
    session: String,
}

#[derive(Clone, Debug)]
struct Row {
    source: Source,
    entry: Entry,
    space: String,
}

pub(crate) struct Everywhere {
    query: String,
    waiting: Vec<(Source, Arc<Report>)>,
    found: Vec<Row>,
    /// Terminals and hosts that were not searched, by name.
    missed: Vec<String>,
    selected: usize,
}

/// The search to repeat in a chosen row's terminal once it is drawn.
#[derive(Clone, Debug)]
pub(crate) struct Jump {
    host: String,
    address: String,
    query: String,
    until: Instant,
}

impl Everywhere {
    pub(crate) fn step(&mut self, down: bool) {
        let last = self.found.len().saturating_sub(1);
        self.selected = if down {
            (self.selected + 1).min(last)
        } else {
            self.selected.saturating_sub(1)
        };
    }

    #[cfg(test)]
    pub(crate) fn lines(&self) -> Vec<(String, String, String, u64)> {
        let lines = self
            .found
            .iter()
            .filter_map(|row| match &row.entry.outcome {
                Outcome::Found { total, line } => Some((
                    row.source.host.clone(),
                    row.entry.address.clone(),
                    line.clone(),
                    *total,
                )),
                Outcome::NotSearched => None,
            });
        lines.collect()
    }

    #[cfg(test)]
    pub(crate) fn missed(&self) -> &[String] {
        &self.missed
    }

    pub(crate) fn finished(&self) -> bool {
        self.waiting.is_empty()
    }

    fn summary(&self) -> Option<String> {
        if !self.finished() {
            return Some("Searching…".into());
        }
        self.found.is_empty().then(|| "No matches".into())
    }
}

impl Smoke {
    /// All is offered while a Herdr 2 connection can be read.
    pub(crate) fn can_find_everywhere(&self) -> bool {
        let mut views = self.board.terminals(&self.terminal);
        views.any(|view| view.core.is_some() && view.live.connected)
    }

    /// Another address of the same machine is searched and shows the same
    /// session, or this one has no connection to miss (herdr-app#1987).
    fn searched_over_the_lead(&self, folds: &Folds, view: &TerminalView) -> bool {
        let host = view.reconnect.target.as_str();
        if !view.live.connected {
            return folds.covers(host);
        }
        let session = |view: &TerminalView| view.core.as_ref().map(|core| core.name().to_owned());
        let lead = folds.lead(host, view.herdr_kind());
        lead != host
            && (self.terminal_for(lead, view.herdr_kind()))
                .is_some_and(|lead| session(lead) == session(view))
    }

    pub(crate) fn find_everywhere(&mut self, cx: &mut Context<Self>) {
        let query = match &self.find {
            Some(bar) if !bar.search.query.is_empty() => bar.search.query.clone(),
            _ => return,
        };
        let mut list = Everywhere {
            query,
            waiting: Vec::new(),
            found: Vec::new(),
            missed: Vec::new(),
            selected: 0,
        };
        let folds = self.same_host_folds();
        for view in self.board.terminals(&self.terminal) {
            let host = &view.reconnect.target;
            if self.searched_over_the_lead(&folds, view) {
                continue;
            }
            let name = || self.setup.host_name(host).display().to_owned();
            if !view.live.connected {
                if !host.is_empty() {
                    list.missed.push(format!("{} (not connected)", name()));
                }
                continue;
            }
            let Some(core) = &view.core else {
                list.missed.push(format!("{} (Herdr 1)", name()));
                continue;
            };
            let report = Arc::new(Report::default());
            let ask = AskAll {
                query: list.query.clone(),
                report: Arc::downgrade(&report),
            };
            let boot = crate::board::snapshot(&view.live).map(|shown| shown.boot_id.clone());
            match (boot, core.send(Command::FindAll(ask))) {
                (Some(boot), Ok(())) => {
                    let source = Source {
                        host: host.clone(),
                        boot,
                        generation: view.link.generation,
                        session: core.name().to_owned(),
                    };
                    list.waiting.push((source, report));
                    // One connection serves one session of the host.
                    let sessions = core.sessions(view.live.input_epoch);
                    let others = sessions.iter().filter(|row| row.name != core.name());
                    let others = others.count();
                    if others > 0 {
                        let noun = if others == 1 { "session" } else { "sessions" };
                        list.missed
                            .push(format!("{others} other {noun} on {}", name()));
                    }
                }
                _ => list.missed.push(name()),
            }
        }
        if let Some(bar) = &mut self.find {
            bar.set_everywhere(Some(list), cx);
        }
        cx.notify();
    }

    /// Takes the answers in. A list of another query is closed.
    pub(crate) fn poll_find_everywhere(&mut self, cx: &mut Context<Self>) {
        let Some(bar) = &mut self.find else {
            return;
        };
        let Some(list) = &mut bar.everywhere else {
            return;
        };
        if list.query != bar.search.query {
            bar.set_everywhere(None, cx);
            cx.notify();
            return;
        }
        let mut arrived = Vec::new();
        let mut lost = Vec::new();
        let views = || self.board.terminals(&self.terminal);
        list.waiting.retain(|(source, report)| {
            let alive = views().any(|view| {
                view.live.connected
                    && view.reconnect.target == source.host
                    && view.link.generation == source.generation
            });
            // The end is read with the last entries, never before them.
            let Some((entries, done)) = report.take() else {
                return true;
            };
            arrived.extend(entries.into_iter().map(|entry| (source.clone(), entry)));
            if !alive && !done {
                lost.push(source.host.clone());
            }
            alive && !done
        });
        if arrived.is_empty() && lost.is_empty() && !list.finished() {
            return;
        }
        for (source, entry) in arrived {
            let host = self.setup.host_name(&source.host).display().to_owned();
            if entry.outcome == Outcome::NotSearched {
                list.missed.push(format!("{} on {host}", entry.label));
                continue;
            }
            let view = views().find(|view| {
                view.reconnect.target == source.host && view.link.generation == source.generation
            });
            let space = view.and_then(|view| {
                let sessions = view.core.as_ref()?.sessions(view.live.input_epoch);
                let shown = sessions.iter().find(|row| row.name == source.session)?;
                session::space_name(shown, &entry.address)
            });
            let space = space.map_or_else(|| host.clone(), |space| format!("{space} · {host}"));
            list.found.push(Row {
                source,
                entry,
                space,
            });
        }
        for host in lost {
            let host = self.setup.host_name(&host).display().to_owned();
            list.missed.push(host);
        }
        cx.notify();
    }

    /// Opens the terminal of row `index`, or the selected one, and searches it.
    pub(crate) fn open_found(
        &mut self,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let list = self.find.as_ref().and_then(|bar| bar.everywhere.as_ref());
        let chosen = list.and_then(|list| {
            let row = list.found.get(index.unwrap_or(list.selected))?;
            Some((row.clone(), list.query.clone()))
        });
        let Some((row, query)) = chosen else {
            return;
        };
        self.close_find(window, cx);
        let (source, address) = (row.source, row.entry.address);
        let identity = session::pane_identity(&source.session, &address);
        let opened = self.open_herdr2_row(
            &source.host,
            &source.boot,
            source.generation,
            CoreRow::Agent(identity),
            cx,
        );
        match opened {
            Ok(()) => {
                self.find_jump = Some(Jump {
                    host: source.host,
                    address,
                    query,
                    until: Instant::now() + JUMP,
                });
            }
            Err(error) => self.terminal.live.status = error.to_string(),
        }
        cx.notify();
    }

    /// Called from every draw: repeats the search of a chosen row once its
    /// terminal has the focus. Anything else the person does first ends it.
    pub(crate) fn schedule_find_jump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(jump) = &self.find_jump else {
            return;
        };
        if jump.until < Instant::now()
            || self.find.is_some()
            || self.input_modal()
            || self.terminal.reconnect.target != jump.host
            || self.terminal.herdr_kind() != HerdrKind::Herdr2
        {
            self.find_jump = None;
            return;
        }
        let shown = crate::board::snapshot(&self.terminal.live)
            .and_then(|shown| shown.focused_pane_id.as_deref());
        if shown != Some(jump.address.as_str()) || !crate::find_view::available(&self.terminal) {
            return;
        }
        let query = jump.query.clone();
        self.find_jump = None;
        cx.defer_in(window, move |this, window, cx| {
            this.open_find(window, cx);
            let Some(bar) = &mut this.find else {
                return;
            };
            bar.field.update(cx, |field, cx| {
                field.replace_text_in_range(None, &query, window, cx);
            });
            this.poll_find(cx);
        });
    }

    /// The number and the line drawn for `outcome`. The line is a terminal's
    /// text, which Settings › Display can hide.
    fn shown_match(&self, outcome: &Outcome) -> (u64, String) {
        match outcome {
            Outcome::Found { total, .. } if self.terminal_look.text_hidden => {
                (*total, HIDDEN.into())
            }
            Outcome::Found { total, line } => (*total, line.clone()),
            Outcome::NotSearched => (0, String::new()),
        }
    }

    /// The list under the find bar.
    pub(crate) fn render_everywhere(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let list = self.find.as_ref()?.everywhere.as_ref()?;
        let muted = |text: String| {
            div()
                .px(px(metric::SIDE))
                .py(px(metric::MENU_PADDING))
                .text_points(text::SECONDARY)
                .text_color(rgb(color::MUTED))
                .child(text)
        };
        let rows = list.found.iter().enumerate().map(|(index, row)| {
            let (total, line) = self.shown_match(&row.entry.outcome);
            let title = format!("{} · {}", row.entry.label, row.space);
            div()
                .id(("find-everywhere-row", index))
                .debug_selector(move || format!("find-everywhere-row-{index}"))
                .role(Role::Button)
                .aria_label(format!("{title}, {line}"))
                .min_h(px(metric::TOUCH))
                .px(px(metric::SIDE))
                .py(px(metric::MENU_PADDING))
                .flex()
                .items_center()
                .gap(px(metric::INLINE_GAP))
                .when(index == list.selected, |row| {
                    row.bg(Rgba::from(tint::SELECTED))
                })
                .menu_hover(true)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(line))
                        .child(
                            div()
                                .truncate()
                                .text_points(text::SECONDARY)
                                .text_color(rgb(color::MUTED))
                                .child(title),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(rgb(color::MUTED))
                        .child(total.to_string()),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_found(Some(index), window, cx);
                }))
        });
        let missed = (!list.missed.is_empty())
            .then(|| muted(format!("Not searched: {}", list.missed.join(", "))));
        Some(
            deferred(
                div()
                    .id("find-everywhere")
                    .debug_selector(|| "find-everywhere".into())
                    .role(Role::List)
                    .absolute()
                    .right_0()
                    .top(px(crate::layout::FIND_BAR_HEIGHT))
                    .w(px(WIDTH))
                    .max_w_full()
                    .max_h(px(MAX_HEIGHT))
                    .overflow_y_scroll()
                    .occlude()
                    .rounded(radius::of(radius::POPOVER))
                    .bg(rgb(color::RAISED))
                    .text_color(rgb(color::TEXT))
                    .shadow(vec![shadow::POPOVER.box_shadow()])
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(rows)
                    .children(list.summary().map(muted))
                    .children(missed),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
#[path = "everywhere_tests.rs"]
mod tests;
