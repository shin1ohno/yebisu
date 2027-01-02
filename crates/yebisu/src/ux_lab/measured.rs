//! Measure against hosts (Settings › Sidebar › Measure): what the app writes
//! down is what happened, on both screens alike, and none of it is a word
//! that anybody typed or read.
use super::{
    cards::{agent, names, press, work},
    docked::chosen,
    facts::run,
    fleet::{AgentSpec, FleetSpec, Happened, HostSpec, Phase, Question, SpaceSpec, Step},
    root,
    screen::{Device, Screen},
    switch::{draw, launch},
};
use crate::{
    measure::{
        here,
        reading::{lines, only_own_words},
        view::MARK,
    },
    settings::screen_design::ScreenDesign,
};
use gpui::{ClipboardItem, point, px};
use serde_json::Value;
use std::{
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const TESTS: &str = "cargo test --workspace";

fn folder() -> PathBuf {
    root()
        .unwrap_or_else(|| panic!("no folder"))
        .join("measure")
}

/// The app 4 s after its launch, with `new` or the screen as before.
fn open(fleet: &FleetSpec, device: Device, new: bool) -> Screen {
    let mut screen = launch(fleet, device);
    here().write_to(folder());
    screen.hands.wait(Duration::from_secs(3));
    let chosen = if new {
        ScreenDesign::New
    } else {
        ScreenDesign::AsBefore
    };
    draw(&mut screen, chosen);
    screen.hands.wait(Duration::from_secs(1));
    screen
}

fn measure(screen: &mut Screen, on: bool) {
    let set = screen.app(|this, _, cx| this.measure(on, cx));
    set.unwrap_or_else(|e| panic!("{e}"));
}

/// What was written, each line with its second on the clock of the fleet.
fn written(screen: &mut Screen) -> Vec<(f64, Value)> {
    let fleet = screen.world.now();
    let clock = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    measure(screen, false);
    let lines = lines(&folder());
    lines.iter().for_each(only_own_words);
    let begin = lines.first().and_then(|line| line["at"].as_i64());
    let begin = begin.unwrap_or_else(|| panic!("no beginning: {lines:?}")) as f64 / 1000.;
    let second = |line: &Value, name: &str| {
        begin + line[name].as_f64().unwrap_or_default() / 1000. - clock.as_secs_f64() + fleet
    };
    let mut lines: Vec<_> = lines
        .iter()
        .map(|line| (second(line, "t"), line.clone()))
        .collect();
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    lines
}

fn all<'a>(lines: &'a [(f64, Value)], word: &str) -> Vec<&'a (f64, Value)> {
    lines.iter().filter(|(_, line)| line["e"] == word).collect()
}

fn host(name: &str, rtt_ms: u64, agents: Vec<AgentSpec>) -> HostSpec {
    HostSpec {
        name: name.into(),
        rtt_ms,
        down: Vec::new(),
        spaces: vec![SpaceSpec {
            name: "yebisu".into(),
            folder: "/home/owner/src/yebisu".into(),
            tabs: agents.into_iter().map(|agent| vec![agent]).collect(),
        }],
    }
}

/// Agents that begin to wait at these seconds, one after the other, in turns
/// on a near and a far host; each between two lists, a second apart.
const ASKS: [f64; 4] = [7.0, 12.8, 18.55, 24.97];

fn later() -> FleetSpec {
    let mut hosts = [vec![agent("notes", vec![Step::Idle])], Vec::new()];
    for (n, at) in ASKS.into_iter().enumerate() {
        let ask = match n % 2 {
            0 => run(TESTS, None),
            _ => chosen(&["SQLite", "Postgres"], &[]),
        };
        let plan = vec![work(at), Step::Ask(ask), work(900.)];
        hosts[n % 2].push(agent(&format!("task {n}"), plan));
    }
    let [near, far] = hosts;
    FleetSpec {
        hosts: vec![host("studio", 40, near), host("mini", 180, far)],
    }
}

/// Answers each as its owner would, a second after it is on the screen, and
/// tells when: the second of the touch that did it, and how many there were.
fn answer_all(screen: &mut Screen, new: bool) -> Vec<(f64, usize)> {
    let mut answers = Vec::new();
    let mut of = [1, 0];
    for (n, at) in ASKS.into_iter().enumerate() {
        of[n % 2] += 1;
        let who = format!("{}-t{}", ["studio", "mini"][n % 2], of[n % 2]);
        screen
            .hands
            .wait(Duration::from_secs_f64(at + 2.4 - screen.world.now()));
        if new {
            let answers_of = format!("attention-answer-{who}");
            assert!(!names(screen, &answers_of).is_empty(), "{who} has no card");
            answers.push((screen.world.now(), 1));
            press(screen, &format!("{answers_of}-1"), 0.5);
        } else {
            press(screen, &format!("sidebar-core-agent-{who}"), 1.2);
            answers.push((screen.world.now(), 2));
            assert!(screen.hands.insert("1"));
            // The next list comes up to a second later, and the owner goes on.
            screen.hands.wait(Duration::from_millis(150));
            let at = point(px(700.), px(300.));
            screen.hands.tap(at, Duration::from_millis(80));
        }
    }
    screen.hands.wait(Duration::from_secs(2));
    answers
}

/// The true moments are the hosts': when each agent began to wait, when its
/// answer arrived. The file has the same ones with both screens, though one
/// of them learns of a change once a second; and where no host tells of a
/// change, the file says how far off it may be.
#[test]
#[ignore = "UX lab"]
fn both_screens_are_measured_alike() {
    for hushed in [false, true] {
        for new in [false, true] {
            let mut screen = open(&later(), Device::default(), new);
            screen.world.hush("studio", hushed);
            screen.world.hush("mini", hushed);
            measure(&mut screen, true);
            let answers = answer_all(&mut screen, new);
            let what = format!("new: {new}, hushed: {hushed}");
            let log = screen.world.log();
            let waited: Vec<f64> = log
                .iter()
                .filter(|entry| {
                    matches!(
                        entry.what,
                        Happened::Phase {
                            phase: Phase::Waiting
                        }
                    )
                })
                .map(|entry| entry.at)
                .collect();
            assert_eq!(waited.len(), ASKS.len());
            let arrived = log
                .iter()
                .filter(|entry| matches!(entry.what, Happened::Answered { right: true, .. }));
            let arrived: Vec<f64> = arrived.map(|entry| entry.at).collect();
            assert_eq!(arrived.len(), ASKS.len(), "{what}");

            let lines = written(&mut screen);
            let (asks, stops) = (all(&lines, "asks"), all(&lines, "stops"));
            assert_eq!(
                (asks.len(), stops.len()),
                (ASKS.len(), ASKS.len()),
                "{what}: {lines:#?}"
            );
            let begin = lines[0].0;
            let since = |line: &Value, at: f64| {
                line["after"]
                    .as_f64()
                    .map_or(at, |after| begin + after / 1000.)
            };
            for (n, (at, line)) in asks.iter().enumerate() {
                let (late, known) = (at - waited[n], waited[n] - since(line, *at));
                println!("{what}: asks {n} {late:+.3} s");
                assert!(
                    (0. ..if hushed { 1.4 } else { 0.25 }).contains(&late),
                    "{what}: {late}"
                );
                // What is not known is told, and holds the truth.
                assert_eq!(line.get("after").is_some(), hushed, "{what}: {line}");
                assert!(!hushed || known > -0.1, "{what}: {line} {known}");
            }
            for (n, (at, line)) in stops.iter().enumerate() {
                let late = at - arrived[n];
                assert!(
                    (0. ..if hushed { 1.4 } else { 0.25 }).contains(&late),
                    "{what}: {late}"
                );
                assert_eq!(line["a"], asks[n].1["a"], "{what}");
            }
            // The moment of an answer is the touch's, whatever told of it.
            for (n, (at, touches)) in answers.iter().enumerate() {
                let who = &asks[n].1["a"];
                let sent = lines.iter().filter(|(_, line)| {
                    (line["e"] == "sent" || line["e"] == "key") && line["a"] == *who
                });
                let sent: Vec<f64> = sent
                    .map(|(at, line)| {
                        line["until"]
                            .as_f64()
                            .map_or(*at, |until| begin + until / 1000.)
                    })
                    .collect();
                assert_eq!(sent.len(), 1, "{what}: {n}");
                println!("{what}: answer {n} {:+.3} s", sent[0] - at);
                assert!((sent[0] - at).abs() < 0.02, "{what}: {n}: {} {at}", sent[0]);
                let hands = lines.iter().filter(|(t, line)| {
                    let hand = ["tap", "scroll", "key"]
                        .iter()
                        .any(|word| line["e"] == *word);
                    hand && *t > waited[n] && *t <= at + 0.02
                });
                assert_eq!(hands.count(), *touches, "{what}: {n}: {lines:#?}");
            }
            let kinds: Vec<&Value> = all(&lines, "question")
                .iter()
                .map(|(_, line)| &line["kind"])
                .collect();
            assert!(
                kinds.iter().any(|kind| **kind == "allow"),
                "{what}: {kinds:?}"
            );
            assert!(
                kinds.iter().any(|kind| **kind == "choose"),
                "{what}: {kinds:?}"
            );
        }
    }
}

/// What stands everywhere a word can stand.
struct Secrets {
    title: String,
    host: String,
    folder: String,
    command: String,
    past: String,
    typed: String,
    copied: String,
}

impl Secrets {
    fn new(words: [&str; 7]) -> Self {
        let [title, host, folder, command, past, typed, copied] = words.map(str::to_owned);
        Self {
            title,
            host,
            folder,
            command,
            past,
            typed,
            copied,
        }
    }

    fn fleet(&self) -> FleetSpec {
        let asks = |command: &str| -> Question {
            let mut ask = run(command, None);
            ask.msg.clone_from(&self.command);
            ask
        };
        let mut shown = agent(&self.title, vec![Step::Idle]);
        shown.past = vec![self.past.clone(), format!("password: {}", self.past)];
        let plan = vec![work(1.), Step::Ask(asks(&self.command)), work(900.)];
        let waits = agent(&format!("{} waits", self.title), plan);
        let same = waits.clone();
        // It wants words, and gets the secret ones.
        let words = Question {
            kind: "question".into(),
            msg: self.command.clone(),
            screen: vec![format!("{} ?", self.command)],
            text: Some(self.typed.clone()),
            ..Question::default()
        };
        let mut asked = agent(&self.title, vec![work(1.), Step::Ask(words), work(900.)]);
        asked.app = "cli".into();
        let mut host = host(&self.host, 40, vec![shown, waits, same, asked]);
        host.spaces[0].folder = format!("/home/{}", self.folder);
        host.spaces[0].name.clone_from(&self.folder);
        FleetSpec { hosts: vec![host] }
    }
}

/// One session with everything in it: reading, answering, writing letter by
/// letter in `writing` seconds, pasting, scrolling, searching, and a host that
/// goes away. Returns the file.
fn session(secrets: &Secrets, new: bool, writing: f64) -> (Vec<(f64, Value)>, String) {
    let device = Device {
        hardware_keyboard: true,
        ..Device::default()
    };
    let mut screen = open(&secrets.fleet(), device, new);
    let host = secrets.host.as_str();
    measure(&mut screen, true);
    screen.hands.wait(Duration::from_secs(2));
    let letters = |screen: &mut Screen, seconds: f64| {
        let begin = screen.world.now();
        let count = secrets.typed.chars().count() as f64;
        for (n, letter) in secrets.typed.chars().enumerate() {
            assert!(screen.hands.insert(&letter.to_string()));
            let next = begin + seconds * (n + 1) as f64 / count;
            let left = (next - screen.world.now()).max(0.);
            screen.hands.wait(Duration::from_secs_f64(left));
        }
    };
    let row = format!("sidebar-core-agent-{host}");
    // To one that waits for a key, then to one that waits for words.
    press(&mut screen, &format!("{row}-t2"), 1.5);
    assert!(screen.hands.insert("1"));
    screen.hands.wait(Duration::from_secs(2));
    press(&mut screen, &format!("{row}-t4"), 1.5);
    letters(&mut screen, writing);
    screen.hands.chord("enter");
    screen.hands.wait(Duration::from_secs(2));
    // To one that waits for nothing: a password, say.
    press(&mut screen, &format!("{row}-t1"), 1.5);
    letters(&mut screen, writing);
    let copied = ClipboardItem::new_string(secrets.copied.clone());
    screen.hands.cx.update(|cx| cx.write_to_clipboard(copied));
    screen.hands.chord("cmd-v");
    screen.hands.wait(Duration::from_secs(1));
    let (from, to) = (point(px(800.), px(300.)), point(px(800.), px(420.)));
    let finger = screen.hands.finger_down(from);
    screen
        .hands
        .finger_to(finger, from, to, Duration::from_millis(200));
    screen.hands.finger_up(finger, to);
    screen.hands.wait(Duration::from_secs(1));
    screen.world.set_down(host, true);
    screen.hands.wait(Duration::from_secs(3));
    let unsent = screen.world.unsent();
    assert!(
        unsent
            .iter()
            .any(|(.., text)| text.contains(&secrets.typed)),
        "{unsent:?}"
    );
    let lines = written(&mut screen);
    let files = crate::measure::reading::text(&folder());
    (lines, files)
}

/// Every place a word can stand in holds a secret, and the file holds none.
/// Two sessions of the same length whose words are longer or shorter leave
/// the same file: how many letters somebody typed is not in it either.
#[test]
#[ignore = "UX lab"]
fn no_word_gets_into_the_file_and_no_length_of_one() {
    let short = Secrets::new([
        "merger",
        "vault7",
        "payroll",
        "deploy-acme",
        "hunter2",
        "tr0ub4",
        "sk-live-51",
    ]);
    let long = Secrets::new([
        "the merger with Kestrel Holdings",
        "vault-of-the-partners-9",
        "payroll-of-the-directors-2027",
        "deploy-acme --token ghp_1234567890abcdef",
        "correct horse battery staple, said the admin",
        "tr0ub4dor&3-and-then-some-more",
        "sk-live-5111-2222-3333-4444-5555-6666",
    ]);
    for new in [false, true] {
        let shape = |secrets: &Secrets| {
            let (lines, file) = session(secrets, new, 3.);
            assert!(lines.len() > 15, "{lines:?}");
            let all = [
                &secrets.title,
                &secrets.host,
                &secrets.folder,
                &secrets.command,
                &secrets.past,
                &secrets.typed,
                &secrets.copied,
            ];
            for secret in all {
                let words = secret.split(|c: char| !c.is_alphanumeric());
                for word in words.filter(|word| word.len() > 3).chain([secret.as_str()]) {
                    assert!(!file.contains(word), "{word}: {file}");
                }
            }
            for place in ["/home", "studio", "claude", "git", "cargo"] {
                assert!(!file.contains(place), "{place}: {file}");
            }
            // What is left of the words: the moments, and how it was done.
            let of = |(at, line): &(f64, Value)| {
                let mut line = line.clone();
                let fields = line.as_object_mut().unwrap_or_else(|| panic!("no line"));
                for name in ["t", "at", "after", "until"] {
                    fields.remove(name);
                }
                (*at, line.to_string())
            };
            lines.iter().map(of).collect::<Vec<_>>()
        };
        let (short, long) = (shape(&short), shape(&long));
        let words = |lines: &[(f64, String)]| -> Vec<String> {
            let mut words: Vec<_> = lines.iter().map(|(_, line)| line.clone()).collect();
            words.sort();
            words
        };
        assert_eq!(words(&short), words(&long), "new: {new}");
        for (one, two) in short.iter().zip(&long) {
            assert!((one.0 - two.0).abs() < 0.3, "{one:?} {two:?}");
        }
        let keys: Vec<_> = short
            .iter()
            .filter(|(_, line)| line.contains("\"key\""))
            .collect();
        assert!(keys.len() >= 3, "{keys:?}");
    }
}

fn until(screen: &mut Screen, at: f64) {
    let left = (at - screen.world.now()).max(0.);
    screen.hands.wait(Duration::from_secs_f64(left));
}

/// The lines about keys, each with its tenths of a second since `begin`.
fn keys(lines: &[(f64, Value)], begin: f64) -> Vec<String> {
    let base = lines.first().map_or(0., |(at, _)| *at);
    let tenths = |at: f64| (10. * (at - begin)).round() as i64;
    let of = |(at, line): &(f64, Value)| {
        let until = line["until"].as_f64();
        let until = until.map_or(-1, |until| tenths(base + until / 1000.));
        let whose = if line["a"].is_null() { "nobody" } else { "it" };
        let (at, word, n) = (tenths(*at), &line["e"], &line["n"]);
        format!("{at} to {until}: {word} {n} {whose}")
    };
    let lines = lines
        .iter()
        .filter(|(_, line)| line["e"] == "key" || line["e"] == "sent");
    lines.map(of).collect()
}

/// Six other agents ask and go on while somebody types, one of them at every
/// letter: first to an agent that waits, then where a password would go. Of a
/// long word the file tells the same as of a short one.
#[test]
#[ignore = "UX lab"]
fn others_that_ask_and_go_on_do_not_count_the_letters() {
    let fleet = || {
        let busy = |n: usize| {
            let ask = || Step::Ask(run(&format!("{TESTS} {n}"), None));
            let pause = 1. + 0.13 * n as f64;
            let plan = (0..12).flat_map(|_| [work(pause), ask()]).collect();
            agent(&format!("busy {n}"), plan)
        };
        let question = Step::Ask(chosen(&["SQLite", "Postgres"], &[]));
        let store = agent("store", vec![work(4.), question, work(900.)]);
        let mut agents = vec![agent("notes", vec![Step::Idle]), store];
        agents.extend((0..6).map(busy));
        FleetSpec {
            hosts: vec![host("studio", 40, agents)],
        }
    };
    for new in [false, true] {
        let typed = |letters: usize| {
            let device = Device {
                hardware_keyboard: true,
                ..Device::default()
            };
            let mut screen = open(&fleet(), device, new);
            measure(&mut screen, true);
            until(&mut screen, 7.);
            let mut begins = Vec::new();
            for who in ["t2", "t1"] {
                press(
                    &mut screen,
                    &format!("sidebar-core-agent-studio-{who}"),
                    1.5,
                );
                let begin = screen.world.now();
                begins.push(begin);
                for n in 0..letters {
                    until(&mut screen, begin + 6. * n as f64 / (letters as f64 - 1.));
                    assert!(screen.hands.insert("x"));
                    let other = format!("t{}", 3 + n * 7 % 6);
                    screen.world.type_at("studio", &other, "1");
                }
            }
            let lines = written(&mut screen);
            let since = |at: f64| {
                let of = |line: &&(f64, Value)| line.0 > at - 0.1 && line.0 < at + 6.5;
                lines.iter().filter(of).cloned().collect::<Vec<_>>()
            };
            let stops = all(&since(begins[0]), "stops").len();
            assert!(stops >= letters / 2, "the others go on: {stops}");
            let (one, two) = (since(begins[0]), since(begins[1]));
            let first = lines[0].clone();
            let with_first = |lines: Vec<(f64, Value)>| [vec![first.clone()], lines].concat();
            (
                keys(&with_first(one), begins[0]),
                keys(&with_first(two), begins[1]),
            )
        };
        let short = typed(6);
        assert_eq!(short, typed(24), "new: {new}");
        assert_eq!(short.0, ["0 to 60: \"key\" 4 it"], "new: {new}");
        assert_eq!(short.1, ["0 to -1: \"key\" 4 nobody"], "new: {new}");
    }
}

/// A host goes away while two of its agents wait, one of them is answered at
/// its own machine, and it comes back. The file says from when to when nobody
/// could answer them here, on both screens.
#[test]
#[ignore = "UX lab"]
fn a_host_that_goes_away_takes_its_questions_along() {
    for new in [false, true] {
        let asks = |at: f64| vec![work(at), Step::Ask(run(TESTS, None)), work(900.)];
        let near = vec![agent("notes", vec![Step::Idle]), agent("a", asks(20.))];
        let far = vec![
            agent("more", vec![Step::Idle]),
            agent("b", asks(6.)),
            agent("c", asks(7.)),
        ];
        let fleet = FleetSpec {
            hosts: vec![host("studio", 40, near), host("mini", 180, far)],
        };
        let mut screen = open(&fleet, Device::default(), new);
        measure(&mut screen, true);
        until(&mut screen, 10.);
        screen.world.set_down("mini", true);
        until(&mut screen, 30.);
        screen.world.type_at("mini", "t2", "1");
        until(&mut screen, 40.);
        screen.world.set_down("mini", false);
        until(&mut screen, 75.);
        let lines = written(&mut screen);
        let what = format!("new: {new}: {lines:#?}");
        let (asks, stops) = (all(&lines, "asks"), all(&lines, "stops"));
        let who = |line: &&(f64, Value)| line.1["a"].clone();
        let (b, c, a) = (who(&asks[0]), who(&asks[1]), who(&asks[2]));
        assert!(a != b && b != c, "{what}");
        // Both waited until the last list, and nobody knows of them since.
        assert_eq!(stops.len(), 2, "{what}");
        let begin = lines[0].0;
        for stop in &stops {
            let after = stop.1["after"].as_f64().unwrap_or_default();
            let until = begin + after / 1000.;
            assert!((8.5..=10.2).contains(&until), "{until}: {what}");
            assert_eq!(stop.1["away"], true, "{what}");
            println!("new: {new}: away since {until:.2}, told at {:.2}", stop.0);
        }
        // The one that still waits asks again; the other one was answered.
        assert_eq!(asks.len(), 4, "{what}");
        let (at, line) = asks[3];
        assert_eq!((who(&asks[3]), &line["back"]), (c, &true.into()), "{what}");
        assert!((40. ..75.).contains(at), "{what}");
        println!("new: {new}: back at {at:.2}");
    }
}

/// The mark is the only thing that changes on the screen, and it lies where
/// nothing else is drawn: no word, no mark, no edge, on any device and sheet.
#[test]
#[ignore = "UX lab"]
fn the_mark_covers_nothing_and_moves_nothing() {
    for name in ["pro13", "pro11", "pro11-portrait", "mini", "mini-portrait"] {
        for (new, sheet) in [(false, false), (true, false), (true, true)] {
            let device = Device {
                hardware_keyboard: true,
                ..Device::named(name).unwrap_or_default()
            };
            let fleet = later();
            let mut screen = open(&fleet, device, new);
            // Two wait, and the third not yet.
            screen
                .hands
                .wait(Duration::from_secs_f64(15.5 - screen.world.now()));
            if sheet {
                let opened = screen.app(|this, window, cx| this.begin_settings_modal(window, cx));
                opened.unwrap_or_else(|e| panic!("{e}"));
                screen.hands.wait(Duration::from_millis(600));
            }
            let what = format!("{name}, new: {new}, sheet: {sheet}");
            let off = screen.picture().unwrap_or_else(|e| panic!("{e}"));
            measure(&mut screen, true);
            screen.hands.wait(Duration::from_millis(1300));
            let on = screen.picture().unwrap_or_else(|e| panic!("{e}"));
            if let Ok(folder) = std::env::var("YEBISU_UX_OUT") {
                let to = format!("{folder}/mark-{name}-{new}-{sheet}.png");
                on.save(to).unwrap_or_else(|e| panic!("{e}"));
            }
            let middle = off.width() as f32 / 4.;
            let mut lit = 0;
            let mut under = std::collections::BTreeSet::new();
            for (x, y, pixel) in off.enumerate_pixels() {
                let (left, top) = (x as f32 / 2., y as f32 / 2.);
                let inside = (left - middle).abs() <= MARK.0 / 2. && top < MARK.1;
                let same = on.get_pixel(x, y) == pixel;
                assert!(same || inside, "{what}: another pixel at {left}, {top}");
                lit += usize::from(!same);
                if inside {
                    under.insert(pixel.0);
                }
            }
            assert!(lit > 400, "{what}: {lit} pixels of the mark");
            assert_eq!(under.len(), 1, "{what}: something is drawn under the mark");
            // And off again it is gone.
            measure(&mut screen, false);
            screen.hands.wait(Duration::from_millis(200));
            let off_again = screen.picture().unwrap_or_else(|e| panic!("{e}"));
            assert!(off_again == off, "{what}: off again");
        }
    }
}

/// On the screen as before nobody reads the questions of waiting agents.
/// Measuring does, for the kind of a question, and ends with it.
#[test]
#[ignore = "UX lab"]
fn the_questions_are_read_only_while_it_is_on() {
    let mut screen = open(&later(), Device::default(), false);
    screen
        .hands
        .wait(Duration::from_secs_f64(15. - screen.world.now()));
    let reads = |screen: &mut Screen| {
        screen.hands.wait(Duration::from_secs(1));
        let before = screen.world.attached();
        screen.hands.wait(Duration::from_secs(4));
        screen.world.attached() > before
    };
    assert!(!reads(&mut screen));
    measure(&mut screen, true);
    assert!(reads(&mut screen));
    measure(&mut screen, false);
    assert!(!reads(&mut screen));
}

/// Nothing of it where the lab chose what is drawn: a run is what it was.
#[test]
#[ignore = "UX lab"]
fn a_run_of_the_lab_is_not_measured() {
    let mut screen = open(&later(), Device::default(), false);
    crate::shell::design::choose(crate::shell::design::Design::default());
    press(&mut screen, "shell-footer-settings", 0.6);
    press(&mut screen, "settings-page-sidebar", 0.4);
    assert!(names(&mut screen, "settings-measure").is_empty());
    assert!(!here().is_on());
}
