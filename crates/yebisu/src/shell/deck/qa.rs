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
//!
//! An event writes a slot again: after so many answers (`after_answers`),
//! while a finger is down on the slot's question (`on_down`: `true`, or the
//! button by its `press` name), or once that question was on the screen for a
//! while (`after_shown_ms`). A slot whose
//! `helper` is `absent` never has its answer taken, and where it is `terminal`
//! the terminal had decided before the answer came. `blocked` gives a mock
//! terminal a status of its own, which makes a notice.
use super::{decision::alerts, tap::Tap, view::Class};
use crate::{
    app::Smoke,
    ask::{
        self,
        deck::{
            Content, Draft, Item, Standing,
            press::{numbered, recommended},
        },
        model::{Card, QuestionKind},
    },
    core_mock::Host,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

mod watch;

pub(crate) use watch::{Watch, press};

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

/// When a slot is written again.
#[derive(Clone, Debug, PartialEq, Eq)]
enum When {
    Answers(usize),
    /// A finger is down on the question the slot holds, on this button if
    /// one is named.
    Finger(Option<String>),
    /// That question was on the screen for so long.
    Shown(Duration),
}

impl When {
    fn read(value: &Value) -> Self {
        let down = &value["on_down"];
        if *down == true || down.is_string() {
            return Self::Finger(down.as_str().map(str::to_owned));
        }
        if let Some(shown) = value["after_shown_ms"].as_u64() {
            return Self::Shown(Duration::from_millis(shown));
        }
        let answers = value["after_answers"].as_u64().unwrap_or_default();
        Self::Answers(usize::try_from(answers).unwrap_or(usize::MAX))
    }

    /// Whether it is time, after `answers`, for the slot of question `id`.
    fn due(&self, answers: usize, id: &str, watch: &Watch) -> bool {
        match self {
            Self::Answers(count) => *count <= answers,
            Self::Finger(button) => watch.touches(id, button.as_deref()),
            Self::Shown(time) => watch.shows(id, *time),
        }
    }

    fn word(&self) -> &'static str {
        match self {
            Self::Answers(_) => "answers",
            Self::Finger(_) => "finger",
            Self::Shown(_) => "shown",
        }
    }
}

#[derive(Clone, Debug)]
struct Event {
    when: When,
    slot: u8,
    value: Value,
    recommendation: Value,
}

#[derive(Clone, Default)]
pub(crate) struct Night {
    slots: Vec<Event>,
    events: Vec<Event>,
    /// The slots whose answers nobody takes.
    absent: BTreeSet<u8>,
    /// Those that the terminal had decided before.
    decided: BTreeSet<u8>,
    /// Terminals of the mock core with the status they report.
    blocked: Vec<(String, Value)>,
    watch: Watch,
}

/// The documents of one entry as the helper writes them.
fn entry(value: &Value) -> Result<Event, Error> {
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
        when: When::read(value),
        slot,
        value: document,
        recommendation,
    })
}

impl Night {
    pub(crate) fn read(text: &str) -> Result<Self, Error> {
        let night = serde_json::from_str::<Value>(text)?;
        let list = |name: &str| night[name].as_array().cloned().unwrap_or_default();
        let entries = |name: &str| list(name).iter().map(entry).collect::<Result<Vec<_>, _>>();
        let helped = |by: &str| {
            let slots = list("slots")
                .into_iter()
                .filter(|slot| slot["helper"] == by);
            slots
                .filter_map(|slot| ask::slot_number(slot["slot"].as_str()?))
                .collect()
        };
        let blocked = list("blocked")
            .iter()
            .filter_map(|one| Some((one["terminal"].as_str()?.to_owned(), one["status"].clone())))
            .collect();
        Ok(Self {
            slots: entries("slots")?,
            events: entries("events")?,
            absent: helped("absent"),
            decided: helped("terminal"),
            blocked,
            watch: Watch::default(),
        })
    }

    /// The same night with its steps told to `watch`.
    pub(crate) fn watched(mut self, watch: Watch) -> Self {
        self.watch = watch;
        self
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

    /// The question that stood in `slot` at `version`: one from the
    /// beginning, or the one an event put there.
    #[cfg(test)]
    pub(crate) fn asked(&self, slot: u8, version: u64) -> Option<Value> {
        let of = |entries: &[Event]| {
            let entry = entries.iter().find(|entry| entry.slot == slot);
            entry.map(|entry| entry.value.clone())
        };
        let first = of(&self.slots).filter(|_| version == 1);
        first.or_else(|| of(&self.events))
    }

    /// Fills the slots of `host` and answers for its helper on a thread of
    /// its own, until every event was played and `until` has passed without
    /// an answer.
    pub(crate) fn play(self, host: &Host, until: Duration) -> std::io::Result<()> {
        let mut open = BTreeMap::new();
        for event in &self.slots {
            let version = host
                .doc()
                .set_named_silent(&ask::slot_name(event.slot), event.value.clone());
            host.doc().set_named_silent(
                &ask::recommendation_name(event.slot),
                event.recommendation.clone(),
            );
            open.insert(event.slot, Asked::of(version, &event.value));
        }
        for (terminal, status) in &self.blocked {
            host.doc().set_status(terminal, status.clone());
        }
        let host = host.clone();
        std::thread::Builder::new()
            .name("yebisu-deck-qa".into())
            .spawn(move || self.help(&host, open, until))?;
        Ok(())
    }

    fn help(mut self, host: &Host, mut open: BTreeMap<u8, Asked>, until: Duration) {
        let mut taken = BTreeSet::new();
        // Answers that were seen, taken or not.
        let mut noted = BTreeSet::new();
        // Claimed answers that are used a moment later.
        let mut used = Vec::<(Instant, u8, Value)>::new();
        let mut last = Instant::now();
        while last.elapsed() < until {
            std::thread::sleep(Duration::from_millis(20));
            for slot in 0..ask::SLOTS {
                let name = ask::slot_name(slot);
                let (value, version) = host.doc().named(&name);
                // The deck writes an open question again as it was, to stop
                // an answer of an earlier run.
                if value["state"] == "open"
                    && let Some(asked) = open.get_mut(&slot)
                    && asked.version != version
                {
                    *asked = Asked::of(version, &value);
                }
                if value["state"] != "answered" {
                    continue;
                }
                let answer_id = value["answer_id"].as_str().unwrap_or_default().to_owned();
                if noted.insert(answer_id.clone()) {
                    let asked = open.get(&slot);
                    self.watch
                        .note("answer", receipt(slot, version, &value, asked));
                }
                if self.absent.contains(&slot) || !taken.insert(answer_id) {
                    continue;
                }
                std::thread::sleep(CLAIM);
                let mut settled = json!({"v": 2, "id": value["id"], "state": "received",
                    "at_ms": ask::now_ms(), "answer_id": value["answer_id"],
                    "choice": value["answer"]["choice"], "from": value["from"],
                    "shown_digest": value["shown_digest"]});
                if self.decided.contains(&slot) {
                    settled["state"] = "superseded".into();
                    settled["why"] = "terminal".into();
                    host.doc().set_named(&name, settled);
                    last = Instant::now();
                    continue;
                }
                host.doc().set_named(&name, settled.clone());
                settled["state"] = "applied".into();
                last = Instant::now();
                used.push((last + USE, slot, settled));
            }
            for (_, slot, value) in used.extract_if(.., |(at, _, _)| Instant::now() >= *at) {
                host.doc().set_named(&ask::slot_name(slot), value);
            }
            let count = taken.len();
            let watch = &self.watch;
            let due = |event: &mut Event| {
                let asked = open.get(&event.slot);
                let id = asked.map_or("", |asked| &asked.id);
                event.when.due(count, id, watch)
            };
            for event in self.events.extract_if(.., due).collect::<Vec<_>>() {
                host.doc()
                    .set_named(&ask::recommendation_name(event.slot), event.recommendation);
                let asked = event.value.clone();
                let version = host
                    .doc()
                    .set_named(&ask::slot_name(event.slot), event.value);
                let asked = Asked::of(version, &asked);
                self.watch.note(
                    "event",
                    json!({"slot": event.slot, "when": event.when.word(),
                        "was": open.get(&event.slot).map(|old| old.id.clone()),
                        "id": asked.id, "version": version}),
                );
                open.insert(event.slot, asked);
            }
        }
    }
}

/// The question a slot last held open, as the helper wrote it.
struct Asked {
    version: u64,
    id: String,
    digest: String,
}

impl Asked {
    fn of(version: u64, value: &Value) -> Self {
        let card = value["card"].as_str().unwrap_or_default();
        Self {
            version,
            id: value["id"].as_str().unwrap_or_default().to_owned(),
            digest: ask::digest::hex(card.as_bytes()),
        }
    }
}

/// The line of an answer that arrived in `slot`: what it says it was drawn
/// from, beside what the slot held.
fn receipt(slot: u8, version: u64, value: &Value, asked: Option<&Asked>) -> Value {
    let answer = &value["answer"];
    let options = answer["answers"].as_array().map(|answers| {
        let options = answers.iter().map(|given| given["options"].clone());
        options.collect::<Vec<_>>()
    });
    json!({
        "slot": slot,
        "id": value["id"],
        "version": version,
        "shown_digest": value["shown_digest"],
        "choice": answer["choice"],
        "options": options,
        "text": answer["text"].as_str().map_or(0, |text| text.chars().count()),
        "asked_id": asked.map(|asked| asked.id.clone()),
        "asked_version": asked.map(|asked| asked.version),
        "asked_digest": asked.map(|asked| asked.digest.clone()),
    })
}

/// What kind of card it is, in a word.
fn kind(item: &Item) -> &'static str {
    let card = match &item.content {
        Content::Question { card, .. } => card,
        Content::Undelivered { .. } => return "undelivered",
        Content::Unreadable { .. } => return "unreadable",
        Content::Notice(_) => return "notice",
    };
    let asks = &card.question.asks;
    if card.question.kind == QuestionKind::Plan {
        "plan"
    } else if asks.len() > 1 {
        "questions"
    } else if asks.iter().any(|ask| ask.multi) {
        "multi"
    } else if !asks.is_empty() {
        "question"
    } else if !card.question.files.is_empty() {
        "diff"
    } else {
        "command"
    }
}

/// The recommended answer as `press` would name it, `null` without one.
fn suggested(item: &Item, card: &Card) -> Value {
    let made = item.recommendation();
    let Some(reply) = made.and_then(|made| recommended(card, made)) else {
        return Value::Null;
    };
    let options = reply.answers.iter().map(|given| given.options.clone());
    json!({"choice": reply.choice, "options": options.collect::<Vec<_>>(),
        "text": reply.text.is_some()})
}

/// The options picked so far, for each ask.
fn ticks(card: &Card, draft: &Draft) -> Vec<Vec<usize>> {
    let asks = card.question.asks.iter().enumerate();
    asks.map(|(place, ask)| {
        let options = 0..ask.options.len();
        options.filter(|at| draft.picked(place, *at)).collect()
    })
    .collect()
}

/// What a touch was on, as `press` names it.
pub(super) fn tapped(tap: &Tap) -> String {
    match tap {
        Tap::Press(pressed) => press(pressed),
        other => format!("{other:?}").to_lowercase(),
    }
}

impl Smoke {
    /// `name` was pressed on the card on the screen.
    pub(super) fn note_deck_down(&self, by: &str, name: &str) {
        let card = self.shell.deck.deck.current().and_then(Item::card);
        let id = card.map(|card| card.id.as_str());
        self.shell.deck.qa.down(by, name, id);
    }

    /// A key went down while the deck has the keys, whatever it does.
    pub(super) fn note_deck_key_down(&self, event: &gpui::KeyDownEvent, window: &gpui::Window) {
        let visit = self.shell.deck.visit.as_ref();
        let on_card = visit.is_some_and(|visit| visit.focus.is_focused(window));
        self.shell
            .deck
            .qa
            .key(json!({"key": event.keystroke.key, "held": event.is_held, "on_card": on_card}));
    }

    /// `qa.state`'s `deck`: what a smoke test waits for.
    pub(super) fn report_answer_deck(&self, class: Class) {
        let front = self.shell.deck.deck.front();
        let kind = front.map_or("end", |front| kind(&front.item));
        self.shell.deck.qa.drew(front, kind);
        crate::qa_ax::report("deck", || self.answer_deck_state(class));
    }

    pub(super) fn answer_deck_state(&self, class: Class) -> Value {
        let deck = &self.shell.deck.deck;
        let visit = self.shell.deck.visit.as_ref();
        let (position, total) = deck.position();
        let (unseen, lines) = deck.unseen();
        let front = deck.front();
        let card = front.and_then(|front| front.item.card());
        let armed = deck.armed(super::clock::now());
        let phase = match front.map(|front| front.standing) {
            None => "end",
            Some(Standing::Checking) => "checking",
            Some(Standing::Void(_)) => "void",
            Some(Standing::Live) if deck.draft().typing.is_some() => "typing",
            Some(Standing::Live) if armed.is_some() => "armed",
            Some(Standing::Live) if deck.ready(super::clock::now()).is_none() => "guard",
            Some(Standing::Live) => "ready",
        };
        let tally = deck.tally();
        let question = front.filter(|front| front.item.drawn().is_some());
        let buttons = question.and_then(|front| front.item.card()).map(|card| {
            let buttons = numbered(card, deck.draft().active);
            let buttons = buttons.iter();
            buttons
                .map(|button| json!([button.number, press(&button.press)]))
                .collect::<Vec<_>>()
        });
        json!({
            "open": visit.is_some(),
            "class": class.word(),
            "position": position,
            "total": total,
            "waiting": deck.waiting(),
            "card": card.map(|card| card.id.chars().take(8).collect::<String>()),
            "version": front.and_then(|front| front.item.drawn()).map(|drawn| drawn.version),
            "type": front.map(|front| kind(&front.item)),
            "changed_lines": card.map(|card| card.changed_lines()),
            "back": front.is_some_and(|front| front.item.flag.is_some()),
            "choices": buttons,
            "keys": self.shell.deck.qa.keys(),
            "notes": deck.record().notes().len(),
            "alerts": card.map_or(0, |card| alerts(card).len()),
            "aside": visit.and_then(|visit| visit.aside).map(|aside| format!("{aside:?}")),
            "page": deck.page(),
            "ask": deck.draft().active,
            "ticks": question.and_then(|front| Some(ticks(front.item.card()?, deck.draft()))),
            "suggested": question
                .and_then(|front| Some(suggested(&front.item, front.item.card()?))),
            "phase": phase,
            "ready": deck.ready(super::clock::now()).is_some(),
            "press_counts": self.shell.deck.press_counts(super::clock::now()),
            "return_counts": self.shell.deck.return_counts(super::clock::now()),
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
pub(crate) use simulator::{connect, enabled, journal_root, launch};

#[cfg(all(target_os = "ios", target_abi = "sim"))]
mod simulator {
    use super::{Host, Night, Smoke, Watch};
    use sheprd_core_client::CoreBackend;
    use std::{
        path::PathBuf,
        sync::OnceLock,
        time::{Duration, Instant},
    };

    const HOST: &str = "qa@deck";
    /// Longer than any smoke test.
    const NIGHT_LENGTH: Duration = Duration::from_secs(24 * 3600);

    pub(crate) fn enabled() -> bool {
        std::env::var_os("YEBISU_DECK_QA").is_some()
    }

    /// `YEBISU_DECK_QA_LOG` names a file in the app's Documents, and
    /// `YEBISU_DECK_QA_WIDTH` the points a narrow window would have.
    fn watch() -> Watch {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let log = std::env::var_os("YEBISU_DECK_QA_LOG")
            .and_then(|name| Some(home?.join("Documents").join(name)));
        let width = std::env::var("YEBISU_DECK_QA_WIDTH");
        let width = width.ok().and_then(|width| width.parse().ok());
        Watch::new(log, width).unwrap_or_else(|error| {
            eprintln!("yebisu deck QA log: {error}");
            Watch::default()
        })
    }

    fn night() -> &'static (Host, Watch) {
        static NIGHT: OnceLock<(Host, Watch)> = OnceLock::new();
        NIGHT.get_or_init(|| {
            let (host, watch) = (Host::default(), watch());
            let night = Night::load().map(|night| night.watched(watch.clone()));
            let played = night.map(|night| night.play(&host, NIGHT_LENGTH));
            if !matches!(played, Ok(Ok(()))) {
                eprintln!("yebisu deck QA: {played:?}");
            }
            (host, watch)
        })
    }

    /// A record of its own for every launch: what an earlier night left
    /// unfinished would be a note on this one.
    pub(crate) fn journal_root() -> Option<PathBuf> {
        let root = std::env::temp_dir().join(format!("yebisu-deck-{}", std::process::id()));
        std::fs::create_dir_all(&root)
            .inspect_err(|error| eprintln!("yebisu deck QA record: {error}"))
            .ok()?;
        Some(root)
    }

    pub(crate) fn connect() -> crate::Result<CoreBackend> {
        night().0.recorded(false).map(|(backend, _)| backend)
    }

    /// Connects the one host and opens the deck once its cards are read.
    /// Then it has `qa.state` tell when what is on the screen takes presses,
    /// and Return: nothing else draws at that moment.
    pub(crate) fn launch(
        view: &mut Smoke,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Smoke>,
    ) {
        view.setup.busy = false;
        view.setup.hosts = vec![HOST.into()];
        view.shell.deck.links.enabled = true;
        view.shell.deck.qa = night().1.clone();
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
            let mut told = (false, false, false);
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let seen = weak.update(cx, |this, cx| {
                    let now = crate::shell::deck::clock::now();
                    let deck = &this.shell.deck;
                    let takes = (
                        deck.deck.ready(now).is_some(),
                        deck.press_counts(now),
                        deck.return_counts(now),
                    );
                    if takes != told {
                        cx.notify();
                    }
                    takes
                });
                let Ok(takes) = seen else { break };
                told = takes;
            }
        })
        .detach();
    }
}

#[cfg(test)]
#[path = "qa/tests.rs"]
mod tests;
