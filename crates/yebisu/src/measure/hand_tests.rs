//! What is told of keys: of all that is typed in one go no more than four,
//! whatever the agents do meanwhile, and the moment of every answer. Against
//! hosts: `ux_lab/measured.rs`.
use super::*;
use crate::measure::{
    Watch,
    line::Head,
    reading::{directory, lines},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::PathBuf};

const BEGIN: Ms = 1_000_000;

/// A recorder, its hand, and a host whose agents are told by hand.
struct Room {
    recorder: Recorder,
    root: PathBuf,
    watch: Watch,
    hand: Hand,
    waits: BTreeMap<&'static str, bool>,
}

impl Room {
    fn new(name: &str) -> Self {
        let root = directory(name);
        let recorder = Recorder::default();
        recorder.write_to(root.clone());
        let head = Head {
            begin: BEGIN,
            pressed: true,
            new: false,
            device: None,
            front: true,
        };
        recorder.begin(head).unwrap_or_else(|e| panic!("{e}"));
        let watch = Watch::new(recorder.clone(), "studio", "default");
        watch.connected("one");
        Self {
            recorder,
            root,
            watch,
            hand: Hand::default(),
            waits: BTreeMap::new(),
        }
    }

    /// Whether this agent waits now.
    fn is(&mut self, agent: &'static str, waits: bool) {
        // The moment of a question is the clock's, and it is another one.
        std::thread::sleep(std::time::Duration::from_millis(2));
        self.waits.insert(agent, waits);
        self.watch.says(now(), self.waits.clone());
    }

    /// A key that goes to this agent, as the app tells of it.
    fn types(&mut self, agent: &str, at: Ms) {
        self.hand.key(&self.recorder, at);
        let known = self.recorder.agent("studio", "default", agent);
        if let Some((_, Some(wait))) = known {
            self.hand.sent(&self.recorder, wait, at);
        }
    }

    /// What the hand wrote down, without the agents' own lines.
    fn told(mut self) -> Vec<Value> {
        self.hand.end_typing(&self.recorder);
        self.recorder.end();
        let mut lines = lines(&self.root);
        lines.retain(|line| line["e"] == "key" || line["e"] == "sent");
        lines
    }
}

/// A moment to come: what is asked until then began before it.
fn later(ms: Ms) -> Ms {
    now() + 1_000 + ms
}

/// Another agent asks or goes on at every letter. However long the word is,
/// the file tells of it the same: that it was typed, and until when.
#[test]
fn what_others_do_tells_nothing_of_a_word() {
    for to in ["waits", "works"] {
        let shape = |letters: Ms| {
            let mut room = Room::new("hand-others");
            room.is("works", false);
            room.is("waits", true);
            let begin = later(0);
            for letter in 0..letters {
                let at = begin + letter * 6_000 / (letters - 1);
                room.types(to, at);
                room.is("other", letter % 2 == 0);
                room.hand.settle(&room.recorder, at);
            }
            let mut told = room.told();
            for line in &mut told {
                let at = line["t"].as_i64().unwrap_or_else(|| panic!("{line}"));
                line["t"] = (at - (begin - BEGIN)).into();
                if let Some(until) = line["until"].as_i64() {
                    line["until"] = (until - (begin - BEGIN)).into();
                }
            }
            told
        };
        let word = shape(7);
        assert_eq!(word, shape(25), "{to}");
        let expected = match to {
            "waits" => json!({"t": 0, "e": "key", "n": 4, "a": 2, "until": 6_000}),
            _ => json!({"t": 0, "e": "key", "n": 4}),
        };
        assert_eq!(word, [expected]);
    }
}

/// An agent that asks again and again while somebody types to it gets a line
/// for every question it was answered, and all of them tell four keys.
#[test]
fn every_answer_has_its_moment_and_all_of_them_four_keys() {
    let mut room = Room::new("hand-again");
    room.is("t1", false);
    let begin = later(0);
    // Typed before it asked anything.
    room.types("t1", begin - 5_000);
    for question in 1..=4 {
        room.is("t1", true);
        let at = begin + question * 1_000;
        room.types("t1", at);
        room.types("t1", at + 200);
        room.is("t1", false);
        room.hand.settle(&room.recorder, at + 300);
    }
    let of = |line: &Value| {
        let at = |name: &str| line[name].as_i64().map(|at| at - (begin - BEGIN));
        (at("t"), line["n"].as_i64(), at("until"))
    };
    let told: Vec<_> = room.told().iter().map(of).collect();
    let expected = [
        (Some(-5_000), Some(1), None),
        (Some(1_000), Some(2), Some(1_200)),
        (Some(2_000), Some(1), Some(2_200)),
        (Some(3_200), None, None),
        (Some(4_200), None, None),
    ];
    assert_eq!(told, expected);
}

/// A touch, another terminal and a long rest are the hand's own: after them
/// keys are told again.
#[test]
fn only_the_hand_begins_anew() {
    let mut room = Room::new("hand-anew");
    room.is("t1", false);
    let counts = |room: Room| -> Vec<Option<i64>> {
        room.told().iter().map(|line| line["n"].as_i64()).collect()
    };
    let type_six = |room: &mut Room, at: Ms| {
        for key in 0..6 {
            room.types("t1", at + key * 100);
        }
    };
    type_six(&mut room, 0);
    // What the app says of itself, as when it leaves the front.
    if let Some(typing) = &mut room.hand.typing {
        typing.tell(&room.recorder);
    }
    type_six(&mut room, 1_000);
    room.hand.end_typing(&room.recorder);
    type_six(&mut room, 2_000);
    room.hand.settle(&room.recorder, 2_500 + PAUSE);
    type_six(&mut room, 2_600 + PAUSE);
    type_six(&mut room, 3_200 + 2 * PAUSE);
    assert_eq!(counts(room), [Some(4); 4]);
}

/// A chord that answers a card is for its agent, and what was typed before it
/// for the one in the terminal.
#[test]
fn a_key_for_another_agent_takes_no_answer_away() {
    let mut room = Room::new("hand-chord");
    room.is("t1", true);
    room.is("t2", true);
    let at = later(0);
    room.types("t1", at);
    room.types("t1", at + 300);
    room.types("t2", at + 900);
    let told = room.told();
    let of = |line: &Value| (line["a"].as_i64(), line["n"].as_i64());
    let told: Vec<_> = told.iter().map(of).collect();
    assert_eq!(told, [(Some(1), Some(2)), (Some(2), Some(1))]);
}
