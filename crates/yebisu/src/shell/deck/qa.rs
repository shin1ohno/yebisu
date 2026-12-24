//! A night of questions from a file, for the Simulator's screenshots and
//! smoke tests and for the host tests: the slots of a mock core, a helper
//! that takes the answers, and changes at given moments.
//!
//! `YEBISU_DECK_QA=1` starts the app on it, connected to one host.
//! `YEBISU_DECK_QA_FILE` names another file; without it the night in
//! `fixtures/answer-deck/night.json` is played. The file's documents are the
//! contract's (docs/answer-deck.md), with two differences that keep it
//! readable: a slot's `card` is an object, and a recommendation has no
//! digest.
use super::view::Class;
use crate::{
    app::Smoke,
    ask::{self, deck::Standing},
    core_mock::Host,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

const NIGHT: &str = include_str!("../../../fixtures/answer-deck/night.json");
/// How long the helper takes to claim an answer, and then to see it used.
const CLAIM: Duration = Duration::from_millis(300);
const USE: Duration = Duration::from_millis(600);

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    // keep-sorted start
    #[error("the night is not JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("the night's file: {0}")]
    Read(#[from] std::io::Error),
    #[error("the night names no slot \"{0}\"")]
    Slot(String),
    // keep-sorted end
}

/// What happens to a slot after so many answers.
#[derive(Clone, Debug)]
struct Event {
    answers: usize,
    slot: u8,
    value: Value,
    recommendation: Value,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Night {
    slots: Vec<Event>,
    events: Vec<Event>,
}

/// The documents of one entry as the helper writes them.
fn entry(value: &Value, answers: usize) -> Result<Event, Error> {
    let name = value["slot"].as_str().unwrap_or_default();
    let slot = ask::slot_number(name).ok_or_else(|| Error::Slot(name.to_owned()))?;
    let mut document = value["value"].clone();
    let mut recommendation = value["recommendation"].clone();
    if document["card"].is_object() {
        let card = document["card"].to_string();
        if recommendation.is_object() {
            recommendation["v"] = 2.into();
            recommendation["id"] = document["id"].clone();
            recommendation["digest"] = ask::digest::hex(card.as_bytes()).into();
        }
        document["card"] = card.into();
    }
    Ok(Event {
        answers,
        slot,
        value: document,
        recommendation,
    })
}

impl Night {
    pub(crate) fn read(text: &str) -> Result<Self, Error> {
        let night = serde_json::from_str::<Value>(text)?;
        let list = |name: &str| night[name].as_array().cloned().unwrap_or_default();
        Ok(Self {
            slots: list("slots")
                .iter()
                .map(|value| entry(value, 0))
                .collect::<Result<_, _>>()?,
            events: list("events")
                .iter()
                .map(|value| {
                    let answers = value["after_answers"].as_u64().unwrap_or_default();
                    entry(value, usize::try_from(answers).unwrap_or(usize::MAX))
                })
                .collect::<Result<_, _>>()?,
        })
    }

    /// The night of the environment, or the one that is built in.
    pub(crate) fn load() -> Result<Self, Error> {
        match std::env::var_os("YEBISU_DECK_QA_FILE") {
            Some(path) => Self::read(&std::fs::read_to_string(path)?),
            None => Self::read(NIGHT),
        }
    }

    #[cfg(test)]
    pub(crate) fn cards(&self) -> usize {
        self.slots.len()
    }

    /// Fills the slots of `host` and answers for its helper on a thread of
    /// its own, until every event was played and `until` has passed without
    /// an answer.
    pub(crate) fn play(self, host: &Host, until: Duration) -> std::io::Result<()> {
        for event in &self.slots {
            host.doc()
                .set_named_silent(&ask::slot_name(event.slot), event.value.clone());
            host.doc().set_named_silent(
                &ask::recommendation_name(event.slot),
                event.recommendation.clone(),
            );
        }
        let host = host.clone();
        std::thread::Builder::new()
            .name("yebisu-deck-qa".into())
            .spawn(move || self.help(&host, until))?;
        Ok(())
    }

    fn help(mut self, host: &Host, until: Duration) {
        let mut taken = BTreeSet::new();
        // Claimed answers that are used a moment later.
        let mut used = Vec::<(Instant, u8, Value)>::new();
        let mut last = Instant::now();
        while last.elapsed() < until {
            std::thread::sleep(Duration::from_millis(20));
            for slot in 0..ask::SLOTS {
                let name = ask::slot_name(slot);
                let (value, _) = host.doc().named(&name);
                let answer_id = value["answer_id"].as_str().unwrap_or_default().to_owned();
                if value["state"] != "answered" || !taken.insert(answer_id) {
                    continue;
                }
                std::thread::sleep(CLAIM);
                let mut settled = json!({"v": 2, "id": value["id"], "state": "received",
                    "at_ms": ask::now_ms(), "answer_id": value["answer_id"],
                    "choice": value["answer"]["choice"], "from": value["from"],
                    "shown_digest": value["shown_digest"]});
                host.doc().set_named(&name, settled.clone());
                settled["state"] = "applied".into();
                last = Instant::now();
                used.push((last + USE, slot, settled));
            }
            for (_, slot, value) in used.extract_if(.., |(at, _, _)| Instant::now() >= *at) {
                host.doc().set_named(&ask::slot_name(slot), value);
            }
            let count = taken.len();
            for event in self.events.extract_if(.., |event| event.answers <= count) {
                host.doc()
                    .set_named(&ask::recommendation_name(event.slot), event.recommendation);
                host.doc()
                    .set_named(&ask::slot_name(event.slot), event.value);
            }
        }
    }
}

impl Smoke {
    /// `qa.state`'s `deck`: what a smoke test waits for.
    pub(super) fn report_answer_deck(&self, class: Class) {
        crate::qa_ax::report("deck", || self.answer_deck_state(class));
    }

    pub(super) fn answer_deck_state(&self, class: Class) -> Value {
        let deck = &self.shell.deck.deck;
        let visit = self.shell.deck.visit.as_ref();
        let (position, total) = deck.position();
        let (unseen, lines) = deck.unseen();
        let front = deck.front();
        let card = front.and_then(|front| front.item.card());
        let armed = deck.armed(Instant::now());
        let phase = match front.map(|front| front.standing) {
            None => "end",
            Some(Standing::Checking) => "checking",
            Some(Standing::Void(_)) => "void",
            Some(Standing::Live) if deck.draft().typing.is_some() => "typing",
            Some(Standing::Live) if armed.is_some() => "armed",
            Some(Standing::Live) if deck.guarded(Instant::now()) => "guard",
            Some(Standing::Live) => "ready",
        };
        let tally = deck.record().tally;
        json!({
            "open": visit.is_some(),
            "class": class.word(),
            "position": position,
            "total": total,
            "waiting": deck.waiting(),
            "card": card.map(|card| card.id.chars().take(8).collect::<String>()),
            "version": front.and_then(|front| front.item.drawn()).map(|drawn| drawn.version),
            "phase": phase,
            "armed": armed.map(|armed| armed.caution.word()),
            "flags": card.map_or(0, |card| card.flags.len()),
            "unseen_rows": unseen,
            "total_rows": lines,
            "held": deck.held(),
            "sending": deck.on_the_way(),
            "answered": tally.answered,
            "received": tally.delivered,
            "problems": tally.problems,
            "ignored": visit.and_then(|visit| visit.ignored).map(|ignored| ignored.word()),
        })
    }
}

#[cfg(all(target_os = "ios", target_abi = "sim"))]
pub(crate) use simulator::{connect, enabled, launch};

#[cfg(all(target_os = "ios", target_abi = "sim"))]
mod simulator {
    use super::{Host, Night, Smoke};
    use sheprd_core_client::CoreBackend;
    use std::{
        sync::OnceLock,
        time::{Duration, Instant},
    };

    const HOST: &str = "qa@deck";
    /// Longer than any smoke test.
    const NIGHT_LENGTH: Duration = Duration::from_secs(24 * 3600);

    pub(crate) fn enabled() -> bool {
        std::env::var_os("YEBISU_DECK_QA").is_some()
    }

    pub(crate) fn connect() -> crate::Result<CoreBackend> {
        static NIGHT: OnceLock<Host> = OnceLock::new();
        let host = NIGHT.get_or_init(|| {
            let host = Host::default();
            let played = Night::load().map(|night| night.play(&host, NIGHT_LENGTH));
            if !matches!(played, Ok(Ok(()))) {
                eprintln!("yebisu deck QA: {played:?}");
            }
            host
        });
        host.recorded(false).map(|(backend, _)| backend)
    }

    /// Connects the one host and opens the deck once its cards are read.
    pub(crate) fn launch(
        view: &mut Smoke,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Smoke>,
    ) {
        view.setup.busy = false;
        view.setup.hosts = vec![HOST.into()];
        view.shell.deck.links.enabled = true;
        view.select_host_kind(HOST, crate::shell::HerdrKind::Herdr2);
        view.connect_core(cx);
        cx.spawn_in(window, async |weak, cx| {
            let begun = Instant::now();
            while begun.elapsed() < Duration::from_secs(30) {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let done = weak.update_in(cx, |this, window, cx| {
                    if this.answer_deck_waiting() == 0 {
                        return false;
                    }
                    this.open_answer_deck(window, cx);
                    this.answer_deck_open()
                });
                if done.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
    }
}
