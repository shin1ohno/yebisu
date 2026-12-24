//! The pad as it is drawn: a band of its own below the terminal, so that it
//! never lies over the question.
use super::{PadKey, Shown};
use crate::{
    app::Smoke,
    shell::{
        design, key_band,
        style::{color, metric, radius, text, tint, weight},
        tab_row::icons::Icon,
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Context, Div, Hsla, Role, Stateful, Window, div, prelude::*, px, rgb,
};
use std::time::Instant;

const EDGE: f32 = metric::SMALL_INSET;
const GAP: f32 = metric::TIGHT_GAP;
/// The line above the pad says that the agent waits.
const MARK: f32 = 2.;
/// Esc and the keyboard key beside the choices.
const SIDE_KEY: f32 = 60.;
/// The least room the terminal keeps above the pad: seven or eight lines.
const TERMINAL: f32 = 150.;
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

/// Whether every label fits its button side by side, on two lines at most.
fn side_by_side(labels: &[&str], width: f32, height: f32) -> bool {
    let count = labels.len().max(1) as f32;
    let words = (width - GAP * (count - 1.)) / count - AROUND;
    let lines = if height >= metric::TOUCH { 2. } else { 1. };
    // A word that moves to the next line leaves some of the first one free.
    labels.iter().all(|label| width_of(label) <= words * (lines - 0.2))
}

struct Pad<'a> {
    shown: &'a Shown,
    live: bool,
    sent: Option<&'a str>,
    height: f32,
}

impl Pad<'_> {
    fn button(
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
    fn choice(&self, index: usize, cx: &Context<Smoke>) -> Option<Stateful<Div>> {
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
            self.button(name, label, key, self.height, cx)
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
                        .line_height(px(18.))
                        .line_clamp(if self.height >= metric::TOUCH { 2 } else { 1 })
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
        let typed = ["1", "2", "3", "y", "n"].map(|key| {
            self.plain(&format!("answer-{key}"), key, PadKey::Type(key.into()), cx)
        });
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

fn line(height: f32) -> Div {
    div().flex().flex_none().w_full().h(px(height)).gap(px(GAP))
}

impl Smoke {
    /// Shows the software keyboard, or hides it: what a tap on the terminal
    /// and the keyboard's own key do.
    fn pad_keyboard(&self, height: f32, cx: &Context<Self>) -> Stateful<Div> {
        let up = self.shell.fit.keyboard_placement != key_band::bar::Placement::Hidden;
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
        let now = Instant::now();
        let most = (room - TERMINAL).max(metric::TOUCH + 2. * EDGE + MARK);
        let inner = (width - 2. * EDGE).max(0.);
        let choices = shown.question.choices.len();
        let mut pad = Pad {
            live: !self.shell.pad.guarded(now) && !self.shell.pad.sending(),
            sent: None,
            height: design.pad_button.max(1.),
            shown: &shown,
        };
        let sent = self.shell.pad.sent.as_ref();
        let sent = sent.and_then(|sent| sent.name.clone());
        pad.sent = sent.as_deref();
        let frame = |lines: f32, height: f32| {
            lines * height + (lines - 1.) * GAP + 2. * EDGE + MARK
        };
        let (height, content) = if choices > 0 {
            let labels = shown.question.choices.iter();
            let labels: Vec<_> = labels.map(|choice| choice.label.as_str()).collect();
            let beside = inner - 2. * (SIDE_KEY + GAP);
            let stack = design.pad_stacked || !side_by_side(&labels, beside, pad.height);
            let lines = (choices.max(2)) as f32;
            if stack && frame(lines, pad.height) > most {
                pad.height = pad.height.min(metric::TOUCH);
            }
            if stack && (frame(lines, pad.height) <= most || choices > 4) {
                // The last ones leave the room only when a window is that
                // short; the keyboard still has every digit.
                let fit = ((most - 2. * EDGE - MARK + GAP) / (pad.height + GAP)).max(1.) as usize;
                let list = div().flex_1().min_w_0().flex().flex_col().gap(px(GAP));
                let list = list.children((0..choices.min(fit)).filter_map(|i| pad.choice(i, cx)));
                let side = div().flex_none().w(px(SIDE_KEY)).flex().flex_col();
                let side = side.gap(px(GAP)).child(pad.escape(cx));
                let side = side.child(self.pad_keyboard(pad.height, cx));
                let drawn = choices.min(fit).max(2) as f32;
                let content = div().flex().size_full().gap(px(GAP)).child(list).child(side);
                (frame(drawn, pad.height), content)
            } else {
                let list = (0..choices).filter_map(|index| pad.choice(index, cx));
                let row = line(pad.height).children(list.map(|button| button.flex_1()));
                let row = row
                    .child(pad.escape(cx).flex_none().w(px(SIDE_KEY)))
                    .child(self.pad_keyboard(pad.height, cx).flex_none().w(px(SIDE_KEY)));
                (frame(1., pad.height), row)
            }
        } else {
            let replies: Vec<_> = pad.replies(cx);
            let keys: Vec<_> = pad.keys(cx);
            let count = keys.len() as f32 + 1.;
            let texts: f32 = design
                .pad_replies
                .iter()
                .map(|reply| width_of(reply) + 2. * metric::INSET + GAP)
                .sum();
            let keyboard = self.pad_keyboard(pad.height, cx);
            let wide = |button: Stateful<Div>| button.flex_1().into_any_element();
            let mut keys: Vec<_> = keys.into_iter().map(wide).collect();
            keys.push(wide(keyboard));
            let most_lines = ((most - 2. * EDGE - MARK + GAP) / (pad.height + GAP)).max(1.);
            if texts + count * (metric::TOUCH + GAP) <= inner {
                let row = line(pad.height).children(replies);
                let row = row.child(div().flex_1().flex().gap(px(GAP)).children(keys));
                (frame(1., pad.height), row)
            } else {
                let narrow = count * (metric::TOUCH + GAP) - GAP > inner;
                let rest = if narrow { keys.split_off(4) } else { Vec::new() };
                let mut lines = vec![line(pad.height).children(replies)];
                lines.push(line(pad.height).children(keys));
                if !rest.is_empty() {
                    lines.push(line(pad.height).children(rest));
                }
                lines.truncate(most_lines as usize);
                let drawn = lines.len() as f32;
                let column = div().flex().flex_col().size_full().gap(px(GAP));
                (frame(drawn, pad.height), column.children(lines))
            }
        };
        self.shell.pad.dimmed = !pad.live;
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
