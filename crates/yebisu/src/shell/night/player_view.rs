//! The player as drawn: the sentence that led here, the recorded screen, the
//! time with what is missing at it, the time line and the controls.
use super::{
    cover::{Area, title},
    parts::{self, Glyph},
    player::{Card, SPEEDS},
    status::{self, Tone},
    timeline::{self, gap_words},
    words,
};
use crate::{
    app::Smoke,
    qa_ax::{self, ids},
    recordings::play::{Direction, Stage},
    shell::{
        style::{color, metric, radius, shadow, text, tint, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Context, MouseButton, Rgba, Role, Window, deferred, div, prelude::*, px, rgb, size,
};
use yebisu_recall::sync::Action;

/// Fixed heights, so that the size of the screen between them is known before
/// it is drawn.
const SAID: f32 = 44.;
const TIME: f32 = 48.;
const CONTROLS: f32 = 56.;
const CARD: f32 = 320.;

impl Smoke {
    /// The name, the program and the state, and the menu at the end.
    pub(super) fn player_title(
        &self,
        area: Area,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Option<AnyElement>) {
        let view = &self.shell.night;
        let Some(player) = view.player() else {
            return (div().into_any_element(), None);
        };
        let picture = player.picture.as_deref();
        let listed = self.played();
        let named = |name: &str| (!name.is_empty()).then(|| words::clean(name));
        let name = player
            .timeline
            .as_ref()
            .and_then(|timeline| named(&timeline.name).or_else(|| named(&timeline.address)))
            .or_else(|| {
                listed.and_then(|(_, shown)| named(&shown.name).or_else(|| named(&shown.address)))
            })
            .unwrap_or_else(|| "Recording".into());
        let mut detail = Vec::new();
        if let Some(program) = picture
            .and_then(|picture| picture.program.as_deref())
            .or_else(|| listed.map(|(_, shown)| shown.program.as_str()))
            .and_then(named)
        {
            detail.push(program);
        }
        if let Some((host, _)) = listed
            && view.state.hosts.len() > 1
        {
            detail.push(words::clean(&host.name));
        }
        if let Some(status) = picture.and_then(|picture| picture.status.as_ref()) {
            detail.push(words::clean(&match status.msg.is_empty() {
                true => status.state.clone(),
                false => format!("{}: {}", status.state, status.msg),
            }));
        } else if let Some(shown) = picture
            .and_then(|picture| picture.title.as_deref())
            .and_then(named)
            && shown != name
        {
            detail.push(shown);
        }
        if let Some(ended) = picture.and_then(|picture| picture.ended.as_ref()) {
            detail.push(match (ended.code, ended.signal) {
                (Some(code), _) => format!("ended with exit code {code}"),
                (None, Some(signal)) => format!("ended by signal {signal}"),
                (None, None) => "ended".into(),
            });
        }
        let menu = parts::icon("night-player-menu", Glyph::More, "Recording actions")
            .on_click(cx.listener(|this, _, _, cx| {
                this.with_player(cx, |player| {
                    player.card = match player.card {
                        None => Some(Card::Menu),
                        Some(_) => None,
                    };
                });
            }))
            .children(qa_ax::mark(ids::PLAYER_MENU, "Recording actions"));
        let _ = area;
        (
            title(name, detail.join(" · ")),
            Some(menu.into_any_element()),
        )
    }

    pub(super) fn render_player(
        &mut self,
        area: Area,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(player) = self.shell.night.player() else {
            return div().into_any_element();
        };
        let said = player.said.clone();
        let picture = player.picture.clone();
        let waits = status::stage(player.stage);
        if matches!(player.stage, Stage::Text(_)) {
            // Only text exists: it opens once this frame is done.
            cx.defer_in(window, |this, window, cx| this.text_instead(window, cx));
        }
        let taken = area.header()
            + if said.is_some() { SAID } else { 0. }
            + TIME
            + timeline::HEIGHT
            + timeline::AXIS
            + CONTROLS;
        let room = size(
            area.bounds.size.width,
            (area.bounds.size.height - px(taken)).max(px(0.)),
        );
        let screen = match (&picture, waits) {
            (Some(picture), None) => self.recorded_screen(picture, room, window, cx),
            (_, words) => {
                let words = words.unwrap_or_else(|| "Opening the recording…".into());
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(area.side()))
                    .text_color(rgb(color::MUTED))
                    .child(words)
                    .into_any_element()
            }
        };
        div()
            .id("night-player")
            .debug_selector(|| "night-player".into())
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .children(said.map(|said| {
                div()
                    .id("night-said")
                    .h(px(SAID))
                    .flex_shrink_0()
                    .px(px(area.side()))
                    .flex()
                    .items_center()
                    .bg::<Rgba>(tint::CURRENT_ROW.into())
                    .child(div().line_clamp(2).font_weight(weight::MEDIUM).child(said))
            }))
            .child(div().w_full().h(room.height).flex_shrink_0().child(screen))
            .child(self.player_time(area))
            .child(self.player_timeline(area, cx))
            .child(self.player_controls(area, cx))
            .children(self.player_card(area, cx))
            .into_any_element()
    }

    /// The moment, and what a reader must know about it: a hole, a gap, a
    /// jump over idle time, or how fine the finger drags.
    fn player_time(&self, area: Area) -> AnyElement {
        let view = &self.shell.night;
        let Some(player) = view.player() else {
            return div().into_any_element();
        };
        let zone = view.zone;
        let picture = player.picture.as_deref();
        let at = player.at();
        let control = self
            .played()
            .and_then(|(_, shown)| shown.control)
            .map(|control| status::control(&control));
        let note = if let Some(hint) = player.drag.as_ref().and_then(|drag| drag.hint()) {
            Some((hint, Tone::Busy))
        } else if let Some(hole) = picture.and_then(|picture| picture.hole.as_ref()) {
            Some((status::hole(hole, zone), Tone::Bad))
        } else if picture.is_some_and(|picture| picture.missed) {
            let words = "The words looked for are not on the screen of this moment; \
                         Recording actions has its text";
            Some((words.into(), Tone::Bad))
        } else if let Some(gap) = picture.and_then(|picture| picture.gap.as_ref()) {
            Some((gap_words(gap, zone), Tone::Bad))
        } else if let Some(skipped) = picture.and_then(|picture| picture.skipped.as_ref()) {
            Some((
                format!("Skipped {} without a change", words::length(skipped.ms())),
                Tone::Busy,
            ))
        } else {
            control.map(|words| (words, Tone::Busy))
        };
        div()
            .h(px(TIME))
            .flex_shrink_0()
            .px(px(area.side()))
            .flex()
            .items_center()
            .gap(px(metric::GAP))
            .child(
                div()
                    .id("night-time")
                    .debug_selector(|| "night-time".into())
                    .relative()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_points(text::PAGE_TITLE)
                            .font_weight(weight::SEMIBOLD)
                            .child(at.map_or_else(|| "–".into(), |at| zone.seconds(at))),
                    )
                    .child(
                        div()
                            .text_points(text::SMALL)
                            .text_color(rgb(color::MUTED))
                            .child(at.map_or_else(String::new, |at| zone.day(at))),
                    )
                    .children(qa_ax::mark(ids::PLAYER_TIME, "Time")),
            )
            .child(
                div()
                    .id("night-time-note")
                    .debug_selector(|| "night-time-note".into())
                    .flex_1()
                    .min_w_0()
                    .line_clamp(2)
                    .text_points(text::SECONDARY)
                    .children(note.map(|(words, tone)| {
                        div()
                            .line_clamp(2)
                            .text_color(rgb(match tone {
                                Tone::Bad => color::YELLOW,
                                _ => color::MUTED,
                            }))
                            .child(words)
                    })),
            )
            .into_any_element()
    }

    fn player_controls(&self, area: Area, cx: &mut Context<Self>) -> AnyElement {
        let Some(player) = self.shell.night.player() else {
            return div().into_any_element();
        };
        let playing = player.playing();
        let (glyph, label) = if playing {
            (Glyph::Pause, "Pause")
        } else {
            (Glyph::Play, "Play")
        };
        let mut speeds = div().flex().gap(px(metric::TIGHT_GAP));
        for (index, speed) in SPEEDS.into_iter().enumerate() {
            let mark = match index {
                0 => qa_ax::mark(ids::PLAYER_SPEED_1, "1×"),
                1 => qa_ax::mark(ids::PLAYER_SPEED_8, "8×"),
                _ => qa_ax::mark(ids::PLAYER_SPEED_60, "60×"),
            };
            speeds = speeds.child(
                parts::chip(
                    ("night-speed", index),
                    format!("{speed}×"),
                    player.speed == speed,
                )
                .debug_selector(move || format!("night-speed-{index}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.with_player(cx, |player| player.choose_speed(speed));
                }))
                .children(mark),
            );
        }
        let enlarge = if player.enlarged.get() {
            "Fit"
        } else {
            "Enlarge"
        };
        div()
            .h(px(CONTROLS))
            .flex_shrink_0()
            .px(px(area.side()))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(metric::TIGHT_GAP))
                    .child(
                        parts::icon("night-step-before", Glyph::Before, "Previous change")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.with_player(cx, |player| player.step(Direction::Before));
                            }))
                            .children(qa_ax::mark(ids::PLAYER_BEFORE, "Previous change")),
                    )
                    .child(
                        parts::icon("night-play", glyph, label)
                            .bg(rgb(color::RAISED))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.with_player(cx, super::player::PlayerView::toggle);
                            }))
                            .children(qa_ax::mark(ids::PLAYER_PLAY, "Play or pause")),
                    )
                    .child(
                        parts::icon("night-step-after", Glyph::After, "Next change")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.with_player(cx, |player| player.step(Direction::After));
                            }))
                            .children(qa_ax::mark(ids::PLAYER_AFTER, "Next change")),
                    ),
            )
            .child(speeds)
            .when(!area.compact, |row| {
                row.child(
                    parts::button("night-zoom", enlarge, color::TEXT).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.with_player(cx, super::player::PlayerView::toggle_zoom);
                        },
                    )),
                )
            })
            .into_any_element()
    }

    /// The menu, or the question before a recording is forgotten.
    fn player_card(&self, area: Area, cx: &mut Context<Self>) -> Option<AnyElement> {
        let player = self.shell.night.player()?;
        let shown = player.card?;
        let known = self.played().is_some();
        let card = div()
            .id("night-card")
            .debug_selector(|| "night-card".into())
            .absolute()
            .top(px(metric::TIGHT_GAP))
            .right(px(area.side()))
            .w(px(
                CARD.min(f32::from(area.bounds.size.width) - 2. * area.side())
            ))
            .py(px(metric::MENU_PADDING))
            .flex()
            .flex_col()
            .rounded(px(radius::POPOVER))
            .bg(rgb(color::RAISED))
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let row = |id: &'static str, words: &'static str, ink: u32, enabled: bool| {
            parts::control(id, words)
                .debug_selector(move || id.into())
                .role(Role::MenuItem)
                .h(px(metric::MENU_ITEM))
                .justify_start()
                .px(px(metric::SIDE))
                .text_color(rgb(if enabled { ink } else { color::DISABLED }))
                .child(words)
        };
        let card = match shown {
            Card::Menu => {
                let (words, action) = if self.paused_by_owner() {
                    ("Resume recording", Action::Resume)
                } else {
                    ("Pause recording", Action::Pause)
                };
                card.child(
                    row("night-text", "Read as text", color::TEXT, true)
                        .on_click(cx.listener(|this, _, window, cx| this.read_as_text(window, cx)))
                        .children(qa_ax::mark(ids::PLAYER_TEXT, "Read as text")),
                )
                .child(
                    row("night-pause-recording", words, color::TEXT, known)
                        .when(known, |row| {
                            row.on_click(cx.listener(move |this, _, _, cx| {
                                this.control_recording(action, cx);
                            }))
                        })
                        .children(qa_ax::mark(ids::PLAYER_PAUSE_RECORDING, words)),
                )
                .child(
                    row("night-forget", "Forget recording…", color::RED, known)
                        .when(known, |row| {
                            row.on_click(cx.listener(|this, _, _, cx| {
                                this.with_player(cx, |player| player.card = Some(Card::Forget));
                            }))
                        })
                        .children(qa_ax::mark(ids::PLAYER_FORGET, "Forget recording…")),
                )
            }
            Card::Forget => card
                .child(
                    div()
                        .px(px(metric::SIDE))
                        .py(px(metric::MENU_PADDING))
                        .flex()
                        .flex_col()
                        .gap(px(metric::TIGHT_GAP))
                        .child(
                            div()
                                .font_weight(weight::SEMIBOLD)
                                .child("Forget this recording?"),
                        )
                        .child(
                            div()
                                .text_points(text::SECONDARY)
                                .text_color(rgb(color::MUTED))
                                .child(
                                    "The host destroys its key and its files, and then the copy \
                                     on this iPad goes too, with its text in the search. The \
                                     terminal itself is not touched. This cannot be undone.",
                                ),
                        ),
                )
                .child(
                    row("night-forget-cancel", "Cancel", color::TEXT, true)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_player_card(cx);
                        }))
                        .children(qa_ax::mark(ids::PLAYER_FORGET_CANCEL, "Cancel")),
                )
                .child(
                    row("night-forget-confirm", "Forget", color::RED, known)
                        .when(known, |row| {
                            row.on_click(cx.listener(|this, _, _, cx| {
                                this.control_recording(Action::Forget, cx);
                            }))
                        })
                        .children(qa_ax::mark(ids::PLAYER_FORGET_CONFIRM, "Forget")),
                ),
        };
        // A press anywhere else closes it and does nothing else.
        let layer = div()
            .id("night-card-behind")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.close_player_card(cx);
                    cx.stop_propagation();
                }),
            )
            .child(card);
        Some(deferred(layer).with_priority(1).into_any_element())
    }
}
