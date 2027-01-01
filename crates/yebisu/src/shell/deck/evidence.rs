//! What a card is judged by, from the top: why it came back, where the call
//! runs, the lines that deserve a look, and the question in full. Only the
//! last part scrolls. All of it is the host's text, drawn as text.
use super::{tap::Aside, view::Class, words};
use crate::{
    app::Smoke,
    ask::{
        deck::{
            Content, Flag, Item, Same,
            press::{own_words, recommended, shown_words},
            title,
        },
        ledger::State,
        model::{Card, Change},
        now_ms,
        rows::{Heading, Line, Row, Said, Tone},
    },
    qa_ax::ids,
    shell::{
        style::{Tint, color, metric, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Context, FontWeight, Hsla, ListState, SharedString, div, list, prelude::*, px, rgb,
};
use std::time::Instant;

const CODE_SIZE: f32 = 14.;
const PROSE_SIZE: f32 = 15.;
const TITLE_SIZE: f32 = 17.;
/// Marked lines pinned above the question; the rest is counted.
const PINNED: usize = 3;
const NUMBER_WIDTH: f32 = 40.;
/// Removed lines: `RED` is too dark for text on this ground.
const REMOVED: u32 = 0xe0a0a6;

impl Smoke {
    /// Gives the list the rows of the card on the screen, from their top.
    pub(super) fn sync_deck_rows(&mut self, item: Option<&Item>) {
        let Some(visit) = &mut self.shell.deck.visit else {
            return;
        };
        let card = item.and_then(|item| match &item.content {
            Content::Question { card, .. } => Some((item.key.clone(), card.evidence.rows.len())),
            _ => None,
        });
        let armed = self.shell.deck.deck.armed(Instant::now());
        let spelled = armed.map_or(0, |armed| armed.rows().len());
        let of = card.as_ref().map(|(key, _)| (key.clone(), spelled > 0));
        let active = self.shell.deck.deck.draft().active;
        let before = visit.ask_of.replace(active);
        if visit.rows_of == of {
            // The next question of a set is read before it is answered.
            if before != Some(active)
                && spelled == 0
                && let Some(card) = item.and_then(Item::card)
            {
                show_ask(&visit.rows, card, active);
            }
            return;
        }
        let back = match (&visit.rows_of, &of) {
            (Some((was, true)), Some((is, false))) if was == is => visit.card_top.take(),
            (Some((was, false)), Some((is, true))) if was == is => {
                visit.card_top = Some(visit.rows.logical_scroll_top());
                None
            }
            _ => None,
        };
        visit.rows_of = of;
        let count = card.map_or(0, |(_, count)| count);
        visit.rows.reset(if spelled > 0 { spelled } else { count });
        if let Some(top) = back {
            visit.rows.scroll_to(top);
        }
    }

    pub(super) fn deck_evidence(
        &self,
        item: &Item,
        class: Class,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let aside = self.shell.deck.visit.as_ref().and_then(|visit| visit.aside);
        let spelled = self.shell.deck.deck.armed(Instant::now());
        let spelled = spelled.map(|armed| armed.rows().to_vec());
        let body = match (&item.content, item.recommendation()) {
            _ if spelled.as_ref().is_some_and(|rows| !rows.is_empty()) => {
                self.deck_spelled(spelled.unwrap_or_default())
            }
            _ if aside == Some(Aside::Gaps) => {
                message(words::text("answer-deck-gaps-title"), self.deck_gaps())
            }
            (Content::Question { card, .. }, _) if aside == Some(Aside::Alerts) => message(
                words::text("answer-deck-alerts-title"),
                super::decision::alerts(card),
            ),
            (Content::Question { card, .. }, Some(made)) if aside == Some(Aside::Reason) => {
                let checked = made.checked.iter().map(|line| format!("• {line}"));
                let look = made.look.iter().map(|look| {
                    let place = if look.path.is_empty() {
                        look.line.to_string()
                    } else {
                        format!("{}:{}", look.path, look.line)
                    };
                    format!("→ {place}  {}", look.why)
                });
                // What would go out as the owner's words comes first.
                let reply = recommended(card, made);
                let own = reply.as_ref().and_then(own_words).map(shown_words);
                let own = own.or_else(|| Some(made.text_shown.clone()));
                let own = own.filter(|own| !own.is_empty());
                let own = own.map(|own| format!("“{own}”"));
                let lines = own.into_iter().chain([made.reason.clone()]);
                let lines = lines.chain(checked).chain(look);
                message(words::text("answer-deck-reason"), lines.collect())
            }
            (Content::Question { card, .. }, _) => self.deck_question(item, card, class),
            (other, _) => deck_message(other),
        };
        div()
            .id("answer-deck-evidence")
            .debug_selector(|| "answer-deck-evidence".into())
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .children(self.deck_note(cx))
            .children((class == Class::Narrow).then(|| {
                div()
                    .id("answer-deck-who")
                    .debug_selector(|| "answer-deck-who".into())
                    .flex_none()
                    .truncate()
                    .px(px(metric::SIDE))
                    .pt(px(metric::TIGHT_GAP))
                    .text_color(rgb(color::MUTED))
                    .child(self.deck_where(item))
            }))
            .children(item.flag.as_ref().map(flag_strip))
            .child(body)
            .children(crate::qa_ax::mark(ids::DECK_EVIDENCE, "Evidence"))
            .into_any_element()
    }

    /// The second step of an answer that no button spells out: all of it, and
    /// it is sent only after all of it was in sight.
    fn deck_spelled(&self, rows: Vec<Row>) -> AnyElement {
        let Some(visit) = &self.shell.deck.visit else {
            return div().into_any_element();
        };
        let mono = SharedString::from(self.terminal.font.family.clone());
        div()
            .id("answer-deck-spelled")
            .debug_selector(|| "answer-deck-spelled".into())
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .px(px(metric::SIDE))
                    .py(px(metric::INSET))
                    .text_points(TITLE_SIZE)
                    .font_weight(weight::SEMIBOLD)
                    .text_color(rgb(color::YELLOW))
                    .child(words::text("answer-deck-spelled")),
            )
            .child(
                list(visit.rows.clone(), move |index, _, _| {
                    match rows.get(index) {
                        Some(row) => draw_row(row, None, &mono),
                        None => div().into_any_element(),
                    }
                })
                .flex_1()
                .min_h_0()
                .w_full(),
            )
            .into_any_element()
    }

    /// The question in full. A narrow window is often a low one too: what
    /// stands around the rows takes less there, or none would be left.
    fn deck_question(&self, item: &Item, card: &Card, class: Class) -> AnyElement {
        let narrow = class == Class::Narrow;
        let Some(visit) = &self.shell.deck.visit else {
            return div().into_any_element();
        };
        let deck = &self.shell.deck.deck;
        let mono = SharedString::from(self.terminal.font.family.clone());
        let evidence = card.evidence.clone();
        let tail = (!card.segments.is_empty()).then(|| {
            let tail = evidence.tail();
            let skip = if narrow { tail.len().max(1) - 1 } else { 0 };
            tail.into_iter().skip(skip).collect::<Vec<_>>()
        });
        let tail_font = mono.clone();
        let times = deck.asked_tonight(card, now_ms());
        let repeat = card.repeat.as_ref().filter(|_| times > 1).map(|repeat| {
            crate::i18n::text_with(
                "answer-deck-asked-tonight",
                &[
                    ("kind", repeat.label.as_str().into()),
                    ("count", times.into()),
                ],
            )
        });
        let same = deck.same_command_as_before().map(|same| {
            words::text(match same {
                Same::Everything => "answer-deck-same-command",
                Same::OtherFolder => "answer-deck-same-command-folder",
                Same::OtherHost => "answer-deck-same-command-host",
            })
        });
        let tags = repeat.into_iter().chain(same).collect::<Vec<_>>();
        let (unseen, lines) = deck.unseen();
        let looks = item
            .recommendation()
            .map(|made| {
                let looks = made.look.iter();
                let placed =
                    looks.filter_map(|look| Some((evidence.place(look)?, look.why.clone())));
                placed.collect::<Vec<_>>()
            })
            .unwrap_or_default();
        div()
            .flex_1()
            .min_h_0()
            .relative()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(metric::GAP))
                    .px(px(metric::SIDE))
                    .pt(px(if narrow {
                        metric::SEGMENT_INSET
                    } else {
                        metric::INSET
                    }))
                    .child(
                        div()
                            .min_w_0()
                            .max_w_full()
                            .line_clamp(if narrow { 1 } else { 2 })
                            .text_ellipsis()
                            .text_points(if narrow { PROSE_SIZE } else { TITLE_SIZE })
                            .font_weight(weight::SEMIBOLD)
                            .child(card.question.title.clone()),
                    )
                    .children((!tags.is_empty()).then(|| {
                        div()
                            .id("answer-deck-repeat")
                            .debug_selector(|| "answer-deck-repeat".into())
                            .text_color(rgb(color::ACCENT))
                            .child(tags.join(" · "))
                    })),
            )
            .child(folder(card, &mono))
            .children(self.deck_marks(card, &mono))
            .child(
                list(visit.rows.clone(), move |index, _, _| {
                    let looked = looks
                        .iter()
                        .find(|(row, _)| *row == index)
                        .map(|(_, why)| why.clone());
                    match evidence.rows.get(index) {
                        Some(row) => draw_row(row, looked, &mono),
                        None => div().into_any_element(),
                    }
                })
                .flex_1()
                .min_h_0()
                .w_full(),
            )
            .when(unseen > 0, |question| {
                question.child(
                    div()
                        .id("answer-deck-unseen")
                        .debug_selector(|| "answer-deck-unseen".into())
                        .flex_none()
                        .px(px(metric::SIDE))
                        .py(px(metric::TIGHT_GAP))
                        .bg(rgb(color::SURFACE))
                        .text_color(rgb(color::YELLOW))
                        .child(crate::i18n::text_with(
                            "answer-deck-unseen",
                            &[("count", unseen.into()), ("lines", lines.into())],
                        ))
                        // How a long command ends is never out of sight.
                        .children(tail.into_iter().flatten().map(|line| {
                            div()
                                .truncate()
                                .font_family(tail_font.clone())
                                .text_color(rgb(color::TEXT))
                                .child(SharedString::from(line))
                        })),
                )
            })
            .into_any_element()
    }

    /// Up to three marked lines word for word, and what cannot be shown as
    /// it is.
    fn deck_marks(&self, card: &Card, mono: &SharedString) -> Option<AnyElement> {
        let mut lines = Vec::<(String, String)>::new();
        for mark in &card.evidence.marks {
            let shown = match card.evidence.rows.get(mark.row) {
                Some(Row::Line(line)) => line.text.trim().to_owned(),
                Some(Row::Heading(Heading::File { path, .. })) => path.to_string(),
                _ => continue,
            };
            let name = words::found(mark.flag);
            match lines.iter_mut().find(|(_, line)| *line == shown) {
                Some((names, _)) => {
                    names.push_str(", ");
                    names.push_str(&name);
                }
                None => lines.push((name, shown)),
            }
        }
        let more = lines.len().saturating_sub(PINNED);
        let notes = [
            (more > 0).then(|| words::count("answer-deck-more-marks", more)),
            (card.marks > 0).then(|| words::count("answer-deck-marks", card.marks)),
            (!card.unknown.is_empty())
                .then(|| words::with("answer-deck-unknown", "fields", &card.unknown.join(", "))),
            card.question
                .truncated
                .then(|| words::text("answer-deck-truncated")),
        ];
        let notes = notes.into_iter().flatten().collect::<Vec<_>>();
        if lines.is_empty() && notes.is_empty() {
            return None;
        }
        Some(
            div()
                .id("answer-deck-marks")
                .debug_selector(|| "answer-deck-marks".into())
                .flex_none()
                .mx(px(metric::SIDE))
                .mt(px(metric::TIGHT_GAP))
                .pl(px(metric::SMALL_INSET))
                .border_l_2()
                .border_color(rgb(color::YELLOW))
                .flex()
                .flex_col()
                .children(lines.into_iter().take(PINNED).map(|(name, line)| {
                    div()
                        .flex()
                        .gap(px(metric::GAP))
                        .child(
                            div()
                                .flex_none()
                                .text_color(rgb(color::YELLOW))
                                .font_weight(weight::SEMIBOLD)
                                .child(name),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_family(mono.clone())
                                .child(line),
                        )
                }))
                .children(
                    notes
                        .into_iter()
                        .map(|note| div().text_color(rgb(color::YELLOW)).child(note)),
                )
                .into_any_element(),
        )
    }
}

/// Scrolls `rows` to the question at `place` of a set, unless all of its words
/// are in sight already.
fn show_ask(rows: &ListState, card: &Card, place: usize) {
    let heading = card.evidence.rows.iter().position(
        |row| matches!(row, Row::Heading(Heading::Ask { number, .. }) if *number == place + 1),
    );
    let Some(heading) = heading else {
        return;
    };
    let view = rows.viewport_bounds();
    let seen = rows
        .bounds_for_item(heading + 1)
        .is_some_and(|words| words.top() >= view.top() && words.bottom() <= view.bottom());
    if !seen {
        rows.scroll_to(gpui::ListOffset {
            item_ix: heading,
            offset_in_item: px(0.),
        });
    }
}

/// Where the call runs. A folder other than the agent's own is told in
/// words: no dialog can be relied on to say so.
fn folder(card: &Card, mono: &SharedString) -> AnyElement {
    let elsewhere = !card.session_cwd.is_empty() && card.cwd != card.session_cwd;
    // The header names the project in one word; its folder is told here
    // unless this one is in it, or is called the same.
    let begins = card.cwd.starts_with(&card.project);
    let ends = std::path::Path::new(&card.cwd).ends_with(&card.project);
    let project =
        (!begins && !ends).then(|| words::with("answer-deck-project", "folder", &card.project));
    let label = if elsewhere {
        words::with("answer-deck-other-folder", "folder", &card.session_cwd)
    } else {
        String::new()
    };
    div()
        .id("answer-deck-folder")
        .debug_selector(|| "answer-deck-folder".into())
        .flex_none()
        .flex()
        .flex_wrap()
        .gap_x(px(metric::GAP))
        .px(px(metric::SIDE))
        .child(
            div()
                .font_family(mono.clone())
                .text_color(rgb(if elsewhere {
                    color::YELLOW
                } else {
                    color::MUTED
                }))
                .child(card.cwd.clone()),
        )
        .when(elsewhere, |line| {
            line.child(div().text_color(rgb(color::YELLOW)).child(label))
        })
        .children(project.map(|project| div().text_color(rgb(color::MUTED)).child(project)))
        .into_any_element()
}

fn flag_strip(flag: &Flag) -> AnyElement {
    div()
        .id("answer-deck-flag")
        .debug_selector(|| "answer-deck-flag".into())
        .flex_none()
        .px(px(metric::SIDE))
        .py(px(metric::TIGHT_GAP))
        .bg(rgb(color::RAISED))
        .text_color(rgb(color::YELLOW))
        .font_weight(weight::SEMIBOLD)
        .child(words::flag(flag))
        .into_any_element()
}

/// A card without a question to answer here.
fn deck_message(content: &Content) -> AnyElement {
    match content {
        Content::Notice(blocked) => message(
            words::notice(blocked),
            vec![
                blocked.title.clone(),
                blocked.message.clone(),
                if blocked.attach.is_empty() {
                    words::text("answer-deck-notice-explain")
                } else {
                    words::with("answer-deck-attach", "command", &blocked.attach)
                },
            ],
        ),
        Content::Unreadable { reason, .. } => message(
            words::text("answer-deck-unreadable-title"),
            vec![words::with(
                "answer-deck-unreadable",
                "reason",
                &reason.to_string(),
            )],
        ),
        Content::Undelivered {
            card,
            state,
            choice,
            ..
        } => {
            let (heading, line) = if *state == State::Unknown {
                ("answer-deck-unknown-title", "answer-deck-unknown-sent")
            } else {
                ("answer-deck-late-title", "answer-deck-late")
            };
            message(
                words::text(heading),
                vec![
                    card.as_ref().map(|card| title(card)).unwrap_or_default(),
                    words::with(line, "choice", choice),
                ],
            )
        }
        Content::Question { .. } => div().into_any_element(),
    }
}

fn message(heading: String, lines: Vec<String>) -> AnyElement {
    div()
        .id("answer-deck-message")
        .debug_selector(|| "answer-deck-message".into())
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(metric::GAP))
        .p(px(metric::SIDE))
        .child(
            div()
                .text_points(TITLE_SIZE)
                .font_weight(weight::SEMIBOLD)
                .child(heading),
        )
        .children(
            lines
                .into_iter()
                .filter(|line| !line.is_empty())
                .map(|line| div().text_points(PROSE_SIZE).child(line)),
        )
        .into_any_element()
}

fn draw_row(row: &Row, looked: Option<String>, mono: &SharedString) -> AnyElement {
    let side = px(metric::SIDE);
    match row {
        Row::Heading(heading) => heading_row(heading),
        Row::Blank(1) => div().h(px(metric::ROW_GAP)).into_any_element(),
        Row::Blank(count) => div()
            .px(side)
            .text_color(rgb(color::YELLOW))
            .child(format!("⋮ {}", words::count("answer-deck-blank", *count)))
            .into_any_element(),
        Row::Said(said) => div()
            .px(side)
            .pt(px(metric::SMALL_INSET))
            .text_color(rgb(match said {
                Said::MayWarn | Said::MayLeaveSandbox => color::YELLOW,
                Said::MayOffer | Said::GoesOn => color::MUTED,
            }))
            .child(words::text(match said {
                Said::MayWarn => "answer-deck-said-may-warn",
                Said::MayLeaveSandbox => "answer-deck-said-sandbox",
                Said::MayOffer => "answer-deck-said-may-offer",
                Said::GoesOn => "answer-deck-said-goes-on",
            }))
            .into_any_element(),
        Row::Line(line) => {
            let drawn = draw_line(line, mono);
            match looked {
                None => drawn,
                Some(why) => div()
                    .border_l_2()
                    .border_color(rgb(color::ACCENT))
                    .child(drawn)
                    .child(
                        div()
                            .px(side)
                            .text_color(rgb(color::ACCENT))
                            .child(words::with("answer-deck-look", "why", &why)),
                    )
                    .into_any_element(),
            }
        }
    }
}

/// A rule a terminal draws across its width: it says nothing, and one that is
/// wrapped looks like two.
fn is_rule(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && text.chars().all(|ch| matches!(ch, '\u{2500}'..='\u{257f}'))
}

fn draw_line(line: &Line, mono: &SharedString) -> AnyElement {
    let words = SharedString::from(line.text.clone());
    let tinted = |rgb: u32| Hsla::from(Tint { rgb, alpha: 0.16 });
    let prose = |size: f32, weight: FontWeight| {
        div()
            .w_full()
            .px(px(metric::SIDE))
            .text_points(size)
            .font_weight(weight)
            .child(words.clone())
            .into_any_element()
    };
    let (fill, ink) = match line.tone {
        Tone::Title => return prose(TITLE_SIZE, weight::SEMIBOLD),
        Tone::Prose => return prose(PROSE_SIZE, FontWeight::NORMAL),
        Tone::Code => (None, color::TEXT),
        Tone::Add => (Some(tinted(color::GREEN)), color::GREEN),
        Tone::Remove => (Some(tinted(color::RED)), REMOVED),
    };
    let number = if line.continued {
        "↳".to_owned()
    } else {
        line.number
            .map_or_else(String::new, |number| number.to_string())
    };
    div()
        .w_full()
        .pr(px(metric::SIDE))
        .flex()
        .font_family(mono.clone())
        .text_points(CODE_SIZE)
        .when_some(fill, |row, fill| row.bg(fill))
        .child(
            div()
                .flex_none()
                .w(px(NUMBER_WIDTH))
                .pr(px(metric::SMALL_INSET))
                .flex()
                .justify_end()
                .text_points(text::SMALL)
                .text_color(rgb(color::MUTED))
                .child(number),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(rgb(ink))
                .when(is_rule(&line.text), |rule| {
                    rule.overflow_hidden().whitespace_nowrap()
                })
                .child(words),
        )
        .into_any_element()
}

fn heading_row(heading: &Heading) -> AnyElement {
    let label = match heading {
        Heading::Command => words::text("answer-deck-command"),
        Heading::AgentNote => words::text("answer-deck-agent-note"),
        Heading::Files(count) => words::count("answer-deck-files", *count),
        Heading::File {
            path,
            change,
            added,
            removed,
            note,
        } => {
            let counts = crate::i18n::text_with(
                "answer-deck-changes",
                &[
                    ("path", path.to_string().into()),
                    ("added", (*added).into()),
                    ("removed", (*removed).into()),
                ],
            );
            let change = match change {
                Change::Edit => String::new(),
                Change::Add => words::text("answer-deck-change-add"),
                Change::Delete => words::text("answer-deck-change-delete"),
                Change::Move => words::text("answer-deck-change-move"),
            };
            let parts = [change, counts, note.to_string()].into_iter();
            let parts = parts.filter(|part| !part.is_empty());
            parts.collect::<Vec<_>>().join(" · ")
        }
        Heading::Outline => words::text("answer-deck-outline"),
        Heading::Plan => words::text("answer-deck-plan"),
        Heading::Details => words::text("answer-deck-details"),
        Heading::Grants => words::text("answer-deck-grants"),
        Heading::Choice(label) => words::with("answer-deck-choice-grants", "choice", label),
        Heading::Extra(name) => words::with("answer-deck-extra", "name", name),
        Heading::Ask { number, header } => {
            let label = words::count("answer-deck-ask", *number);
            if header.is_empty() {
                label
            } else {
                format!("{label} · {header}")
            }
        }
        Heading::TerminalText => words::text("answer-deck-terminal-text"),
        Heading::Context => words::text("answer-deck-context"),
        Heading::TerminalOnly => words::text("answer-deck-terminal-only"),
    };
    div()
        .w_full()
        .px(px(metric::SIDE))
        .pt(px(metric::INSET))
        .pb(px(metric::SEGMENT_INSET))
        .font_weight(weight::SEMIBOLD)
        .text_color(rgb(color::MUTED))
        .child(label)
        .into_any_element()
}
