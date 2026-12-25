//! A made-up night for the tests of the screens: 20 agents on two hosts, one
//! of them asleep since the evening. What the screens ask for is noted, so a
//! test can say what a touch did.
use crate::recordings::{
    Found, Night, State,
    pages::{Page, TextLine, Turn},
    play::{Command, Mark, Picture, Stage, Timeline},
    search::{Hit, Scope},
    state::{HostNight, HostState, Shelf, Shown, Sync, Why},
};
use sheprd_client::protocol::{CellData, FrameData};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use yebisu_recall::{
    model::{Gap, GapCause, HostId, Moment, Origin, Place, TerminalUid},
    replay::{Activity, Stretch},
    report::{
        By, Counts, Evidence, Fact, Lane, Missing, NamedBy, Outcome, Report, Row, Silence, Span,
        State as LaneState, Statement, Supervisor,
    },
    sync::{Action, Health},
};

const MINUTE: u64 = 60_000;
/// Fri 25 Dec 2026, 07:02 in the zone of the tests.
pub(crate) const NOW: Moment = Moment(1_798_182_120_000);
/// Thu 24 Dec, 23:30.
pub(crate) const FROM: Moment = Moment(NOW.0 - 452 * MINUTE);
/// The tests' zone: UTC, whatever the machine has.
pub(crate) const ZONE: super::words::Zone = super::words::Zone::Fixed(0);

/// `minutes` after the start of the night.
pub(crate) fn at(minutes: u64) -> Moment {
    FROM.plus(minutes * MINUTE)
}

pub(crate) fn uid(number: u8) -> TerminalUid {
    TerminalUid([number; 16])
}

/// What the screens asked for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Wish {
    Report(Moment, Moment),
    Search(String, Scope, u64),
    Player(TerminalUid),
    Pages(TerminalUid),
    Command(Command),
    Turn(Turn),
    Control(String, TerminalUid, Action),
    Retry(String),
    StartOver,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Fake {
    inner: Rc<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    wishes: RefCell<Vec<Wish>>,
    state: RefCell<Arc<State>>,
    night: RefCell<Option<Arc<Night>>>,
    found: RefCell<Option<Arc<Found>>>,
    recent: RefCell<Vec<String>>,
    picture: RefCell<Option<Arc<Picture>>>,
    timeline: RefCell<Option<Arc<Timeline>>>,
    stage: Cell<Stage>,
    page: RefCell<Option<Arc<Page>>>,
    sent: Cell<u64>,
}

impl Fake {
    /// The usual night, with nothing searched and nothing opened.
    pub(crate) fn night_of_twenty() -> Self {
        let fake = Self::default();
        fake.inner.state.replace(Arc::new(state()));
        fake.inner.night.replace(Some(Arc::new(night())));
        fake.inner.stage.set(Stage::Ready);
        fake.inner.timeline.replace(Some(Arc::new(timeline())));
        fake.inner
            .picture
            .replace(Some(Arc::new(picture(at(152), 1))));
        fake
    }

    /// The wishes since the last call.
    pub(crate) fn wishes(&self) -> Vec<Wish> {
        self.inner.wishes.take()
    }

    fn wish(&self, wish: Wish) {
        self.inner.wishes.borrow_mut().push(wish);
    }

    fn sent(&self) -> u64 {
        let sent = self.inner.sent.get() + 1;
        self.inner.sent.set(sent);
        sent
    }

    pub(crate) fn set_state(&self, state: State) {
        self.inner.state.replace(Arc::new(state));
    }
    pub(crate) fn set_night(&self, night: Option<Night>) {
        self.inner.night.replace(night.map(Arc::new));
    }
    pub(crate) fn set_found(&self, found: Found) {
        self.inner.found.replace(Some(Arc::new(found)));
    }
    pub(crate) fn set_picture(&self, picture: Picture) {
        self.inner.picture.replace(Some(Arc::new(picture)));
    }
    pub(crate) fn set_stage(&self, stage: Stage) {
        self.inner.stage.set(stage);
    }
    pub(crate) fn set_page(&self, page: Page) {
        self.inner.page.replace(Some(Arc::new(page)));
    }
    /// The number of the latest command or turn.
    pub(crate) fn latest(&self) -> u64 {
        self.inner.sent.get()
    }

    pub(super) fn state(&self) -> Arc<State> {
        Arc::clone(&self.inner.state.borrow())
    }
    pub(super) fn asked(&self, from: Moment, to: Moment) {
        self.wish(Wish::Report(from, to));
    }
    pub(super) fn night(&self) -> Option<Arc<Night>> {
        self.inner.night.borrow().clone()
    }
    pub(super) fn search(&self, query: &str, scope: Scope, generation: u64) {
        self.wish(Wish::Search(query.into(), scope, generation));
    }
    pub(super) fn recent(&self) -> Arc<[String]> {
        self.inner.recent.borrow().as_slice().into()
    }
    pub(super) fn remember(&self, query: &str) {
        self.inner.recent.borrow_mut().insert(0, query.into());
    }
    pub(super) fn start_over(&self) {
        self.wish(Wish::StartOver);
    }
    pub(super) fn found(&self) -> Option<Arc<Found>> {
        self.inner.found.borrow().clone()
    }
    pub(super) fn player(&self, uid: TerminalUid) -> FakePlayer {
        self.wish(Wish::Player(uid));
        FakePlayer {
            uid,
            fake: self.clone(),
        }
    }
    pub(super) fn pages(&self, uid: TerminalUid) -> FakePages {
        self.wish(Wish::Pages(uid));
        FakePages { fake: self.clone() }
    }
    pub(super) fn control(&self, target: &str, uid: TerminalUid, action: Action) {
        self.wish(Wish::Control(target.into(), uid, action));
    }
    pub(super) fn retry(&self, target: &str) {
        self.wish(Wish::Retry(target.into()));
    }
}

#[derive(Debug)]
pub(crate) struct FakePlayer {
    uid: TerminalUid,
    fake: Fake,
}

impl FakePlayer {
    pub(super) fn uid(&self) -> TerminalUid {
        self.uid
    }
    pub(super) fn send(&self, command: Command) -> u64 {
        self.fake.wish(Wish::Command(command));
        self.fake.sent()
    }
    pub(super) fn stage(&self) -> Stage {
        self.fake.inner.stage.get()
    }
    pub(super) fn picture(&self) -> Option<Arc<Picture>> {
        self.fake.inner.picture.borrow().clone()
    }
    pub(super) fn timeline(&self) -> Option<Arc<Timeline>> {
        self.fake.inner.timeline.borrow().clone()
    }
}

#[derive(Debug)]
pub(crate) struct FakePages {
    fake: Fake,
}

impl FakePages {
    pub(super) fn send(&self, turn: Turn) -> u64 {
        self.fake.wish(Wish::Turn(turn));
        self.fake.sent()
    }
    pub(super) fn page(&self) -> Option<Arc<Page>> {
        self.fake.inner.page.borrow().clone()
    }
}

/// The agents: name, program, outcome, and the minutes at which it started
/// and came to that.
const AGENTS: [(&str, &str, Outcome, u64, u64); 20] = [
    ("api-lead", "claude", Outcome::Unwatched, 102, 230),
    ("api-tests", "claude", Outcome::Waits, 12, 164),
    ("web-login", "codex", Outcome::Waits, 31, 301),
    ("schema", "claude", Outcome::Waits, 0, 77),
    ("build-ios", "claude", Outcome::Failed, 5, 201),
    ("lint", "cargo", Outcome::Failed, 210, 214),
    ("docs-ja", "claude", Outcome::Stopped, 15, 88),
    ("billing", "claude", Outcome::Finished, 0, 131),
    ("search-index", "claude", Outcome::Finished, 8, 240),
    ("ci-cache", "codex", Outcome::Finished, 20, 95),
    ("release-notes", "claude", Outcome::Finished, 44, 71),
    ("i18n", "claude", Outcome::Finished, 50, 188),
    ("flaky-hunt", "claude", Outcome::Finished, 61, 333),
    ("db-migrate", "claude", Outcome::Finished, 70, 122),
    ("icons", "gemini", Outcome::Finished, 90, 101),
    ("perf-scroll", "claude", Outcome::Finished, 92, 402),
    ("ssh-keys", "claude", Outcome::Finished, 120, 170),
    ("changelog", "claude", Outcome::Finished, 160, 169),
    ("bench-week", "python", Outcome::Working, 3, 452),
    ("crawler", "claude", Outcome::Working, 240, 452),
];

fn statement(number: u8, minute: u64, fact: Fact, quote: &str) -> Statement {
    Statement {
        fact,
        evidence: Evidence {
            place: Place {
                uid: uid(number),
                at: at(minute),
                seq: minute,
            },
            quote: quote.into(),
            by: By::Screen,
        },
    }
}

fn facts(number: u8, name: &str, outcome: Outcome, until: u64) -> Vec<Statement> {
    let say = |minute, fact, quote: &str| statement(number, minute, fact, quote);
    match (name, outcome) {
        ("api-lead", _) => vec![say(
            102,
            Fact::Unwatched {
                from: at(102),
                to: at(230),
                back: true,
                why: Silence::Waited,
                said: String::new(),
                helpers: vec!["api-tests".into(), "billing".into(), "db-migrate".into()],
            },
            "Do you want to proceed?",
        )],
        ("api-tests", _) => vec![
            say(
                until,
                Fact::Asks {
                    question: "Run `rm -rf target/debug` to free 38 GB?".into(),
                    choices: vec!["Yes".into(), "Yes, always".into(), "No".into()],
                },
                "Run `rm -rf target/debug` to free 38 GB?",
            ),
            say(
                160,
                Fact::Tests {
                    tool: "cargo".into(),
                    ok: false,
                    passed: Some(212),
                    failed: Some(3),
                    suites: 1,
                },
                "test result: FAILED. 212 passed; 3 failed; 0 ignored",
            ),
        ],
        ("web-login", _) => vec![say(
            until,
            Fact::Blocked {
                kind: Some("question".into()),
                said: "ログイン後の戻り先は /home と /dashboard のどちらにしますか".into(),
            },
            "",
        )],
        ("schema", _) => vec![say(
            until,
            Fact::Blocked {
                kind: Some("auth".into()),
                said: "gh auth token expired".into(),
            },
            "HTTP 401: Bad credentials",
        )],
        ("build-ios", _) => vec![
            say(
                until,
                Fact::Build {
                    tool: "xcodebuild".into(),
                    ok: false,
                    errors: Some(2),
                },
                "** BUILD FAILED **",
            ),
            say(
                198,
                Fact::Commit {
                    id: "4be19c2".into(),
                    subject: "wip: move signing to the archive step".into(),
                },
                "[ios-sign 4be19c2] wip: move signing to the archive step",
            ),
        ],
        ("lint", _) => vec![say(
            until,
            Fact::Exited { code: 101 },
            "error: could not compile `web` (lib) due to 1 previous error",
        )],
        ("docs-ja", _) => vec![say(
            until,
            Fact::Limit {
                said: "5-hour limit reached, resets at 03:00".into(),
            },
            "5-hour limit reached ∙ resets 3am",
        )],
        (_, Outcome::Finished) => vec![
            say(
                until,
                Fact::PullRequest {
                    url: format!(
                        "https://github.com/acme/app/pull/{}",
                        400 + u32::from(number)
                    ),
                    merged: number.is_multiple_of(3),
                },
                &format!(
                    "https://github.com/acme/app/pull/{}",
                    400 + u32::from(number)
                ),
            ),
            say(
                until - 2,
                Fact::Tests {
                    tool: "cargo".into(),
                    ok: true,
                    passed: Some(180 + u32::from(number)),
                    failed: Some(0),
                    suites: 1,
                },
                "test result: ok.",
            ),
        ],
        ("bench-week", _) => vec![say(
            until,
            Fact::Working {
                doing: "day 5 of 7".into(),
                progress: Some(68),
            },
            "",
        )],
        _ => vec![say(
            until,
            Fact::Silent {
                since: at(424),
                whole: true,
            },
            "",
        )],
    }
}

fn spans(outcome: Outcome, from: u64, until: u64) -> Vec<Span> {
    let work = |from, to| Span(LaneState::Working, at(from), at(to));
    let last = match outcome {
        Outcome::Unwatched | Outcome::Waits => LaneState::Waits,
        Outcome::Failed => LaneState::Failed,
        Outcome::Finished | Outcome::Stopped => LaneState::Idle,
        Outcome::Working => return vec![work(from, 200), gap(), work(215, 452)],
        _ => LaneState::Ended,
    };
    vec![work(from, until), Span(last, at(until), at(452))]
}

fn gap() -> Span {
    Span(LaneState::Gap, at(200), at(215))
}

pub(crate) fn report() -> Report {
    let mut rows = Vec::new();
    let mut lanes = Vec::new();
    for (number, (name, program, outcome, from, until)) in (1_u8..).zip(AGENTS) {
        let task = match name {
            "api-tests" => "Make the API tests pass on the new schema",
            "web-login" => "ログイン画面の戻り先を直す",
            "build-ios" => "Sign the iOS archive in CI",
            other => other,
        };
        let supervised = (2..=5).contains(&number);
        rows.push(Row {
            outcome,
            uid: uid(number),
            task: task.into(),
            named_by: if task == name {
                NamedBy::Terminal
            } else {
                NamedBy::Title
            },
            terminal: name.into(),
            program: program.into(),
            under: supervised.then(|| uid(1)),
            from: at(from),
            until: at(until),
            not_before: None,
            unknown_since: None,
            commits: if outcome == Outcome::Finished { 2 } else { 0 },
            pull_requests: u32::from(outcome == Outcome::Finished),
            facts: facts(number, name, outcome, until),
        });
        lanes.push(Lane {
            uid: uid(number),
            terminal: name.into(),
            host: "mac-mini".into(),
            under: supervised.then(|| uid(1)),
            spans: spans(outcome, from, until),
        });
    }
    Report {
        version: 1,
        from: FROM,
        to: NOW,
        counts: Counts {
            terminals: 20,
            unwatched: 1,
            waits: 3,
            failed: 2,
            stopped: 1,
            finished: 11,
            working: 2,
            commits: 23,
            pull_requests: 11,
            unlisted: 14,
            ..Counts::default()
        },
        rows,
        lanes,
        missing: vec![Missing {
            cause: GapCause::HostDown,
            from: at(200),
            to: at(215),
            stretches: 1,
            ms: 15 * MINUTE,
            lines: None,
            uids: vec![uid(19), uid(20)],
        }],
        supervisors: vec![Supervisor {
            uid: uid(1),
            terminal: "api-lead".into(),
            helpers: (2..=5).map(uid).collect(),
            counts: Counts {
                terminals: 4,
                waits: 3,
                failed: 1,
                ..Counts::default()
            },
            last_shown: Some(at(402)),
        }],
        dropped: 0,
        omitted: 0,
    }
}

pub(crate) fn night() -> Night {
    let report = Arc::new(report());
    Night {
        revision: 1,
        from: FROM,
        to: NOW,
        joined: Arc::clone(&report),
        hosts: vec![
            HostNight {
                target: "me@mac-mini".into(),
                name: "mac-mini".into(),
                report: Some(report),
                received_at: Some(NOW),
                asking: false,
            },
            HostNight {
                target: "me@dev-box".into(),
                name: "dev-box".into(),
                report: None,
                received_at: None,
                asking: false,
            },
        ],
    }
}

fn shown(number: u8) -> Shown {
    let (name, program, _, from, _) = AGENTS[usize::from(number) - 1];
    Shown {
        uid: uid(number),
        name: name.into(),
        address: format!("s{number}"),
        program: program.into(),
        origin: Origin::Core,
        from: at(from),
        to: NOW,
        stored_bytes: 1_000_000,
        offered_bytes: if number == 9 { 13_400_000 } else { 1_000_000 },
        paused: false,
        forgotten: false,
        control: None,
    }
}

pub(crate) fn state() -> State {
    State {
        revision: 1,
        shelf: Shelf::Open,
        hosts: vec![
            HostState {
                target: "me@mac-mini".into(),
                name: "mac-mini".into(),
                id: Some(HostId([7; 16])),
                sync: Sync::Syncing {
                    done: 4_100_000,
                    total: 16_500_000,
                },
                health: Some(Health {
                    recording: true,
                    alive_at: Some(NOW),
                    terminals: 20,
                    ..Health::default()
                }),
                last_synced: Some(NOW),
                stored_bytes: 240_000_000,
                absent: Default::default(),
                terminals: (1..=20).map(shown).collect(),
            },
            HostState {
                target: "me@dev-box".into(),
                name: "dev-box".into(),
                id: None,
                sync: Sync::Waiting {
                    why: Why::Unreachable,
                    until: Some(NOW.plus(4 * MINUTE)),
                },
                health: None,
                last_synced: Some(Moment(FROM.0 - 80 * MINUTE)),
                stored_bytes: 0,
                absent: Default::default(),
                terminals: Arc::default(),
            },
        ],
        stored_bytes: 240_000_000,
        limit_bytes: 8_000_000_000,
    }
}

/// `count` hits for `query`, a minute apart, the newest first.
pub(crate) fn found(query: &str, generation: u64, count: usize, complete: bool) -> Found {
    let hits = (0..count)
        .map(|index| {
            let number = u8::try_from(index % 19 + 1).unwrap_or(1);
            let (name, program, ..) = AGENTS[usize::from(number) - 1];
            let lead = match index % 3 {
                0 => "    Compiling yebisu v0.1.1 (/home/dev/yebisu/crates/yebisu) with ",
                1 => "⏺ 次に ",
                _ => "",
            };
            let text = format!("{lead}{query} in line {index}, then the rest of what was said");
            let range = lead.len()..lead.len() + query.len();
            let when = Moment(NOW.0 - index as u64 * MINUTE);
            Hit {
                target: if index % 5 == 4 {
                    "me@dev-box".into()
                } else {
                    "me@mac-mini".into()
                },
                uid: uid(number),
                name: name.into(),
                program: program.into(),
                origin: if index % 7 == 6 {
                    Origin::ClaudeRecord
                } else {
                    Origin::Core
                },
                at: when,
                seq: index as u64,
                until: when,
                text: text.into(),
                range,
                replayable: index % 7 != 6,
            }
        })
        .collect();
    Found {
        generation,
        hits,
        complete,
        more: false,
        damaged: 0,
        took: Duration::from_millis(38),
    }
}

fn cell(symbol: &str, fg: u32, skip: bool) -> CellData {
    CellData {
        symbol: symbol.into(),
        fg,
        bg: 0,
        modifier: 0,
        skip,
        hyperlink: None,
    }
}

/// A screen of `cols` by `rows` with `lines` from its top.
pub(crate) fn frame(cols: u16, rows: u16, lines: &[&str]) -> FrameData {
    let mut cells = Vec::new();
    for row in 0..usize::from(rows) {
        let mut line = Vec::new();
        for c in lines.get(row).unwrap_or(&"").chars() {
            line.push(cell(&c.to_string(), 0, false));
            if unicode_width::UnicodeWidthChar::width(c) == Some(2) {
                line.push(cell("", 0, true));
            }
        }
        line.resize(usize::from(cols), cell(" ", 0, false));
        cells.extend(line);
    }
    FrameData {
        cells,
        width: cols,
        height: rows,
        cursor: None,
        hyperlinks: Vec::new(),
        graphics: Vec::new(),
    }
}

pub(crate) const SCREEN: [&str; 14] = [
    "⏺ Bash(cargo test --locked -p api)",
    "  ⎿  running 215 tests",
    "     test schema::orders_have_a_customer ... FAILED",
    "     test schema::refunds_round_down ... FAILED",
    "     test schema::totals_match ... FAILED",
    "     test result: FAILED. 212 passed; 3 failed; 0 ignored",
    "",
    "⏺ 空き容量が足りません。target/debug を消してよいですか。",
    "",
    "╭──────────────────────────────────────────────────────────────╮",
    "│ Run `rm -rf target/debug` to free 38 GB?                     │",
    "│ ❯ 1. Yes   2. Yes, always   3. No                            │",
    "╰──────────────────────────────────────────────────────────────╯",
    "  ? for shortcuts",
];

pub(crate) fn span() -> Stretch {
    Stretch {
        from: at(12),
        to: NOW,
    }
}

pub(crate) fn picture(at: Moment, generation: u64) -> Picture {
    Picture {
        generation,
        frame: Arc::new(frame(100, 30, &SCREEN)),
        at,
        place: Some(Place {
            uid: uid(2),
            at,
            seq: 164,
        }),
        span: span(),
        playing: None,
        hole: None,
        gap: None,
        title: Some("api tests".into()),
        status: None,
        program: Some("claude".into()),
        ended: None,
        marks: Arc::new([Mark {
            row: 10,
            columns: 2..42,
        }]),
        missed: false,
        skipped: None,
    }
}

pub(crate) fn timeline() -> Timeline {
    let buckets = (0..720_u64)
        .map(|part| {
            let busy = part < 260 || (430..470).contains(&part);
            Activity {
                bytes: if busy { (part * 7919) % 4096 + 40 } else { 0 },
                changes: u32::from(busy),
                ..Activity::default()
            }
        })
        .collect();
    Timeline {
        revision: 1,
        name: "api-tests".into(),
        address: "s2".into(),
        span: span(),
        buckets,
        gaps: Arc::new([Gap {
            cause: GapCause::HostDown,
            from: at(200),
            to: at(215),
            lines: None,
        }]),
        holes: Arc::default(),
        idle: Arc::default(),
        complete: true,
    }
}

/// Lines of a record around the marked one.
pub(crate) fn page(generation: u64, count: usize, marked: usize, words: &str) -> Page {
    let lines: Vec<TextLine> = (0..count)
        .map(|line| TextLine {
            at: at(line as u64 / 4),
            seq: line as u64,
            text: if line == marked {
                format!("The answer was {words} and nothing else").into()
            } else {
                format!("line {line} of the record").into()
            },
        })
        .collect();
    let start = "The answer was ".len();
    Page {
        generation,
        name: "session record".into(),
        address: "2026-12-24.jsonl".into(),
        origin: Origin::ClaudeRecord,
        lines: lines.into(),
        mark: Some((marked, start..start + words.len())),
        first: false,
        last: false,
    }
}

impl crate::app::Smoke {
    /// Puts a made-up night in the place of the recordings, at [`NOW`].
    pub(crate) fn use_fake_night(&mut self, fake: Fake) {
        let night = &mut self.shell.night;
        night.feed.fake = Some(fake);
        night.now = Some(NOW);
        night.zone = ZONE;
        night.diary.used.touched(FROM);
        night.diary.used.touched(NOW);
    }

    /// The generation of the latest query.
    pub(crate) fn night_generation(&self) -> u64 {
        self.shell.night.search.generation()
    }
}

/// What a person does, for tests that are not about the way it is done.
impl crate::app::Smoke {
    /// Types into the search field; `marked` text is still being converted.
    /// An empty text clears the field.
    pub(crate) fn night_type(
        &mut self,
        words: &str,
        marked: bool,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        use gpui::EntityInputHandler as _;
        let Some(field) = self.shell.night.search.field().cloned() else {
            panic!("the search is not open");
        };
        field.update(cx, |field, cx| {
            if words.is_empty() {
                field.set_text("", window, cx);
            } else if marked {
                field.replace_and_mark_text_in_range(None, words, None, window, cx);
            } else {
                field.replace_text_in_range(None, words, window, cx);
            }
        });
    }

    /// Opens the evidence of a fact of the report shown.
    pub(crate) fn night_open_fact(
        &mut self,
        row: usize,
        fact: usize,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(night) = self.shell.night.report.night.clone() else {
            panic!("no report");
        };
        let evidence = &night.joined.rows[row].facts[fact];
        let said = super::words::fact(&evidence.fact, ZONE);
        self.open_evidence(
            &evidence.evidence,
            super::words::sentence(&said),
            window,
            cx,
        );
    }

    pub(crate) fn night_card(&mut self, forget: bool, cx: &mut gpui::Context<Self>) {
        let card = if forget {
            super::player::Card::Forget
        } else {
            super::player::Card::Menu
        };
        self.with_player(cx, |player| player.card = Some(card));
    }

    pub(crate) fn night_enlarge(&mut self, cx: &mut gpui::Context<Self>) {
        self.with_player(cx, |player| player.zoom = super::stage::Zoom::Legible);
    }

    pub(crate) fn night_scroll(&mut self, y: f32, cx: &mut gpui::Context<Self>) {
        let main = &self.shell.night.report.main;
        main.handle()
            .set_offset(gpui::point(gpui::px(0.), gpui::px(y)));
        cx.notify();
    }

    /// Opens an imported record around one of its lines.
    pub(crate) fn night_open_record(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let place = Place {
            uid: uid(7),
            at: at(50),
            seq: 200,
        };
        self.open_text(place, Some("38 GB".into()), window, cx);
    }
}
