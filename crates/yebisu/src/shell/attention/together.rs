//! One card for the agents that ask the very same thing (`same_once`): what
//! they ask once, a row for each of them with its folder, and one tap that
//! answers all whose row is marked.
//!
//! What may share a card is decided in `core/ask/together.rs`. Here are the
//! rules of the tap: an answer goes to each agent the way a single one does,
//! after its terminal was read again; the card that an agent joined or left
//! takes no tap until it stood for the guard; a row that is tapped is left
//! out, and its agent asks on a card of its own; and a lasting answer is never
//! offered. Between the two answers stands the way to go through them one by
//! one, where a single card has its lasting answers: a finger that misses an
//! answer allows nothing.
//!
//! The rows stand between what is asked and the answers, so that nobody comes
//! to the answers without passing what tells one folder from the other. What
//! the folders have in common stands at the top, as the place of one agent.
use super::{AgentIdentity, CardOf, Phase, Waiting, facts, verbs, view::control};
use crate::{
    app::Smoke,
    core::ask::{Ask, Sent, Together},
    hosts::HostName,
    shell::{
        design::{self, Card, Design},
        style::{color, metric, radius, text, tint, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, Context, Div, Hsla, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Role, StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, px, rgb,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Taps of which it is remembered whom they answered.
const ROUNDS: usize = 8;
/// The mark before a row that is answered.
const MARK: f32 = 18.;

/// One who asks what the others of the card ask.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Member {
    pub(super) to: Waiting,
    /// Left out by a tap on its row.
    pub(super) out: bool,
}

/// What the owner said about sharing, and whom a tap answered.
#[derive(Debug, Default)]
pub(super) struct Sharing {
    /// Left out of the card they are on, and on cards of their own; each only
    /// as long as it asks the same.
    out: BTreeMap<AgentIdentity, Arc<Together>>,
    apart: BTreeMap<AgentIdentity, Arc<Together>>,
    count: u64,
    rounds: Vec<Round>,
}

/// A tap that answered several.
#[derive(Debug)]
struct Round {
    number: u64,
    ids: Vec<AgentIdentity>,
    /// Those whose terminal took the key. Who is gone from the list without
    /// that is not counted: its host may be gone.
    answered: BTreeSet<AgentIdentity>,
    /// An answer is still on its way.
    busy: bool,
}

fn holds(list: &BTreeMap<AgentIdentity, Arc<Together>>, to: &Waiting) -> bool {
    let asks = list.get(&to.line.row.identity).zip(asks(to));
    asks.is_some_and(|(then, now)| then.still(now))
}

fn note(list: &mut BTreeMap<AgentIdentity, Arc<Together>>, to: &Waiting) {
    if let Some(asks) = asks(to) {
        list.insert(to.line.row.identity.clone(), asks.clone());
    }
}

fn asks(to: &Waiting) -> Option<&Arc<Together>> {
    to.ask.as_ref()?.together.as_ref()
}

impl Sharing {
    pub(super) fn retain(&mut self, waiting: &[AgentIdentity]) {
        for list in [&mut self.out, &mut self.apart] {
            list.retain(|id, _| waiting.contains(id));
        }
    }

    /// A tap on a row: leaves its agent out, or takes it in again.
    fn turn(&mut self, to: &Waiting) {
        if holds(&self.out, to) {
            self.out.remove(&to.line.row.identity);
        } else {
            note(&mut self.out, to);
        }
    }

    fn part(&mut self, to: &Waiting) {
        self.out.remove(&to.line.row.identity);
        note(&mut self.apart, to);
    }

    fn round(&mut self, ids: Vec<AgentIdentity>) -> u64 {
        // What they say from now on is about this tap.
        for id in &ids {
            self.leaves_round(id);
        }
        self.count += 1;
        self.rounds.push(Round {
            number: self.count,
            ids,
            answered: BTreeSet::new(),
            busy: true,
        });
        let more = self.rounds.len().saturating_sub(ROUNDS);
        self.rounds.drain(..more);
        self.count
    }

    /// Everybody whom one of the last taps was for.
    pub(super) fn asked(&self) -> impl Iterator<Item = &AgentIdentity> {
        self.rounds.iter().flat_map(|round| &round.ids)
    }

    /// Notes how far the answers of each tap got.
    pub(super) fn hears(&mut self, sent: &[(AgentIdentity, Sent)]) {
        for round in &mut self.rounds {
            let of = sent.iter().filter(|(id, _)| round.ids.contains(id));
            round.busy = of.clone().any(|(_, sent)| *sent == Sent::Sending);
            for (id, sent) in of {
                match sent {
                    Sent::Delivered => {
                        round.answered.insert(id.clone());
                    }
                    // Its key was typed and had no effect.
                    Sent::Refused(_) => {
                        round.answered.remove(id);
                    }
                    Sent::Sending => {}
                }
            }
        }
    }

    pub(super) fn is_busy(&self, number: Option<u64>) -> bool {
        let busy = |round: &Round| round.busy && Some(round.number) == number;
        self.rounds.iter().any(busy)
    }

    /// Why an answer did not arrive, with how many of the same tap did.
    pub(super) fn tells(&self, id: &AgentIdentity, why: String) -> String {
        let of = self.rounds.iter().rfind(|round| round.ids.contains(id));
        let others = |round: &Round| round.answered.iter().filter(|other| *other != id).count();
        match of.map_or(0, others) {
            0 => why,
            1 => format!("1 other was answered, this one was not: {why}"),
            count => format!("{count} others were answered, this one was not: {why}"),
        }
    }

    /// The agent is asked for itself from now on.
    pub(super) fn leaves_round(&mut self, id: &AgentIdentity) {
        for round in &mut self.rounds {
            round.ids.retain(|other| other != id);
        }
    }
}

impl CardOf {
    pub(super) fn is_shared(&self) -> bool {
        !self.with.is_empty()
    }

    /// Everybody it is about.
    pub(super) fn all(&self) -> impl Iterator<Item = &Waiting> {
        let one = (!self.is_shared()).then_some(&self.to);
        one.into_iter()
            .chain(self.with.iter().map(|member| &member.to))
    }

    pub(super) fn is_of(&self, shown: impl Fn(&AgentIdentity) -> bool) -> bool {
        self.all().any(|to| shown(&to.line.row.identity))
    }

    /// Those whom a tap answers.
    fn marked(&self) -> Vec<Waiting> {
        let marked = self.with.iter().filter(|member| !member.out);
        marked.map(|member| member.to.clone()).collect()
    }

    /// The name of its agent, or how many ask it.
    pub(super) fn title(&self) -> String {
        match self.with.len() {
            0 => self.to.line.shown.clone(),
            count => format!("{count} agents ask this"),
        }
    }
}

/// Where one agent is: its folder if anything says it, the space it is in,
/// and its host.
pub(super) type Place = (Option<String>, String, HostName);

/// Where the agents of a card are: what all have in common is told once.
#[derive(Clone, Debug, Default, Hash, PartialEq)]
pub(super) struct Places {
    /// "in /home/me/src/shop · studio", or "under /home/me/src".
    pub(super) common: Option<String>,
    /// For each agent what is left: its folder, its host.
    pub(super) rest: Vec<(String, String)>,
}

/// The folders above the last one that all of `folders` are in.
fn above<'a>(folders: &[&'a str]) -> &'a str {
    let parent = |folder: &'a str| folder.rfind('/').map_or("", |end| &folder[..end]);
    let mut above = folders.first().map_or("", |folder| parent(folder));
    while !folders.iter().all(|folder| {
        let rest = folder.strip_prefix(above);
        rest.is_some_and(|rest| rest.len() > 1 && rest.starts_with('/'))
    }) {
        above = parent(above);
        if above.is_empty() {
            break;
        }
    }
    above
}

impl Places {
    /// Of two hosts that are called the same each has its whole address.
    pub(super) fn of(agents: &[Place]) -> Self {
        let hosts = || agents.iter().map(|(_, _, host)| host);
        let one_host = hosts()
            .zip(hosts().skip(1))
            .all(|(one, next)| one.destination() == next.destination());
        let called = |host: &HostName| {
            let twin = |other: &HostName| {
                other.display() == host.display() && other.destination() != host.destination()
            };
            match hosts().any(twin) {
                true => host.destination().to_owned(),
                false => host.display().to_owned(),
            }
        };
        let known: Option<Vec<&str>> = agents.iter().map(|(at, _, _)| at.as_deref()).collect();
        let same = known
            .as_ref()
            .is_some_and(|all| all.windows(2).all(|two| two[0] == two[1]));
        let above = match &known {
            Some(all) if !same => above(all),
            _ => "",
        };
        let folder = match &known {
            Some(all) if same => all.first().map(|folder| format!("in {folder}")),
            Some(_) if !above.is_empty() => Some(format!("under {above}")),
            _ => None,
        };
        let host = hosts().next().filter(|_| one_host).map(called);
        let common: Vec<String> = folder.into_iter().chain(host).collect();
        let rest = agents.iter().map(|(folder, space, host)| {
            let folder = match folder {
                Some(_) if same => String::new(),
                Some(folder) if known.is_some() && !above.is_empty() => {
                    folder[above.len() + 1..].to_owned()
                }
                Some(folder) => folder.clone(),
                None => space.clone(),
            };
            let host = match one_host {
                true => String::new(),
                false => called(host),
            };
            (folder, host)
        });
        Self {
            common: (!common.is_empty()).then(|| common.join(" · ")),
            rest: rest.collect(),
        }
    }
}

impl Smoke {
    /// The same cards, with one for those who ask the very same thing and for
    /// those whom one tap answered. It stands where the first of them stood.
    pub(super) fn share(&self, cards: Vec<CardOf>) -> Vec<CardOf> {
        let design = design::current();
        if !design.same_once || !design.answer_on_card || design.card != Card::Full {
            return cards;
        }
        let attention = &self.shell.attention;
        let sharing = &attention.sharing;
        let open = |card: &CardOf| -> Option<Arc<Together>> {
            let waits = card.phase == Phase::Open && card.refused.is_none();
            let asks = asks(&card.to).filter(|_| waits && !holds(&sharing.apart, &card.to));
            asks.cloned()
        };
        let round = |card: &CardOf| attention.chosen(card.id()).and_then(|chosen| chosen.round);
        let mut shared: Vec<(CardOf, Vec<Member>)> = Vec::new();
        for card in cards {
            let member = Member {
                out: card.phase == Phase::Open && holds(&sharing.out, &card.to),
                to: card.to.clone(),
            };
            let joins = |(other, _): &&mut (CardOf, Vec<Member>)| match (open(&card), open(other)) {
                (Some(one), Some(two)) => one.same(&two),
                (None, None) => {
                    let (one, two) = (round(&card), round(other));
                    card.phase != Phase::Open
                        && card.phase == other.phase
                        && one.is_some()
                        && one == two
                }
                _ => false,
            };
            match shared.iter_mut().find(joins) {
                Some((_, with)) => with.push(member),
                None => shared.push((card, vec![member])),
            }
        }
        // With everybody left out nothing is left to share.
        let ends = |with: &[Member]| with.iter().all(|member| member.out);
        let cards = shared
            .into_iter()
            .flat_map(|(card, with)| match with.len() {
                1 => vec![card],
                _ if ends(&with) => with
                    .into_iter()
                    .map(|member| CardOf {
                        to: member.to,
                        ..card.clone()
                    })
                    .collect(),
                _ => vec![CardOf {
                    places: self.places(&with),
                    to: Waiting {
                        ask: card.to.ask.as_ref().map(Ask::for_several),
                        ..card.to
                    },
                    with,
                    ..card
                }],
            });
        cards.collect()
    }

    fn places(&self, with: &[Member]) -> Places {
        let of = |to: &Waiting| {
            let ask = to.ask.as_ref();
            let named = ask.and_then(|ask| ask.together.as_ref()?.folder.clone());
            let folder = named.or_else(|| ask?.folder.clone());
            let space = to.line.space.clone().unwrap_or_default();
            let host = self.setup.host_name(&to.line.row.identity.host);
            (folder, space, host)
        };
        let agents: Vec<Place> = with.iter().map(|member| of(&member.to)).collect();
        Places::of(&agents)
    }

    /// Where all agents of a shared card are, under its title: there a single
    /// card has its place. It wraps, for no part of a folder is cut off.
    pub(super) fn common_place(&self, card: &CardOf, design: &Design) -> Option<Div> {
        let words = card.places.common.clone()?;
        let line = div().w_full().flex_none();
        Some(line.text_points(facts::small(design)).child(words))
    }

    /// A row for everybody on a shared card.
    pub(super) fn members(
        &self,
        card: &CardOf,
        design: &Design,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !card.is_shared() {
            return None;
        }
        let open = card.phase == Phase::Open;
        let rows = card.with.iter().zip(card.places.rest.iter().cloned());
        let rows = rows.map(|(member, (folder, host))| {
            let (to, out) = (&member.to, member.out);
            let name = format!("attention-member-{}", control(&to.line.row.identity));
            let selector = name.clone();
            let (ink, aside) = match out {
                true => (color::DISABLED, color::DISABLED),
                false => (color::TEXT, color::MUTED),
            };
            // The folder and the host decide; without them the name tells one
            // from the other.
            let only = folder.is_empty() && host.is_empty();
            let name_ink = if only { ink } else { aside };
            let said = match (out, &to.sent) {
                _ if !open => Some(match to.sent {
                    Some(Sent::Sending) => ("Sending…", color::MUTED),
                    _ => ("Sent", color::GREEN),
                }),
                (true, _) => Some(("asked alone", color::YELLOW)),
                _ => None,
            };
            let mark = div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(MARK))
                .rounded(px(radius::BADGE))
                .border_1()
                .border_color(rgb(if out { color::DISABLED } else { color::ACCENT }))
                .text_points(text::SMALL)
                .text_color(rgb(color::BACKGROUND))
                .when(!out, |mark| mark.bg(rgb(color::ACCENT)).child("✓"));
            let tapped = to.clone();
            let spoken = match out {
                true => format!("{}, left out. Take in again", to.line.shown),
                false => format!("{}, {folder} {host}. Leave out", to.line.shown),
            };
            div()
                .id(gpui::ElementId::Name(name.into()))
                .debug_selector(move || selector.clone())
                .role(Role::Button)
                .aria_label(spoken)
                .flex()
                .items_center()
                .w_full()
                .min_h(px(metric::TOUCH))
                .gap(px(metric::INLINE_GAP))
                .text_points(design.question_size)
                .text_color(rgb(ink))
                .children(open.then_some(mark))
                .child(
                    // What has no room beside the folder goes below it: of the
                    // folder nothing is ever cut off.
                    div()
                        .flex()
                        .flex_1()
                        .flex_wrap()
                        .items_baseline()
                        .min_w_0()
                        .gap_x(px(metric::INSET))
                        .children((!folder.is_empty()).then(|| {
                            div()
                                .max_w_full()
                                .font_weight(weight::SEMIBOLD)
                                .child(folder)
                        }))
                        .children(
                            (!host.is_empty())
                                .then(|| div().max_w_full().child(format!("on {host}"))),
                        )
                        .child(
                            div()
                                .max_w_full()
                                .truncate()
                                .text_color(rgb(name_ink))
                                .child(to.line.shown.clone()),
                        ),
                )
                .children(
                    said.map(|(words, ink)| div().flex_none().text_color(rgb(ink)).child(words)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.leave_out(&tapped, open, cx);
                }))
        });
        let rows: Vec<_> = rows.collect();
        Some(
            div()
                .debug_selector(|| "attention-members".into())
                .flex()
                .flex_none()
                .flex_col()
                .w_full()
                .children(rows)
                .into_any_element(),
        )
    }

    /// A tap on the row of a shared card that is `open`.
    fn leave_out(&mut self, to: &Waiting, open: bool, cx: &mut Context<Self>) {
        self.shell.attention.finger_up();
        if open {
            self.shell.attention.sharing.turn(to);
        }
        cx.notify();
    }

    /// "Yes" and "No" for all whose row is marked, at the places of a single
    /// card's first and last answer, and between them the way to answer one by
    /// one.
    pub(super) fn shared_answers(
        &self,
        card: &CardOf,
        design: &Design,
        room: f32,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let answers = asks(&card.to)?.answers();
        let marked = card.marked();
        let scope = match (marked.len(), card.with.len()) {
            (some, all) if some == all => format!("for all {all}"),
            (some, all) => format!("for {some} of {all}"),
        };
        let words = verbs::words(answers, design.labels);
        let wide = room >= verbs::WIDE;
        let height = px(verbs::height(design));
        let button = |index: usize, cx: &mut Context<Self>| {
            let (button, lit) = self.answer_button(card, &answers[index], design, cx);
            let ink = if lit { color::MUTED } else { color::DISABLED };
            let words = (words[index].0.clone(), scope.clone());
            let button = button.min_h(height).justify_center();
            button.child(verbs::stacked(words, ink))
        };
        let (first, last) = (button(0, cx), button(1, cx));
        let name = format!("attention-apart-{}", control(card.id()));
        let selector = name.clone();
        let all: Vec<Waiting> = card.all().cloned().collect();
        let apart = div()
            .id(gpui::ElementId::Name(name.into()))
            .debug_selector(move || selector.clone())
            .role(Role::Button)
            .aria_label("Ask one by one")
            .flex()
            .items_center()
            .justify_center()
            .min_h(height)
            .rounded(px(radius::CONTROL))
            .border_1()
            .border_color(Hsla::from(tint::SELECTED))
            .text_points(facts::button(design))
            .text_color(rgb(color::ACCENT))
            .child("One by one")
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.shell.attention.finger_up();
                for to in &all {
                    this.shell.attention.sharing.part(to);
                }
                cx.notify();
            }));
        let end = match wide {
            true => room * verbs::END,
            false => (room - verbs::APART) / 2.,
        };
        let (first, last) = (first.w(px(end)), last.w(px(end)));
        let row = div().relative().flex().w_full().gap(px(verbs::APART));
        Some(match wide {
            true => row
                .items_end()
                .child(first)
                .child(apart.flex_1())
                .child(last),
            false => row.flex_col().child(apart.w_full()).child(
                div()
                    .flex()
                    .w_full()
                    .gap(px(verbs::APART))
                    .child(first)
                    .child(last),
            ),
        })
    }

    /// Answers everybody whose row is marked. Those left out ask on cards of
    /// their own.
    pub(super) fn answer_together(&mut self, card: &CardOf, key: &str, cx: &mut Context<Self>) {
        if !self.takes_tap(card.id()) {
            return;
        }
        let marked = card.marked();
        let sharing = &mut self.shell.attention.sharing;
        for member in card.with.iter().filter(|member| member.out) {
            sharing.part(&member.to);
        }
        let ids = marked.iter().map(|to| to.line.row.identity.clone());
        let round = sharing.round(ids.collect());
        for to in &marked {
            self.take_answer((to, key), Some(round), cx);
        }
    }
}

#[cfg(test)]
#[path = "together_tests.rs"]
mod tests;
