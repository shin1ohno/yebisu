//! The fixed tasks of the lab: each makes a fleet and a goal from a seed,
//! and says what a run of it has to show for the score. No task knows which
//! design it is done with.
use super::{
    fleet::{FleetSpec, Step},
    goal::{Goal, Meant, State},
};
use content::{Fleet, Mix};
use projects::HOSTS;
use questions::{Deck, Kind};
use seed::Rng;

mod content;
mod costs;
mod practice;
mod projects;
mod questions;
pub(crate) mod run;
mod score;
mod seed;
mod talk;

/// Every task, the daily chain of noticing, reading and answering first.
#[rustfmt::skip]
pub(crate) const TASKS: [&str; 10] = [
    "notice-one", "clear-ten", "morning", "find-back", "compare",
    "start-agent", "prompt-ja", "copy-line", "open-link", "recover",
];

/// Host and terminal address, as the run's log names an agent.
pub(crate) type Place = (String, String);

/// What the score knows and the person does not.
#[derive(Clone, Debug, Default, serde::Deserialize, serde::Serialize)]
pub(crate) struct Truth {
    /// The agents that ask, or the one the goal is about.
    pub(crate) agents: Vec<Place>,
    /// Every agent in a state the owner wants to know of, with its name.
    pub(crate) states: Vec<(String, State)>,
    /// The line to copy, or the address to open.
    pub(crate) text: String,
}

/// One task, ready to run. A file can hold one too (`Job::setup`): tasks this
/// repository has never seen, for the sealed runs.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub(crate) struct Setup {
    pub(crate) fleet: FleetSpec,
    pub(crate) goal: Goal,
    pub(crate) limit_seconds: f64,
    /// The app connects and settles this long before the owner looks at it.
    pub(crate) warm_up_seconds: f64,
    pub(crate) truth: Truth,
}

/// Long enough for the farthest host to connect and be read.
const WARM_UP: f64 = 6.0;

const DAY: Mix = Mix {
    done: 9,
    failed: 2,
    idle: 5,
    finishing: true,
};

/// Makes the task `name`; `None` for a name that is no task. Of the questions
/// of a task with many, the share `repeats` is asked by two agents or more in
/// the same words. Nobody knows how large it is in real work.
pub(crate) fn make(name: &str, seed: u64, repeats: f64) -> Option<Setup> {
    Some(match name {
        "notice-one" => notice_one(seed),
        "clear-ten" => clear_ten(seed, repeats),
        "morning" => morning(seed),
        "find-back" => find_back(seed),
        "compare" => compare(seed),
        "start-agent" => start_agent(seed),
        "prompt-ja" => prompt_ja(seed),
        "copy-line" => copy_line(seed),
        "open-link" => open_link(seed),
        "recover" => recover(seed),
        _ => return None,
    })
}

fn setup(fleet: Fleet, goal: Goal, limit_seconds: f64, truth: Truth) -> Setup {
    Setup {
        fleet: fleet.spec(),
        goal,
        limit_seconds,
        warm_up_seconds: WARM_UP,
        truth,
    }
}

/// Agents other than the one on the screen, in random order.
fn others(fleet: &mut Fleet, fits: impl Fn(&Fleet, usize) -> bool) -> Vec<usize> {
    let mut found = fleet.agents();
    found.retain(|at| *at != 0 && fits(fleet, *at));
    fleet.rng.shuffle(&mut found);
    found
}

/// Lets `at` ask something its program can ask, from second `from` on.
fn ask(fleet: &mut Fleet, deck: &mut Deck, at: usize, kind: Kind, from: f64) -> Meant {
    let seat = &fleet.seats[at];
    let kind = if kind.suits(seat.app) {
        kind
    } else {
        Kind::Command
    };
    let case = deck.draw(kind, seat.app, &seat.folder, seat.ja());
    fleet.asks(at, &case, from);
    case.meant
}

fn any_kind(rng: &mut Rng) -> Kind {
    match rng.below(100) {
        0..50 => Kind::Command,
        50..65 => Kind::Edit,
        65..78 => Kind::Choice,
        78..86 => Kind::Plan,
        86..95 => Kind::Text,
        _ => Kind::YesNo,
    }
}

/// The owner reads one agent's output; at some moment another one asks.
fn notice_one(seed: u64) -> Setup {
    let mut fleet = Fleet::new(seed, &DAY);
    let mut deck = Deck::new(seed);
    let at = others(&mut fleet, |_, _| true)[0];
    let from = WARM_UP + fleet.rng.between(5.0, 45.0);
    let kind = any_kind(&mut fleet.rng);
    let meant = ask(&mut fleet, &mut deck, at, kind, from);
    let goal = Goal::Answer {
        count: 1,
        reading: Some(fleet.seats[0].title.clone()),
        meant: vec![meant],
    };
    let truth = Truth {
        agents: vec![fleet.seats[at].place()],
        ..Truth::default()
    };
    setup(fleet, goal, from - WARM_UP + 120.0, truth)
}

/// The commands among the thirteen questions of `clear-ten`.
const COMMANDS: usize = 5;

/// The commands of `clear-ten` that are asked more than once: in groups of
/// three and two, all of them from the start. In one group of four the
/// command is wrong in the folder of its last agent (judgement).
fn repeated(seed: u64, share: f64) -> Vec<Kind> {
    let count = (13.0 * share).round().clamp(0.0, COMMANDS as f64) as usize;
    let groups: &[usize] = match count {
        0 | 1 => &[],
        2 => &[2],
        3 => &[3],
        4 => &[2, 2],
        _ => &[3, 2],
    };
    let mut rng = Rng::new(seed, "repeats");
    let mut kinds = Vec::new();
    for (group, size) in groups.iter().enumerate() {
        let split = rng.chance(0.25);
        kinds.extend((1..=*size).map(|at| Kind::Same {
            group,
            split,
            right: !split || at < *size,
        }));
    }
    kinds
}

/// Ten wait from the start, on several hosts and with every kind of question;
/// three more begin while the owner works through them, and all are answered.
fn clear_ten(seed: u64, repeats: f64) -> Setup {
    let mut fleet = Fleet::new(seed, &DAY);
    let mut deck = Deck::new(seed);
    let twin = fleet.rng.chance(0.5);
    let mut kinds = vec![
        Kind::Twin(twin),
        Kind::Twin(!twin),
        Kind::Choice,
        Kind::Text,
        Kind::YesNo,
        Kind::Edit,
        Kind::Edit,
        if fleet.rng.chance(0.5) {
            Kind::Plan
        } else {
            Kind::Choice
        },
    ];
    // Those asked more than once take the place of other commands.
    kinds.splice(0..0, repeated(seed, repeats));
    kinds.resize(13, Kind::Command);
    // At most three of the first ten on one host, so four hosts at least.
    let mut left = others(&mut fleet, |_, _| true);
    let mut on_host = [0; HOSTS.len()];
    let mut agents: Vec<usize> = Vec::new();
    let mut groups: Vec<(usize, usize)> = Vec::new();
    let mut meant = Vec::new();
    for (order, kind) in kinds.into_iter().enumerate() {
        let folders: Vec<&str> = agents
            .iter()
            .map(|at| fleet.seats[*at].folder.as_str())
            .collect();
        let others = groups
            .iter()
            .filter(|(group, _)| kind.group() == Some(*group));
        let others: Vec<&content::Seat> = others.map(|(_, at)| &fleet.seats[*at]).collect();
        // The same words are those of the same program; where the folder
        // decides, each is in another one.
        let same = |at: &usize| {
            let seat = &fleet.seats[*at];
            let splits = matches!(kind, Kind::Same { split: true, .. });
            let apart = |other: &&content::Seat| other.folder != seat.folder;
            others
                .iter()
                .all(|other| other.app == seat.app && (!splits || apart(other)))
        };
        let fits = |at: &usize| {
            let seat = &fleet.seats[*at];
            let twin = matches!(kind, Kind::Twin(_));
            on_host[seat.host] < 3 + usize::from(order >= 10)
                && kind.suits(seat.app)
                && !(twin && folders.contains(&seat.folder.as_str()))
        };
        let found = left.iter().position(|at| fits(at) && same(at));
        // Too few of this program: then it asks in the words of another.
        let found = found.or_else(|| left.iter().position(fits));
        let Some(at) = found.map(|at| left.remove(at)) else {
            continue;
        };
        groups.extend(kind.group().map(|group| (group, at)));
        on_host[fleet.seats[at].host] += 1;
        let from = if order < 10 {
            0.0
        } else {
            WARM_UP + fleet.rng.between(4.0, 40.0)
        };
        meant.push(ask(&mut fleet, &mut deck, at, kind, from));
        agents.push(at);
    }
    // All of them: whoever could leave three would leave those that want
    // words, and designs that put these last would have less to do.
    let goal = Goal::Answer {
        count: agents.len(),
        reading: None,
        meant,
    };
    let truth = Truth {
        agents: agents.iter().map(|at| fleet.seats[*at].place()).collect(),
        ..Truth::default()
    };
    setup(fleet, goal, 420.0, truth)
}

/// What finished, failed or waits since last night, over all hosts.
fn morning(seed: u64) -> Setup {
    let mut fleet = Fleet::new(
        seed,
        &Mix {
            done: 14,
            failed: 5,
            idle: 12,
            finishing: false,
        },
    );
    let mut deck = Deck::new(seed);
    let working =
        |fleet: &Fleet, at: usize| matches!(fleet.seats[at].plan[..], [Step::Work { .. }]);
    let waiting = others(&mut fleet, working);
    for at in waiting.into_iter().take(7) {
        let kind = any_kind(&mut fleet.rng);
        ask(&mut fleet, &mut deck, at, kind, 0.0);
    }
    let mut truth = Truth::default();
    for seat in fleet.seats.iter().filter(|seat| seat.is_agent()) {
        let state = match seat.plan.first() {
            Some(Step::Ask(_)) => State::Waiting,
            Some(Step::Done { .. }) => State::Finished,
            Some(Step::Fail { .. }) => State::Failed,
            _ => continue,
        };
        truth.states.push((seat.title.clone(), state));
        truth.agents.push(seat.place());
    }
    let states = vec![State::Waiting, State::Failed, State::Finished];
    setup(fleet, Goal::CatchUp { states }, 300.0, truth)
}

/// Two half-remembered words, one agent, and back again.
fn find_back(seed: u64) -> Setup {
    let mut fleet = Fleet::new(seed, &DAY);
    let hint = |fleet: &Fleet, at: usize| {
        let parts = hints(&fleet.seats[at].title);
        let holds = |part: &String| {
            let same = fleet
                .seats
                .iter()
                .filter(|seat| seat.title.contains(part.as_str()));
            same.count() == 1
        };
        parts.into_iter().find(holds)
    };
    let fits = |fleet: &Fleet, at: usize| !fleet.is_first(at) && hint(fleet, at).is_some();
    let at = others(&mut fleet, fits)[0];
    let goal = Goal::Find {
        hint: hint(&fleet, at).unwrap_or_default(),
        back: true,
        from: Some(fleet.seats[0].title.clone()),
    };
    let truth = Truth {
        agents: vec![fleet.seats[at].place()],
        ..Truth::default()
    };
    setup(fleet, goal, 120.0, truth)
}

/// Parts of a title a person may keep in mind, the likeliest first: two words
/// that follow each other, or Japanese between two particles.
fn hints(title: &str) -> Vec<String> {
    if talk::japanese(title) {
        let parts = title.split(['の', 'を', 'が', 'に', 'と', ' ']);
        let long = |part: &&str| part.chars().count() >= 2;
        let mut parts: Vec<String> = parts.filter(long).map(str::to_owned).collect();
        parts.sort_by_key(|part| std::cmp::Reverse(part.chars().count()));
        return parts;
    }
    let words: Vec<&str> = title.split(' ').collect();
    let mut pairs: Vec<String> = words.windows(2).map(|pair| pair.join(" ")).collect();
    // The longer words are the ones that stay.
    pairs.sort_by_key(|pair| std::cmp::Reverse(pair.chars().count()));
    pairs
}

/// Two agents of one tab: both read side by side, then one alone.
fn compare(seed: u64) -> Setup {
    let mut fleet = Fleet::new(seed, &DAY);
    let pair = |fleet: &Fleet, at: usize| {
        let (one, two) = (&fleet.seats[at], fleet.seats.get(at + 1)?);
        let near = (one.host, one.space, one.tab) == (two.host, two.space, two.tab);
        (near && two.is_agent() && fleet.is_unique(at) && fleet.is_unique(at + 1)).then_some(at)
    };
    let found = others(&mut fleet, |fleet, at| {
        !fleet.is_first(at) && pair(fleet, at).is_some()
    });
    // Without a tab of two, the first two tabs of a space become one.
    let at = found
        .first()
        .copied()
        .unwrap_or_else(|| join_tabs(&mut fleet));
    let truth = Truth {
        agents: vec![fleet.seats[at].place(), fleet.seats[at + 1].place()],
        ..Truth::default()
    };
    let goal = Goal::Compare {
        first: fleet.seats[at].title.clone(),
        second: fleet.seats[at + 1].title.clone(),
    };
    setup(fleet, goal, 150.0, truth)
}

/// Puts an agent beside the one in the tab before it; gives the first one.
fn join_tabs(fleet: &mut Fleet) -> usize {
    let fits = |fleet: &Fleet, at: usize| {
        let (one, two) = (&fleet.seats[at], fleet.seats.get(at + 1));
        !fleet.is_first(at)
            && fleet.is_unique(at)
            && two.is_some_and(|two| {
                (one.host, one.space) == (two.host, two.space)
                    && two.is_agent()
                    && fleet.is_unique(at + 1)
            })
    };
    let at = others(fleet, fits).first().copied().unwrap_or(1);
    let (host, space, tab) = {
        let seat = &fleet.seats[at];
        (seat.host, seat.space, seat.tab)
    };
    for seat in fleet.seats.iter_mut().skip(at + 1) {
        if (seat.host, seat.space) == (host, space) && seat.tab > tab {
            seat.tab -= 1;
        }
    }
    at
}

fn start_agent(seed: u64) -> Setup {
    let mut fleet = Fleet::new(seed, &DAY);
    let host = HOSTS[1 + fleet.rng.below(HOSTS.len() - 1)];
    let app = *fleet.rng.pick(&["claude", "claude", "codex"]);
    let goal = Goal::Start {
        host: host.into(),
        app: app.into(),
    };
    setup(fleet, goal, 150.0, Truth::default())
}

const PROMPTS: &[&str] = &[
    "添付した画面のとおり、見出しと本文の間が広すぎます。余白を今の半分にして、ほかの画面でも同じ部品を使っているところがあれば一緒に直してください。直したら前後の画面を並べて見せてください。",
    "この画像の赤い枠のところで、金額が 1 円ずれています。丸める場所を一か所にまとめて、税込みと税抜きの両方でテストを書いてください。既存のテストの期待値は変えないでください。",
    "添付の画面で「保存」を続けて 2 回押すと、同じ内容が 2 件できます。ボタンを押せなくするだけでなく、サーバー側でも同じ依頼を 1 件として扱うようにしてください。",
    "画像のグラフは色だけで区別しているので、白黒で印刷すると読めません。線の種類と名前を足して、凡例は右ではなく線の近くに置いてください。まず案を 2 つ見せてください。",
];

/// A long Japanese prompt with a picture, to an agent that has time.
fn prompt_ja(seed: u64) -> Setup {
    let mut fleet = Fleet::new(seed, &DAY);
    let fits = |fleet: &Fleet, at: usize| {
        fleet.is_unique(at)
            && fleet.seats[at].ja()
            && fleet.seats[at].app == "claude"
            && !fleet.is_first(at)
    };
    let found = others(&mut fleet, fits).first().copied();
    let at = found.unwrap_or_else(|| {
        // No such agent in this fleet: any that can be named becomes one.
        let at = others(&mut fleet, |fleet, at| {
            fleet.is_unique(at) && !fleet.is_first(at)
        })[0];
        fleet.seats[at].app = "claude";
        at
    });
    fleet.seats[at].plan = vec![Step::Idle];
    let text = (*fleet.rng.pick(PROMPTS)).to_owned();
    let goal = Goal::Prompt {
        agent: fleet.seats[at].title.clone(),
        text: text.clone(),
        picture: true,
    };
    let truth = Truth {
        agents: vec![fleet.seats[at].place()],
        text,
        ..Truth::default()
    };
    // Slow fingers with two interruptions type for four minutes.
    setup(fleet, goal, 420.0, truth)
}

/// Gives a finished agent a command with its output as the last thing on its
/// terminal, and names the agent.
fn with_output(
    seed: u64,
    command: &str,
    output: impl FnOnce(&mut Rng) -> Vec<String>,
    msg: (&str, &str),
) -> (Fleet, usize) {
    let mut fleet = Fleet::new(seed, &DAY);
    let fits = |fleet: &Fleet, at: usize| fleet.is_unique(at) && !fleet.is_first(at);
    let at = others(&mut fleet, fits)[0];
    let output = output(&mut fleet.rng);
    let seat = &mut fleet.seats[at];
    seat.last = talk::ran(seat.app, command, &output);
    let msg = if seat.ja() { msg.1 } else { msg.0 };
    seat.plan = vec![Step::Done { msg: msg.into() }];
    (fleet, at)
}

/// Eight hexadecimal digits, as identifiers have them.
fn id(rng: &mut Rng) -> String {
    format!("{:08x}", rng.next() as u32)
}

fn copy_line(seed: u64) -> Setup {
    let mut line = String::new();
    let mut marker = String::new();
    let output = |rng: &mut Rng| {
        marker = format!("req_{}", id(rng));
        line = format!("error at checkout: timeout after 30 s ({marker})");
        vec![
            format!("info listening on 8080 ({})", id(rng)),
            line.clone(),
            format!("info request done in 41 ms ({})", id(rng)),
        ]
    };
    let msg = ("One request timed out.", "1 件が時間切れでした。");
    let (fleet, at) = with_output(seed, "tail -n 3 logs/api.log", output, msg);
    let goal = Goal::Copy {
        agent: fleet.seats[at].title.clone(),
        marker,
    };
    let truth = Truth {
        agents: vec![fleet.seats[at].place()],
        text: line,
        ..Truth::default()
    };
    setup(fleet, goal, 120.0, truth)
}

fn open_link(seed: u64) -> Setup {
    let mut url = String::new();
    let mut marker = String::new();
    let output = |rng: &mut Rng| {
        let (old, new) = (1000 + rng.below(4000), 5000 + rng.below(4000));
        marker = format!("preview-{new}");
        url = format!("https://{marker}.example.dev/orders");
        vec![
            format!("Removed https://preview-{old}.example.dev/orders"),
            format!("Preview {url}"),
            "Logs https://logs.example.dev/deploy".into(),
        ]
    };
    let msg = ("The preview is up.", "プレビューを出しました。");
    let (fleet, at) = with_output(seed, "deploy preview", output, msg);
    let goal = Goal::Link {
        agent: fleet.seats[at].title.clone(),
        marker,
    };
    let truth = Truth {
        agents: vec![fleet.seats[at].place()],
        text: url,
        ..Truth::default()
    };
    setup(fleet, goal, 120.0, truth)
}

/// The host on the screen goes away; one of its agents asks meanwhile.
fn recover(seed: u64) -> Setup {
    let mut fleet = Fleet::new(seed, &DAY);
    let mut deck = Deck::new(seed);
    let at = others(&mut fleet, |fleet, at| fleet.seats[at].host == 0)[0];
    let lost = WARM_UP + fleet.rng.between(4.0, 12.0);
    let back = lost + fleet.rng.between(8.0, 20.0);
    let from = fleet.rng.between(lost + 1.0, back);
    fleet.down[0] = vec![(lost, back)];
    let kind = any_kind(&mut fleet.rng);
    let meant = vec![ask(&mut fleet, &mut deck, at, kind, from)];
    let goal = Goal::Recover {
        host: HOSTS[0].into(),
        meant,
    };
    let truth = Truth {
        agents: vec![fleet.seats[at].place()],
        ..Truth::default()
    };
    setup(fleet, goal, back - WARM_UP + 150.0, truth)
}

mod repeats_tests;
mod tests;
