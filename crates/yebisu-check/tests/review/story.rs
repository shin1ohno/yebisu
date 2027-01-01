//! A session as its files tell it, and deliberate faults in it.
use serde_json::{Value, json};
use yebisu_check::{
    catalog::Catalog,
    event::{Event, Header, PaneSize, Stamped},
    result::{Build, ClaimResult, Environment, Kept, Status, items},
    review::{Files, Finding, review},
};

pub const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
pub const DATE: &str = "2027-01-02T09:30:00+09:00";

/// One gesture `one` about some items, and the gesture `end` that asks.
#[derive(Clone)]
pub struct Story {
    pub catalog: Value,
    pub events: Vec<Event>,
    /// Milliseconds after the event before, where it is not 10.
    pub gaps: Vec<(usize, u64)>,
    pub results: Option<Kept>,
}

pub fn event(json: Value) -> Event {
    match serde_json::from_value(json.clone()) {
        Ok(event) => event,
        Err(error) => panic!("{json}: {error}"),
    }
}

pub fn header() -> Header {
    Header {
        date: DATE.into(),
        commit: SHA.into(),
        sdk: SHA.into(),
        host: "h1".into(),
        kind: Some(yebisu_check::event::Kind::Herdr1),
        version: Some("0.9.0".into()),
        generation: Some(3),
        prefix: Some("ctrl-b".into()),
        prefix_from: Some("default".into()),
        hardware: Some(true),
        language: Some("ja-JP".into()),
        report_all: Some(false),
        host_report_all: Some(false),
        composed: false,
        pane: Some(PaneSize {
            columns: 80,
            rows: 24,
            w: 800.,
            h: 480.,
        }),
        filled: Some(1),
        options: [
            ("shortcut_style", json!("ipad")),
            ("terminal_priority", json!(false)),
            ("server_keybindings", json!("on")),
        ]
        .map(|(name, value)| (name.to_owned(), value))
        .into(),
    }
}

/// What an ordinary session has of the gesture `one` about `items`, before the
/// hand does anything.
pub fn story(items: &[&str]) -> Story {
    let gesture = |id: &str, items: &[&str]| {
        // What the app does alone is no run of a step.
        let (source, check) = if id == "one" {
            let what = json!({"is": "any_input"});
            (
                "hand",
                json!({"check": "seen", "what": what, "times": {"at_least": 1}}),
            )
        } else {
            ("auto", json!({"check": "auto", "name": "x"}))
        };
        json!({"id": id, "stage": "s", "title": id, "steps": ["x"], "seconds": 5,
            "prepare": [{"do": "open", "host": "h1"}],
            "claims": [{"items": items, "say": "x", "source": source, "checks": [check]}]})
    };
    let events = [
        json!({"k": "launch", "pid": 7}),
        json!({"k": "gesture", "id": "one", "attempt": 1}),
        json!({"k": "screen", "key": "dialed.practice", "value": 1}),
        json!({"k": "screen", "key": "dialed.other", "value": 0}),
        json!({"k": "screen", "key": "mode.options.return_policy", "value": "automatic"}),
        json!({"k": "hello", "host": "h1", "kind": "herdr1", "version": "0.9.0", "generation": 3,
            "codecs": ["zstd"], "methods": ["pane.copy_search"]}),
        json!({"k": "request", "host": "h1", "method": "attach", "args": {"link": 1}}),
        json!({"k": "link", "host": "h1", "state": "connected", "generation": 4}),
        json!({"k": "frame", "host": "h1", "generation": 4, "columns": 80, "rows": 24,
            "marks": ["h1/p1"]}),
        json!({"k": "gesture", "id": "one", "attempt": 1}),
    ];
    let mut events: Vec<Event> = events.into_iter().map(event).collect();
    events.push(Event::Header(Box::new(header())));
    Story {
        catalog: json!({"id": "c", "stages": [{"id": "s", "title": "s", "setup": []}],
            "gestures": [gesture("one", items), gesture("end", &["end/1"])]}),
        events,
        gaps: Vec::new(),
        results: None,
    }
}

impl Story {
    pub fn with(mut self, events: &[Value]) -> Self {
        self.events.extend(events.iter().cloned().map(event));
        self
    }

    /// The same with an event from before the owner's turn.
    pub fn before_the_turn(mut self, json: Value) -> Self {
        let turn = self
            .events
            .iter()
            .rposition(|event| matches!(event, Event::Gesture { .. }));
        self.events.insert(turn.unwrap_or(0), event(json));
        self
    }

    /// The same, `ms` after what came before.
    pub fn after(mut self, ms: u64, json: Value) -> Self {
        self.gaps.push((self.events.len(), ms));
        self.events.push(event(json));
        self
    }

    /// The gesture is over and has this result; the gesture that asks begins.
    pub fn ends(mut self, status: Status) -> Self {
        let first = self
            .events
            .iter()
            .rposition(|event| matches!(event, Event::Gesture { .. }));
        let claims = vec![ClaimResult {
            items: self.named("one"),
            gesture: "one".into(),
            instead_of: None,
            attempt: 1,
            say: "x".into(),
            source: yebisu_check::catalog::Source::Auto,
            status,
            why: if status == Status::Pass { "" } else { "reason" }.into(),
            at: Vec::new(),
            events: (seq(first.unwrap_or(0)), seq(self.events.len() - 1)),
            ms: 0,
            notes: Vec::new(),
        }];
        self.results = Some(Kept {
            build: Build {
                commit: SHA.into(),
                version: "0.1.1 (2)".into(),
                sdk: SHA.into(),
                fork: SHA.into(),
                model: "iPad16,1".into(),
                os: "26.1".into(),
                environment: Environment::Device,
            },
            session: "20270102T003000Z".into(),
            started: DATE.into(),
            finished: false,
            items: items(&claims),
            claims,
        });
        self.events
            .push(event(json!({"k": "gesture", "id": "end", "attempt": 1})));
        self
    }

    fn named(&self, id: &str) -> Vec<String> {
        let gestures = self.catalog["gestures"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let gesture = gestures.iter().find(|one| one["id"] == id);
        let items = gesture.map(|one| one["claims"][0]["items"].clone());
        serde_json::from_value(items.unwrap_or_default()).unwrap_or_default()
    }

    pub fn kept(&mut self) -> &mut Kept {
        self.results
            .as_mut()
            .unwrap_or_else(|| panic!("no results"))
    }

    /// Changes the header of the gesture.
    pub fn header(mut self, change: impl Fn(&mut Header)) -> Self {
        for event in &mut self.events {
            if let Event::Header(header) = event {
                change(header);
            }
        }
        self
    }

    pub fn without(mut self, drop: impl Fn(&Event) -> bool) -> Self {
        self.events.retain(|event| !drop(event));
        self
    }

    /// Writes other parts into every event that `of` picks.
    pub fn change(mut self, of: impl Fn(&Event) -> bool, parts: Value) -> Self {
        let mut changed = 0;
        for one in self.events.iter_mut().filter(|event| of(event)) {
            let mut json = json!(one);
            for (name, part) in parts.as_object().into_iter().flatten() {
                json[name] = part.clone();
            }
            *one = event(json);
            changed += 1;
        }
        assert!(changed > 0, "nothing to change");
        self
    }

    pub fn stamped(&self) -> Vec<Stamped> {
        let mut ms = 0;
        let events = self.events.iter().enumerate();
        events
            .map(|(index, event)| {
                let gap = self.gaps.iter().find(|(at, _)| *at == index);
                ms += gap.map_or(10, |(_, gap)| *gap);
                Stamped {
                    ms,
                    seq: seq(index),
                    event: event.clone(),
                }
            })
            .collect()
    }

    pub fn finds(&self, name: &str) -> Finding {
        let catalog = Catalog::parse(&self.catalog.to_string()).unwrap_or_else(|e| panic!("{e}"));
        let files = Files {
            catalog: &catalog,
            events: &self.stamped(),
            results: self.results.as_ref(),
            gesture: "end",
        };
        review(name, &files).unwrap_or_else(|| panic!("no check {name}"))
    }
}

pub fn seq(index: usize) -> u64 {
    index as u64 + 1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    Good,
    Bad,
    Open,
}

/// Runs `name` on each story: what it must find, and a word it must say.
#[track_caller]
pub fn table(name: &str, cases: Vec<(&str, Want, &str, Story)>) {
    let mut wrong = Vec::new();
    for (case, want, says, story) in cases {
        let found = story.finds(name);
        let is = match &found {
            Finding::Good(_) => Want::Good,
            Finding::Bad(_) => Want::Bad,
            Finding::Open(_) => Want::Open,
        };
        if is != want || !found.text().contains(says) {
            wrong.push(format!(
                "{name}, {case}: {found:?}, not {want:?} with {says:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
