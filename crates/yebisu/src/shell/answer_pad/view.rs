//! The pad as it is drawn: a band of its own below the terminal, so that it
//! never lies over the question.
use super::{PadKey, Shown, words};
use crate::{
    app::Smoke,
    shell::{
        design::{self, Labels},
        key_band,
        style::{color, metric, radius, text, tint, weight},
        tab_row::icons::Icon,
        text_size::TextPoints as _,
    },
};
use gpui::{AnyElement, Context, Div, Hsla, Role, Stateful, Window, div, prelude::*, px, rgb};
use std::time::Instant;

const EDGE: f32 = metric::SMALL_INSET;
pub(super) const GAP: f32 = metric::TIGHT_GAP;
/// The line above the pad says that the agent waits.
const MARK: f32 = 2.;
/// Esc and the keyboard key beside the choices.
const SIDE_KEY: f32 = 60.;
/// The least room the terminal keeps above choices with words: twelve lines.
const TERMINAL: f32 = 220.;
/// A line of a choice's words, and the most lines one gets.
const WORDS: f32 = 18.;
const LINES: f32 = 5.;
/// Words on a narrower button would break in the middle.
const LEAST_WORDS: f32 = 60.;
/// A choice's digit, and it with the space around the words.
const DIGIT: f32 = 12.;
const AROUND: f32 = DIGIT + metric::ROW_GAP + 2. * metric::INSET;

/// About how wide `label` is at the size of a choice: Japanese is a square.
fn width_of(label: &str) -> f32 {
    label
        .chars()
        .map(|c| if c.is_ascii() { 7.4 } else { text::NAME })
        .sum()
}

/// The lines `label` takes in `width`. A word that moves to the next line
/// leaves some of the first one free.
fn lines_of(label: &str, width: f32) -> f32 {
    let of = |line: &str| match width_of(line) / width.max(1.) {
        lines if lines <= 1. => 1.,
        lines => (lines + 0.2).ceil(),
    };
    label.split('\n').map(of).sum::<f32>().min(LINES)
}

/// Whether every label fits its button side by side.
fn side_by_side(labels: &[&str], width: f32, height: f32) -> bool {
    let count = labels.len().max(1) as f32;
    let words = (width - GAP * (count - 1.)) / count - AROUND;
    let most = (height / WORDS).floor().clamp(1., 2.);
    let fits = |label: &&str| lines_of(label, words) <= most;
    words >= LEAST_WORDS && labels.iter().all(fits)
}

pub(super) struct Pad<'a> {
    pub(super) shown: &'a Shown,
    pub(super) live: bool,
    pub(super) sent: Option<&'a str>,
    pub(super) height: f32,
}

impl Pad<'_> {
    pub(super) fn button(
        &self,
        name: String,
        label: String,
        key: PadKey,
        height: f32,
        cx: &Context<Smoke>,
    ) -> Stateful<Div> {
        let sent = self.sent == Some(name.as_str());
        let (selector, pressed) = (name.clone(), name.clone());
        let shown = self.shown.clone();
        div()
            .id(gpui::ElementId::Name(name.into()))
            .debug_selector(move || selector.clone())
            .role(Role::Button)
            .aria_label(label)
            .flex()
            .items_center()
            .justify_center()
            .h(px(height))
            .min_w_0()
            .rounded(px(radius::CONTROL))
            .text_points(text::NAME)
            .font_weight(weight::MEDIUM)
            .bg(if sent {
                Hsla::from(rgb(color::ACCENT))
            } else {
                Hsla::from(tint::SELECTED)
            })
            .text_color(rgb(match (sent, self.live) {
                (true, _) => color::BACKGROUND,
                (false, true) => color::TEXT,
                (false, false) => color::DISABLED,
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                if let Err(error) = this.press_pad(&shown, &pressed, &key, cx) {
                    this.say(error.to_string());
                }
                cx.notify();
            }))
    }

    /// One choice: its digit and its whole words.
    fn choice(&self, index: usize, height: f32, cx: &Context<Smoke>) -> Option<Stateful<Div>> {
        let choice = self.shown.question.choices.get(index)?;
        let name = format!("pad-answer-{}", choice.key);
        let sent = self.sent == Some(name.as_str());
        let label = format!("Answer {}: {}", choice.key, choice.label);
        let key = PadKey::Type(choice.key.clone());
        let ink = if sent {
            color::BACKGROUND
        } else {
            color::ACCENT
        };
        Some(
            self.button(name, label, key, height, cx)
                .justify_start()
                .gap(px(metric::ROW_GAP))
                .px(px(metric::INSET))
                .child(
                    div()
                        .flex_none()
                        .w(px(DIGIT))
                        .text_points(text::SHEET_TITLE)
                        .font_weight(weight::BOLD)
                        .text_color(rgb(ink))
                        .child(choice.key.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .line_height(px(WORDS))
                        .line_clamp((height / WORDS).max(1.) as usize)
                        .child(choice.label.clone()),
                ),
        )
    }

    fn plain(&self, name: &str, words: &str, key: PadKey, cx: &Context<Smoke>) -> Stateful<Div> {
        let spoken = match &key {
            PadKey::Reply(text) => format!("Reply {text}"),
            PadKey::Escape => "Escape".into(),
            PadKey::Enter | PadKey::Type(_) => format!("Type {words}"),
        };
        self.button(format!("pad-{name}"), spoken, key, self.height, cx)
            .child(words.to_owned())
    }

    fn escape(&self, cx: &Context<Smoke>) -> Stateful<Div> {
        self.plain("answer-esc", "Esc", PadKey::Escape, cx)
    }

    /// The keys of a question whose choices could not be read.
    fn keys(&self, cx: &Context<Smoke>) -> Vec<Stateful<Div>> {
        let typed = ["1", "2", "3", "y", "n"]
            .map(|key| self.plain(&format!("answer-{key}"), key, PadKey::Type(key.into()), cx));
        typed
            .into_iter()
            .chain([self.plain("answer-enter", "Enter", PadKey::Enter, cx)])
            .chain([self.escape(cx)])
            .collect()
    }

    fn replies(&self, cx: &Context<Smoke>) -> Vec<Stateful<Div>> {
        let replies = design::current().pad_replies;
        let chip = |(index, text): (usize, String)| {
            let name = format!("reply-{}", index + 1);
            let words = sheprd_client::text::safe_text(&text, 40);
            self.plain(&name, &words, PadKey::Reply(text), cx)
                .px(px(metric::INSET))
                .whitespace_nowrap()
        };
        replies.into_iter().enumerate().map(chip).collect()
    }
}

pub(super) fn line(height: f32) -> Div {
    div().flex().flex_none().w_full().h(px(height)).gap(px(GAP))
}

impl Smoke {
    /// Shows the software keyboard, or hides it: what a tap on the terminal
    /// and the keyboard's own key do.
    fn pad_keyboard(&self, height: f32, cx: &Context<Self>) -> Stateful<Div> {
        let up = self.keyboard_up();
        div()
            .id("pad-keyboard")
            .debug_selector(|| "pad-keyboard".into())
            .role(Role::Button)
            .aria_label(if up { "Hide keyboard" } else { "Show keyboard" })
            .flex()
            .items_center()
            .justify_center()
            .h(px(height))
            .min_w_0()
            .rounded(px(radius::CONTROL))
            .bg(rgb(color::RAISED))
            .child(Icon::Keyboard.element(color::TEXT))
            .on_click(cx.listener(move |this, _, window: &mut Window, cx| {
                cx.stop_propagation();
                if up {
                    window.dismiss_virtual_keyboard();
                } else {
                    this.terminal.input.fresh_gesture();
                    this.terminal_focus.focus(window, cx);
                    this.request_terminal_keyboard(window, "answer-pad");
                }
                cx.notify();
            }))
    }

    /// The pad for a column `width` wide in which the terminal and the pad
    /// share `room`.
    pub(crate) fn render_answer_pad(
        &mut self,
        width: f32,
        room: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let design = design::current();
        if !design.answer_pad || self.find.is_some() || self.shell.fit.too_small.is_some() {
            return None;
        }
        self.shell.pad.dimmed = false;
        let Some(shown) = self.shell.pad.shown.clone() else {
            // On the way to the next question the terminal keeps its size.
            let state = &self.shell.advance;
            let keep = design.pad_keeps_room || state.waits() || state.changes();
            let height = self.shell.pad.height;
            return (keep && height > 0.).then(|| band(height).into_any_element());
        };
        let title = if design.has_title() {
            crate::shell::advance::TITLE_HEIGHT
        } else {
            0.
        };
        let sent = self.shell.pad.sent.as_ref();
        let sent = sent.and_then(|sent| sent.name.clone());
        let pad = Pad {
            live: !self.shell.pad.guarded(Instant::now()) && !self.shell.pad.sending(),
            sent: sent.as_deref(),
            height: design.pad_button.max(1.),
            shown: &shown,
        };
        let space = Space {
            width: (width - 2. * EDGE).max(0.),
            height: room - title - TERMINAL - 2. * EDGE - MARK,
        };
        let (height, content) = if shown.question.choices.is_empty() {
            self.pad_of_keys(&pad, space, cx)
        } else {
            self.pad_of_choices(&pad, space, cx)
        };
        self.shell.pad.dimmed = !pad.live;
        let height = height + 2. * EDGE + MARK;
        let most = self.shell.pad.most.take();
        let most = most.filter(|(agent, size, _)| *agent == shown.agent && *size == (width, room));
        let height = most.map_or(height, |(_, _, most)| most.max(height));
        self.shell.pad.most = Some((shown.agent.clone(), (width, room), height));
        self.shell.pad.height = height;
        let agent = self.shell.advance.shown_name().unwrap_or_default();
        Some(
            band(height)
                .id("answer-pad")
                .debug_selector(|| "answer-pad".into())
                .role(Role::Group)
                .aria_label(format!("Answers for {agent}"))
                .border_color(rgb(color::YELLOW))
                .child(content)
                .into_any_element(),
        )
    }

    /// The choices under what they answer.
    fn pad_of_choices(&self, pad: &Pad, space: Space, cx: &Context<Self>) -> (f32, Div) {
        let design = design::current();
        let question = &pad.shown.question;
        let above = words::facts(question, &design, space.width);
        let below = |room: f32| Space {
            height: space.height - room,
            ..space
        };
        // The buttons keep their place: what they answer stands above, when
        // the terminal keeps its room. The mark alone always has its line.
        let (height, row) = self.choices(pad, space, cx);
        let above = match above {
            Some((room, _)) if room + height > space.height && question.risk.is_some() => {
                words::facts(&question.marked(), &design, space.width)
            }
            above => above.filter(|(room, _)| room + height <= space.height),
        };
        let Some((room, words)) = above else {
            return (height, row);
        };
        let (height, row) = self.choices(pad, below(room), cx);
        let both = div().flex().flex_col().size_full();
        (room + height, both.child(words).child(row))
    }

    /// The choices with their words side by side, below each other, or, in a
    /// window too short for that, as digits: the words are on the terminal.
    fn choices(&self, pad: &Pad, space: Space, cx: &Context<Self>) -> (f32, Div) {
        let choices = &pad.shown.question.choices;
        let labels: Vec<_> = choices.iter().map(|c| c.label.as_str()).collect();
        let keys = |line: Div| {
            line.child(pad.escape(cx).flex_none().w(px(SIDE_KEY)))
                .child(
                    self.pad_keyboard(pad.height, cx)
                        .flex_none()
                        .w(px(SIDE_KEY)),
                )
        };
        let beside = space.width - 2. * (SIDE_KEY + GAP);
        let design = design::current();
        let known = pad.shown.question.facts.is_some() && design.labels == Labels::Verb;
        if known && let Some((height, row)) = pad.verbs(beside, cx) {
            return (height, keys(row));
        }
        if !design.pad_stacked && side_by_side(&labels, beside, pad.height) {
            let list = (0..choices.len()).filter_map(|index| pad.choice(index, pad.height, cx));
            let row = line(pad.height).children(list.map(Styled::flex_1));
            return (pad.height, keys(row));
        }
        let words = space.width - SIDE_KEY - GAP - AROUND;
        let heights: Vec<_> = labels
            .iter()
            .map(|label| {
                pad.height
                    .max(lines_of(label, words) * WORDS + metric::SMALL_INSET)
            })
            .collect();
        let gaps = |count: usize| count.saturating_sub(1) as f32 * GAP;
        let list = heights.iter().sum::<f32>() + gaps(heights.len());
        let height = list.max(2. * pad.height + GAP);
        if height <= space.height {
            let list = heights.iter().enumerate();
            let list = list.filter_map(|(index, height)| pad.choice(index, *height, cx));
            let column = || div().flex().flex_col().gap(px(GAP));
            let side = column().flex_none().w(px(SIDE_KEY)).child(pad.escape(cx));
            let side = side.child(self.pad_keyboard(pad.height, cx));
            let list = column().flex_1().min_w_0().children(list);
            let both = div()
                .flex()
                .size_full()
                .gap(px(GAP))
                .child(list)
                .child(side);
            return (height, both);
        }
        let digits = choices.iter().map(|choice| {
            let name = format!("pad-answer-{}", choice.key);
            let label = format!("Answer {}: {}", choice.key, choice.label);
            let key = PadKey::Type(choice.key.clone());
            let button = pad.button(name, label, key, pad.height, cx).flex_1();
            button.child(choice.key.clone())
        });
        (pad.height, keys(line(pad.height).children(digits)))
    }

    /// The saved replies, and the keys a question may take while no software
    /// keyboard has them.
    fn pad_of_keys(&self, pad: &Pad, space: Space, cx: &Context<Self>) -> (f32, Div) {
        let up = self.keyboard_up();
        let mut keys = if up {
            vec![pad.escape(cx)]
        } else {
            pad.keys(cx)
        };
        keys.push(self.pad_keyboard(pad.height, cx));
        let mut keys: Vec<_> = keys.into_iter().map(Styled::flex_1).collect();
        let replies = pad.replies(cx);
        let least = |count: usize| count as f32 * (metric::TOUCH + GAP);
        let texts = design::current().pad_replies;
        let texts = texts
            .iter()
            .map(|reply| width_of(reply) + 2. * metric::INSET + GAP);
        if texts.sum::<f32>() + least(keys.len()) <= space.width {
            let keys = div().flex_1().flex().gap(px(GAP)).children(keys);
            return (pad.height, line(pad.height).children(replies).child(keys));
        }
        let mut lines = vec![line(pad.height).children(replies)];
        if least(keys.len()) - GAP > space.width {
            let rest = keys.split_off(keys.len() / 2);
            lines.push(line(pad.height).children(keys));
            keys = rest;
        }
        lines.push(line(pad.height).children(keys));
        let count = lines.len() as f32;
        let height = count * pad.height + (count - 1.) * GAP;
        let column = div().flex().flex_col().size_full().gap(px(GAP));
        (height, column.children(lines))
    }

    fn keyboard_up(&self) -> bool {
        self.shell.fit.keyboard_placement != key_band::bar::Placement::Hidden
    }
}

/// The room for the buttons.
#[derive(Clone, Copy)]
struct Space {
    width: f32,
    height: f32,
}

fn band(height: f32) -> Div {
    div()
        .flex_none()
        .w_full()
        .h(px(height))
        .overflow_hidden()
        .p(px(EDGE))
        .border_t(px(MARK))
        .border_color(rgb(color::SURFACE))
        .bg(rgb(color::SURFACE))
}
