use super::*;
use crate::{
    apns::Host,
    push::{Fleet, LiveActivity},
};
use p256::ecdsa::SigningKey;
use std::sync::Arc;
use yebisu_bell_core::{
    card::{Card, Draft, Kind, Reply},
    fleet::{Agent, AgentState, Host as Computer},
    id::{DeviceId, Epoch, EvidenceHash, HostId},
    trust::PublicKey,
};

const HOUR_MS: u64 = 60 * 60 * 1_000;

fn seconds(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

fn token(digit: &str) -> DeviceToken {
    DeviceToken::parse(&digit.repeat(64)).unwrap()
}

fn device(running: Option<u64>) -> PushDevice {
    let key = SigningKey::from_slice(&[7; 32]).unwrap();
    let point = key.verifying_key().to_sec1_point(false);
    PushDevice {
        device: DeviceId::from_bytes([1; 16]),
        environment: Host::Production,
        seal: PublicKey::from_point(point.as_bytes()).unwrap(),
        alert: Some(token("a")),
        activity_start: Some(token("b")),
        activity: running.map(|since_ms| LiveActivity {
            token: token("c"),
            since_ms,
        }),
        registered_ms: 0,
    }
}

fn view(open: u32, working: u32) -> ActivityView {
    let agent = |number: u32| Agent {
        id: number.to_string(),
        name: "claude".to_owned(),
        place: "place".to_owned(),
        state: AgentState::Working,
        since_ms: 0,
        questions: Vec::new(),
        terminal: true,
    };
    let computer = Computer {
        host: HostId::from_bytes([1; 32]),
        name: "host".to_owned(),
        epoch: Epoch::from_bytes([1; 16]),
        reachable: true,
        agents: (0..working).map(agent).collect(),
    };
    ActivityView {
        card: None,
        open,
        fleet: Fleet::new(Arc::new(vec![computer])),
    }
}

fn card(number: u8) -> Arc<Card> {
    let draft = Draft {
        question: QuestionId::from_bytes([number; 16]),
        host: HostId::from_bytes([1; 32]),
        host_name: "host".to_owned(),
        agent: "claude".to_owned(),
        place: "place".to_owned(),
        kind: Kind::Text,
        title: "title".to_owned(),
        body: "body".to_owned(),
        parts: Vec::new(),
        reply: Reply::Unlocked,
        evidence: EvidenceHash::from_bytes([0; 32]),
        asked_ms: 1,
        expires_ms: 2,
    };
    Arc::new(draft.finish().unwrap())
}

/// The view while question `number` is the oldest of `open`.
fn asking(number: u8, open: u32) -> ActivityView {
    ActivityView {
        card: Some(card(number)),
        ..view(open, 1)
    }
}

#[test]
fn only_what_is_shown_is_a_change() {
    let one = view(0, 2).fleet;
    let mut hosts = one.hosts().to_vec();
    hosts[0].agents[0].since_ms += 1;
    hosts[0].agents[1].place = "elsewhere".to_owned();
    assert_eq!(one, Fleet::new(Arc::new(hosts.clone())));
    hosts[0].agents[1].state = AgentState::Waiting;
    assert_ne!(one, Fleet::new(Arc::new(hosts.clone())));
    hosts[0].agents[1].state = AgentState::Working;
    hosts[0].reachable = false;
    assert_ne!(one, Fleet::new(Arc::new(hosts)));
    assert_eq!(one.total().working, 2);
}

/// An activity, its device and a clock.
struct Bench {
    activity: Activity,
    device: PushDevice,
    pace: Pace,
    now: Instant,
    now_ms: u64,
}

impl Bench {
    fn new(running: Option<u64>) -> Self {
        Self {
            activity: Activity::default(),
            device: device(running),
            pace: Pace::default(),
            now: Instant::now(),
            now_ms: 100 * HOUR_MS,
        }
    }

    fn due(&self, view: &ActivityView) -> Option<Due> {
        let usable = |kind| self.device.token(kind).is_some();
        let times = (self.now, self.now_ms);
        self.activity
            .due(&self.device, usable, view, times, &self.pace)
    }

    /// How long until the next push, and which.
    fn wait(&self, view: &ActivityView) -> Option<(Duration, ActivityStep, bool)> {
        self.due(view)
            .map(|due| (due.at - self.now, due.step, due.urgent))
    }

    fn pass(&mut self, time: Duration) {
        self.now += time;
        self.now_ms += u64::try_from(time.as_millis()).unwrap();
    }

    fn news(&mut self, opened: bool) {
        self.activity.question_changed(opened, self.now, &self.pace);
    }

    fn send(&mut self, view: &ActivityView, shown: Shown) -> ActivityStep {
        self.send_and_look(view, shown).0
    }

    /// Also returns the question in the push.
    fn send_and_look(
        &mut self,
        view: &ActivityView,
        shown: Shown,
    ) -> (ActivityStep, Option<QuestionId>) {
        let due = self.due(view).unwrap();
        self.pass(due.at - self.now);
        let sent = self.activity.send(&due, view, self.now);
        assert_eq!((sent.open, &sent.fleet), (view.open, &view.fleet));
        assert_eq!(self.due(view), None, "one at a time");
        let token = self.device.token(due.token()).cloned();
        self.activity
            .finish(due.step, shown, token, (self.now, self.now_ms));
        (due.step, sent.card.map(|card| card.question))
    }
}

#[test]
fn quiet_changes_wait_and_only_the_newest_goes() {
    let mut bench = Bench::new(Some(100 * HOUR_MS));
    assert_eq!(
        bench.send(&view(0, 1), Shown::Accepted),
        ActivityStep::Update
    );
    bench.pass(seconds(3));
    let expected = (seconds(7), ActivityStep::Update, false);
    assert_eq!(bench.wait(&view(0, 2)), Some(expected));
    bench.pass(seconds(1));
    // Back to what is shown: nothing to say but the refresh.
    let expected = (seconds(596), ActivityStep::Update, false);
    assert_eq!(bench.wait(&view(0, 1)), Some(expected));
}

#[test]
fn a_question_goes_out_soon_and_urgently() {
    let mut bench = Bench::new(Some(100 * HOUR_MS));
    bench.send(&view(0, 1), Shown::Accepted);
    bench.pass(seconds(5));
    bench.news(true);
    let (soon, _, urgent) = bench.wait(&view(1, 1)).unwrap();
    assert_eq!(soon, bench.pace.activity_settle);
    assert!(urgent);
    bench.send(&view(1, 1), Shown::Accepted);
    // The next one right after it keeps a distance.
    bench.news(false);
    let (soon, _, urgent) = bench.wait(&view(0, 1)).unwrap();
    assert_eq!(soon, bench.pace.activity_gap);
    assert!(urgent);
    bench.send(&view(0, 1), Shown::Accepted);
    // And what follows is quiet again.
    let (_, _, urgent) = bench.wait(&view(0, 2)).unwrap();
    assert!(!urgent);
}

#[test]
fn a_question_during_a_push_is_not_forgotten() {
    let mut bench = Bench::new(Some(100 * HOUR_MS));
    bench.news(true);
    let due = bench.due(&view(1, 0)).unwrap();
    bench.activity.send(&due, &view(1, 0), bench.now);
    bench.news(true);
    let times = (bench.now, bench.now_ms);
    let step = ActivityStep::Update;
    bench.activity.finish(step, Shown::Accepted, None, times);
    let (_, _, urgent) = bench.wait(&view(2, 0)).unwrap();
    assert!(urgent);
}

#[test]
fn a_failed_push_is_followed_by_the_newest_state() {
    let mut bench = Bench::new(Some(100 * HOUR_MS));
    bench.news(true);
    bench.send(&view(1, 0), Shown::TryAgain(seconds(10)));
    let (wait, _, urgent) = bench.wait(&view(1, 0)).unwrap();
    assert!(wait >= seconds(10) && wait < seconds(11));
    assert!(urgent);
    // Refused for good: silent until something changes.
    bench.send(&view(1, 0), Shown::Refused);
    let (wait, _, _) = bench.wait(&view(1, 0)).unwrap();
    assert_eq!(wait, bench.pace.activity_refresh);
}

#[test]
fn an_idle_fleet_lets_the_activity_go_stale() {
    let mut bench = Bench::new(Some(100 * HOUR_MS));
    bench.send(&view(0, 0), Shown::Accepted);
    assert_eq!(bench.wait(&view(0, 0)), None);
}

#[test]
fn only_a_question_starts_an_activity_and_only_one() {
    let mut bench = Bench::new(None);
    assert_eq!(bench.wait(&view(0, 3)), None);
    assert_eq!(bench.wait(&view(1, 3)), None);
    // A question that closed at once is no reason.
    bench.news(true);
    assert_eq!(bench.wait(&view(0, 3)), None);
    assert_eq!(
        bench.send(&view(1, 3), Shown::Accepted),
        ActivityStep::Start
    );
    // Its token has not come back; the next question must not start another.
    bench.pass(seconds(60));
    bench.news(true);
    assert_eq!(bench.wait(&view(2, 3)), None);
    // It has: the update follows at once.
    bench.device.activity = device(Some(bench.now_ms)).activity;
    bench.activity.token_changed();
    let (wait, step, _) = bench.wait(&view(2, 3)).unwrap();
    assert_eq!(step, ActivityStep::Update);
    assert!(wait <= bench.pace.activity_settle);
}

#[test]
fn a_question_long_ago_starts_nothing() {
    let mut bench = Bench::new(None);
    bench.device.activity_start = None;
    bench.news(true);
    assert_eq!(bench.wait(&view(1, 0)), None);
    bench.pass(seconds(3_600));
    bench.device.activity_start = Some(token("b"));
    assert_eq!(bench.wait(&view(1, 0)), None);
}

#[test]
fn an_old_activity_is_replaced_with_the_next_question() {
    let mut bench = Bench::new(Some(93 * HOUR_MS));
    // Not without a question: a start must alert.
    assert_eq!(
        bench.send(&view(0, 1), Shown::Accepted),
        ActivityStep::Update
    );
    bench.pass(seconds(20));
    bench.news(true);
    assert_eq!(bench.send(&view(1, 1), Shown::Accepted), ActivityStep::End);
    assert_eq!(
        bench.send(&view(1, 1), Shown::Accepted),
        ActivityStep::Start
    );
    // The device still names the old one, which gets nothing more.
    assert_eq!(bench.wait(&view(1, 2)), None);
}

#[test]
fn a_young_activity_is_not_replaced() {
    let mut bench = Bench::new(Some(94 * HOUR_MS));
    bench.news(true);
    assert_eq!(
        bench.send(&view(1, 1), Shown::Accepted),
        ActivityStep::Update
    );
}

/// Both failed before: the time of a question that could not be shown stayed,
/// and every later one looked as old as it.
#[test]
fn a_question_is_news_although_an_older_one_could_not_be_shown() {
    let mut bench = Bench::new(None);
    bench.device.activity_start = None;
    bench.news(true);
    bench.pass(seconds(3_600));
    bench.device.activity_start = Some(token("b"));
    bench.news(true);
    let expected = (bench.pace.activity_settle, ActivityStep::Start, true);
    assert_eq!(bench.wait(&view(2, 0)), Some(expected));

    // Opened and closed before an update was due.
    let mut bench = Bench::new(Some(100 * HOUR_MS));
    bench.send(&view(0, 1), Shown::Accepted);
    bench.news(true);
    bench.news(false);
    bench.pass(seconds(60));
    bench.news(true);
    let expected = (bench.pace.activity_settle, ActivityStep::Update, true);
    assert_eq!(bench.wait(&view(1, 1)), Some(expected));
}

#[test]
fn the_next_question_follows_an_update_without_one() {
    let (first, second) = (Some(card(1).question), Some(card(2).question));
    let mut bench = Bench::new(Some(100 * HOUR_MS));
    bench.news(true);
    let (_, shown) = bench.send_and_look(&asking(1, 1), Shown::Accepted);
    assert_eq!(shown, first);
    bench.pass(seconds(5));
    bench.news(true);
    // One more behind it changes the numbers and not the question.
    let (_, shown) = bench.send_and_look(&asking(1, 2), Shown::Accepted);
    assert_eq!(shown, first);
    bench.pass(seconds(5));
    bench.news(false);
    let (soon, _, urgent) = bench.wait(&asking(2, 1)).unwrap();
    assert_eq!((soon, urgent), (bench.pace.activity_settle, true));
    let (_, shown) = bench.send_and_look(&asking(2, 1), Shown::Accepted);
    assert_eq!(shown, None);
    let (soon, _, urgent) = bench.wait(&asking(2, 1)).unwrap();
    assert_eq!((soon, urgent), (bench.pace.activity_gap, true));
    let (_, shown) = bench.send_and_look(&asking(2, 1), Shown::Accepted);
    assert_eq!(shown, second);
    // Then quiet.
    let (wait, _, _) = bench.wait(&asking(2, 1)).unwrap();
    assert_eq!(wait, bench.pace.activity_refresh);
}

#[test]
fn the_next_question_waits_until_apple_took_the_update_without_one() {
    let mut bench = Bench::new(Some(100 * HOUR_MS));
    bench.news(true);
    // Whatever became of the question's own update: the device may have it.
    bench.send(&asking(1, 1), Shown::TryAgain(seconds(10)));
    bench.news(false);
    for _ in 0..3 {
        let (_, shown) = bench.send_and_look(&asking(2, 1), Shown::TryAgain(seconds(10)));
        assert_eq!(shown, None);
    }
    // Refused for good: silent until something changes, and still no question.
    let (_, shown) = bench.send_and_look(&asking(2, 1), Shown::Refused);
    assert_eq!(shown, None);
    let (wait, _, _) = bench.wait(&asking(2, 1)).unwrap();
    assert_eq!(wait, bench.pace.activity_refresh);
    bench.news(true);
    let (_, shown) = bench.send_and_look(&asking(2, 2), Shown::Accepted);
    assert_eq!(shown, None);
    let (_, shown) = bench.send_and_look(&asking(2, 2), Shown::Accepted);
    assert_eq!(shown, Some(card(2).question));
}

/// The start showed the first question, and its token comes back only after that
/// one ended.
#[test]
fn a_started_activity_does_not_swap_its_question_either() {
    let mut bench = Bench::new(None);
    bench.news(true);
    let sent = bench.send_and_look(&asking(1, 1), Shown::Accepted);
    assert_eq!(sent, (ActivityStep::Start, Some(card(1).question)));
    bench.news(false);
    bench.news(true);
    bench.device.activity = device(Some(bench.now_ms)).activity;
    bench.activity.token_changed();
    let (_, shown) = bench.send_and_look(&asking(2, 1), Shown::Accepted);
    assert_eq!(shown, None);
    // An activity that is replaced leaves no buttons behind.
    bench.send(&asking(2, 1), Shown::Accepted);
    bench.pass(Duration::from_secs(8 * 60 * 60));
    bench.news(true);
    let sent = bench.send_and_look(&asking(3, 1), Shown::Accepted);
    assert_eq!(sent, (ActivityStep::End, None));
    let sent = bench.send_and_look(&asking(3, 1), Shown::Accepted);
    assert_eq!(sent, (ActivityStep::Start, Some(card(3).question)));
}

/// The owner swiped the activity away while it showed a question. A new one has
/// nothing to swap, and a start needs its question.
#[test]
fn a_new_activity_shows_its_question_at_once() {
    let mut bench = Bench::new(Some(100 * HOUR_MS));
    bench.news(true);
    bench.send(&asking(1, 1), Shown::Accepted);
    bench.device.activity = None;
    bench.pass(seconds(60));
    bench.news(false);
    bench.news(true);
    let sent = bench.send_and_look(&asking(2, 1), Shown::Accepted);
    assert_eq!(sent, (ActivityStep::Start, Some(card(2).question)));
}
