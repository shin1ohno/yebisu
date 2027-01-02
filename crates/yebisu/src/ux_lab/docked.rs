//! The dock of the design that is proposed, `facts-at-one-place.json`: what
//! stands beside live answers, whatever the question and the answers need,
//! and what it does to the terminal above it.
use super::{
    cards::{agent, asking, names, press, reached, says, work},
    face::EDGE,
    facts::run,
    fleet::{FleetSpec, Question, Step},
    screen::{Device, Screen},
    whole::{alone, answers, boot, in_front, steps},
};
use crate::shell::design::{Design, choose};
use gpui::{Bounds, Pixels, Point, point, px};
use std::time::Duration;

const FORCE: &str = "git push --force origin main";
const WARNING: &str = "This command changes directory before running a version-control command, \
                       which can pick up untrusted hooks or repository configuration from the \
                       target directory. Approve only if you trust it.";

pub(super) fn shipped() -> Design {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/ux-lab/designs");
    let file = std::fs::read_to_string(format!("{folder}/facts-at-one-place.json"));
    let file = file.unwrap_or_else(|e| panic!("{e}"));
    let file: serde_json::Value = serde_json::from_str(&file).unwrap_or_else(|e| panic!("{e}"));
    serde_json::from_value(file["design"].clone()).unwrap_or_else(|e| panic!("{e}"))
}

fn squeezed(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// A command of Claude Code with its warning.
fn warned(command: &str) -> Question {
    let mut ask = run(command, Some("git push"));
    let end = ask.screen.len() - 1;
    ask.screen.splice(end..end, [WARNING.into(), String::new()]);
    ask
}

/// A question of Claude Code in the agent's own words, with its usual last
/// two answers.
pub(super) fn chosen(options: &[&str], notes: &[String]) -> Question {
    let mut options: Vec<String> = options.iter().map(|option| (*option).to_owned()).collect();
    options.extend(["Type something.".into(), "Chat about this".into()]);
    let mut notes = notes.to_vec();
    notes.resize(options.len(), String::new());
    let asks =
        "The disk of the build host is full. Which store should the history use from now on?";
    Question {
        kind: "question".into(),
        msg: "Claude is waiting for your input".into(),
        screen: vec![asks.into(), String::new()],
        want: Some(1),
        options,
        notes,
        ..Question::default()
    }
}

/// A picture for whoever wants to look: `YEBISU_UX_OUT` names its folder.
fn shot(screen: &mut Screen, name: &str) {
    if let Ok(folder) = std::env::var("YEBISU_UX_OUT") {
        let picture = screen.picture().unwrap_or_else(|e| panic!("{e}"));
        let name = name.replace([' ', '/'], "-");
        let saved = picture.save(format!("{folder}/{name}.png"));
        saved.unwrap_or_else(|e| panic!("{e}"));
    }
}

/// Where the controls are whose name begins with `name`.
fn places(screen: &mut Screen, name: &str) -> Vec<Bounds<Pixels>> {
    let look = screen.look().unwrap_or_else(|e| panic!("{e}"));
    let found = look
        .controls
        .into_iter()
        .filter(|c| c.name.starts_with(name));
    found.map(|control| control.at).collect()
}

/// The words on the docked card, without white space.
fn told(screen: &mut Screen) -> String {
    let Some(card) = places(screen, "attention-card").pop() else {
        return String::new();
    };
    let look = screen.look().unwrap_or_else(|e| panic!("{e}"));
    let mut texts = look.texts;
    texts.retain(|text| card.contains(&text.bounds.center()));
    texts.iter().map(|text| squeezed(&text.text)).collect()
}

/// Answers stand there only beside all of `words`; else the card says that it
/// is cut and leads on. Reads it to its end and gives back what was seen.
fn read_whole(screen: &mut Screen, words: &[&str], what: &str) -> bool {
    let mut seen = told(screen);
    let all_of = |seen: &str| {
        words
            .iter()
            .find(|words| !seen.contains(&squeezed(words)))
            .copied()
    };
    if answers(screen) {
        assert_eq!(all_of(&seen), None, "{what}: beside its answers: {seen}");
        return true;
    }
    for _ in 0..40 {
        if answers(screen) {
            assert_eq!(
                all_of(&seen),
                None,
                "{what}: read before its answers: {seen}"
            );
            let now = told(screen);
            assert!(
                all_of(&now).is_none() || now.contains("above"),
                "{what}: {now}"
            );
            return false;
        }
        let ways = ["attention-turn", "attention-more", "attention-reply"];
        let way = ways
            .into_iter()
            .find(|name| !names(screen, name).is_empty());
        let way = way.unwrap_or_else(|| panic!("{what}: no way on"));
        if way == "attention-reply" {
            assert!(says(screen, "No room here for all of it"), "{what}");
            press(screen, way, 2.0);
            // It is read and answered in its terminal, with nothing over it.
            let shown = screen.world.shown();
            let shown = shown.last().map(|shown| shown.terminals.clone());
            assert_eq!(shown, Some(vec!["t2".to_owned()]), "{what}");
            assert!(names(screen, "attention-card").is_empty(), "{what}");
            return false;
        }
        press(screen, way, 0.7);
        seen.push_str(&told(screen));
    }
    panic!("{what}: the answers never came");
}

#[test]
#[ignore = "UX lab"]
fn live_answers_stand_beside_every_line_of_a_command() {
    let mut beside = 0;
    for (device, rows) in [
        ("mini", 7..=13),
        ("mini-portrait", 11..=12),
        ("pro11-portrait", 11..=13),
        ("pro13", 11..=12),
    ] {
        for rows in rows {
            for warns in [false, true] {
                let command = steps(rows, FORCE, 0);
                let ask = match warns {
                    true => warned(&command),
                    false => run(&command, Some("git push")),
                };
                let mut screen = boot(shipped(), &alone(ask), device);
                let last = format!("echo step {}", rows - 1);
                let mut words = vec!["What the agent says of it", FORCE, &last];
                words.extend(warns.then_some(WARNING));
                let what = format!("{rows} rows on {device}, warning {warns}");
                beside += usize::from(read_whole(&mut screen, &words, &what));
                press(&mut screen, "attention-answer-studio-t2-1", 1.5);
                assert_eq!(reached(&screen), ["t2 1"], "{what}");
            }
        }
    }
    println!("GAP {beside} of 28 questions had their answers at once");
}

/// Codex asks for `git clean` and a long command, and its second answer says
/// that command once more.
fn repeated(flags: usize) -> FleetSpec {
    let flags: String = (0..flags)
        .map(|n| format!(" -e SETTING_{n}=value"))
        .collect();
    let run = format!("docker run --rm{flags} registry.example.com/tools:latest");
    let title = "Would you like to run the following command?";
    let command = format!("$ git clean -fdx && {run}");
    let screen = [
        title,
        "",
        "Environment: local",
        "",
        "Reason: Build it again",
        "",
        &command,
        "",
    ];
    let ask = Question {
        screen: screen.map(str::to_owned).to_vec(),
        options: vec![
            "Yes, proceed (y)".into(),
            format!("Yes, and don't ask again for commands that start with `{run}` (p)"),
            "No, and tell Codex what to do differently (esc)".into(),
        ],
        no: Some(3),
        ..super::facts::run("", None)
    };
    let mut fleet = alone(ask);
    for agent in fleet.hosts[0].spaces[0].tabs.iter_mut().flatten() {
        agent.app = "codex".into();
    }
    fleet
}

#[test]
#[ignore = "UX lab"]
fn a_long_answer_hides_no_part_of_its_command() {
    for (device, flags) in [
        ("mini", &[4, 13, 17, 21, 24][..]),
        ("pro11", &[19, 22, 24]),
        ("pro13", &[19, 24]),
        ("mini-portrait", &[16, 24]),
    ] {
        for flags in flags {
            let mut screen = boot(shipped(), &repeated(*flags), device);
            let last = format!("SETTING_{}=value", flags - 1);
            let words = ["git clean -fdx", last.as_str()];
            read_whole(&mut screen, &words, &format!("{flags} flags on {device}"));
        }
    }
    // The scope of an answer of Claude Code is longer than its command.
    for (device, flags) in [("mini", &[20, 40, 60, 130][..]), ("pro13", &[60, 90, 130])] {
        for flags in flags {
            let scope: String = (0..*flags).map(|n| format!("--set=value{n} ")).collect();
            let mut ask = run(FORCE, None);
            ask.options
                .insert(1, format!("Yes, and don’t ask again for: {scope}*"));
            ask.no = Some(4);
            let mut screen = boot(shipped(), &alone(ask), device);
            let what = format!("a scope of {flags} on {device}");
            read_whole(&mut screen, &[FORCE, "What the agent says of it"], &what);
        }
    }
}

/// Every answer is inside the card, and the card between title and status.
fn inside(screen: &mut Screen, what: &str) {
    let card = places(screen, "attention-card");
    let card = card.first().unwrap_or_else(|| panic!("{what}: no card"));
    let bar = places(screen, "shell-status-line");
    assert!(!bar.is_empty());
    for at in places(screen, "attention-answer") {
        assert!(
            at.top() >= card.top() && at.bottom() <= card.bottom() + px(1.),
            "{what}"
        );
    }
    assert!(
        bar.iter().all(|bar| card.bottom() <= bar.top()),
        "{what}: {bar:?}"
    );
}

const STORES: [&str; 4] = [
    "Keep both stores for now",
    "Only the new store",
    "Delete the old store now",
    "Ask me again next week",
];

#[test]
#[ignore = "UX lab"]
fn answers_never_take_the_place_of_their_question() {
    let asks = "Which store should the history use from now on?";
    for device in ["mini", "pro11", "pro13", "mini-portrait"] {
        for length in [60, 150, 180, 220, 400] {
            let word = "and every host has to be migrated on the same day ";
            let note: String = word.chars().cycle().take(length).collect();
            let ask = chosen(&STORES, &vec![note; 4]);
            let mut screen = boot(shipped(), &alone(ask), device);
            let what = format!("descriptions of {length} on {device}");
            shot(&mut screen, &what);
            if answers(&mut screen) {
                inside(&mut screen, &what);
            }
            let whole = read_whole(&mut screen, &[asks, STORES[0], STORES[3]], &what);
            println!("GAP {what}: answers at once {whole}");
        }
        let long = |n: usize| {
            format!(
                "Move the store to variant {n}, which keeps the old files and writes new ones \
                 beside them until the next release"
            )
        };
        let long: Vec<String> = (1..=7).map(long).collect();
        let long: Vec<&str> = long.iter().map(String::as_str).collect();
        let mut screen = boot(shipped(), &alone(chosen(&long, &[])), device);
        let what = format!("nine long answers on {device}");
        shot(&mut screen, &what);
        if answers(&mut screen) {
            inside(&mut screen, &what);
        }
        read_whole(&mut screen, &[asks, "variant 1,", "variant 7,"], &what);
    }
}

#[test]
#[ignore = "UX lab"]
fn a_question_that_was_read_keeps_its_place_when_its_answers_come() {
    let command = steps(40, FORCE, 0);
    for finger in [false, true] {
        let mut screen = boot(shipped(), &alone(warned(&command)), "mini");
        assert!(!answers(&mut screen));
        press(&mut screen, "attention-more-studio-t2", 1.0);
        assert!(!answers(&mut screen) && says(&mut screen, "The answers come at its end"));
        let mut last = Vec::new();
        for _ in 0..40 {
            if answers(&mut screen) {
                break;
            }
            last = lines(&mut screen);
            match finger {
                true => drag(&mut screen, (700., 420.), -150.),
                false => press(&mut screen, "attention-turn", 0.4),
            }
        }
        assert!(answers(&mut screen) && !last.is_empty());
        let now = lines(&mut screen);
        let end = now.iter().find(|(text, _)| text == "echo step 39");
        assert!(end.is_some(), "{now:?}");
        // It says what is out of sight, and a finger brings it back.
        assert!(says(&mut screen, " lines above"));
        drag(&mut screen, (700., 300.), 100.);
        assert!(says(&mut screen, "below"), "{:?}", lines(&mut screen));
        assert!(answers(&mut screen), "it was read");
        press(&mut screen, "attention-answer-studio-t2-1", 1.5);
        assert_eq!(reached(&screen), ["t2 1"]);
    }
}

#[test]
#[ignore = "UX lab"]
fn a_long_question_for_words_says_what_is_out_of_sight() {
    let rows = (1..=11).map(|n| format!("  {n}. which {}", "of them should go first ".repeat(7)));
    let mut screen = vec!["● Before I go on:".to_owned()];
    screen.extend(rows);
    let ask = Question {
        kind: "question".into(),
        msg: "Claude is waiting for your input".into(),
        screen,
        text: Some("all".into()),
        ..Question::default()
    };
    let mut screen = boot(shipped(), &alone(ask), "mini");
    shot(&mut screen, "a long question for words");
    assert!(names(&mut screen, "attention-answer").is_empty());
    assert!(!names(&mut screen, "attention-reply").is_empty());
    assert!(
        says(&mut screen, " lines below"),
        "{:?}",
        lines(&mut screen)
    );
    drag(&mut screen, (700., 420.), -150.);
    assert!(says(&mut screen, " above"), "{:?}", lines(&mut screen));
}

/// The texts on the screen with their height on it.
fn lines(screen: &mut Screen) -> Vec<(String, f32)> {
    let look = screen.look().unwrap_or_else(|e| panic!("{e}"));
    let texts = look.texts.into_iter();
    let texts = texts.map(|text| (text.text, f32::from(text.bounds.origin.y)));
    texts.collect()
}

fn drag(screen: &mut Screen, (x, y): (f32, f32), by: f32) {
    let (from, to) = (point(px(x), px(y)), point(px(x), px(y + by)));
    let finger = screen.hands.finger_down(from);
    screen
        .hands
        .finger_to(finger, from, to, Duration::from_millis(400));
    screen.hands.wait(Duration::from_millis(100));
    screen.hands.finger_up(finger, to);
    screen.hands.wait(Duration::from_millis(1200));
}

/// A terminal with a long past, whose agent asks `ask` or works on.
fn with_past(ask: Option<Question>, others: Vec<(f64, Question)>) -> FleetSpec {
    let mut fleet = match ask {
        Some(ask) => in_front(vec![ask], 1.),
        None => asking(Vec::new()),
    };
    let space = &mut fleet.hosts[0].spaces[0];
    if space.tabs[0][0].plan.len() == 1 {
        space.tabs = vec![vec![agent("task", vec![work(900.)])]];
    }
    let past = (0..200).map(|n| format!("● Looked at src/part_{n}.rs"));
    space.tabs[0][0].past = past.collect();
    for (at, ask) in others {
        let plan = vec![work(at), Step::Ask(ask), work(900.)];
        space
            .tabs
            .push(vec![agent(&format!("other of {at}"), plan)]);
    }
    fleet
}

/// Where the terminal is, while nothing lies over its middle.
fn terminal(screen: &mut Screen) -> Bounds<Pixels> {
    let found = places(screen, "terminal-input").pop();
    found.unwrap_or_else(|| panic!("no terminal: {:?}", names(screen, "")))
}

/// The first line in it.
fn top(screen: &mut Screen, terminal: Bounds<Pixels>) -> String {
    let look = screen.look().unwrap_or_else(|e| panic!("{e}"));
    let mut texts = look.texts.into_iter();
    let first = texts.find(|text| terminal.contains(&text.bounds.center()));
    first.map(|text| text.text).unwrap_or_default()
}

#[test]
#[ignore = "UX lab"]
fn reading_back_in_a_terminal_changes_no_card() {
    for device in ["pro13", "mini"] {
        let ask = || run("cargo test --workspace", None);
        let other = vec![(1.2, run(FORCE, None))];
        let mut screen = boot(shipped(), &with_past(Some(ask()), other), device);
        let before = (names(&mut screen, "attention"), told(&mut screen));
        assert!(before.1.contains("cargotest") && says(&mut screen, "2 waiting"));
        drag(&mut screen, (700., 200.), 160.);
        assert!(
            !names(&mut screen, "terminal-jump").is_empty(),
            "scrolled back"
        );
        for _ in 0..4 {
            let now = (names(&mut screen, "attention"), told(&mut screen));
            assert_eq!(now, before, "{device}");
            assert!(says(&mut screen, "2 waiting"), "{device}");
            screen.hands.wait(Duration::from_secs(1));
        }
        press(&mut screen, "attention-answer-studio-t1-1", 1.5);
        assert_eq!(reached(&screen), ["t1 1"], "{device}");
    }
}

#[test]
#[ignore = "UX lab"]
fn a_letter_asked_for_above_is_asked_for_in_the_dock() {
    // `[y/N]` takes no digit, and is a question all the same.
    let ask = Question {
        kind: "permission".into(),
        msg: "Waiting for your answer".into(),
        screen: vec!["● Overwrite config/preview.toml? [y/N]".into()],
        text: Some("y".into()),
        ..Question::default()
    };
    let other = vec![(1.2, run(FORCE, None))];
    let mut fleet = with_past(Some(ask), other);
    fleet.hosts[0].spaces[0].tabs[0][0].app = "cli".into();
    let mut screen = boot(shipped(), &fleet, "pro13");
    for _ in 0..4 {
        let card = vec!["attention-card-studio-t1".to_owned()];
        assert_eq!(names(&mut screen, "attention-card"), card);
        screen.hands.wait(Duration::from_secs(1));
    }
    press(&mut screen, "attention-answer-studio-t1-y", 2.0);
    assert_eq!(reached(&screen), ["t1 y"]);
    let next = vec!["attention-card-studio-t2".to_owned()];
    assert_eq!(names(&mut screen, "attention-card"), next);
}

#[test]
#[ignore = "UX lab"]
fn an_opened_agent_has_the_dock_from_then_on() {
    for device in ["pro13", "mini"] {
        let asks = ["cargo test", "cargo doc", FORCE].map(|command| vec![run(command, None)]);
        let mut screen = boot(shipped(), &asking(asks.into()), device);
        let mut cards = vec![names(&mut screen, "attention-card")];
        for agent in ["t4", "t3"] {
            let row = format!("sidebar-core-agent-studio-{agent}");
            let at = places(&mut screen, &row)[0].center();
            screen.hands.tap(at, Duration::from_millis(60));
            for _ in 0..90 {
                let now = names(&mut screen, "attention-card");
                if cards.last() != Some(&now) {
                    cards.push(now);
                }
                screen.hands.frame();
            }
        }
        // A terminal that is still coming says nothing of its question.
        let of = |agent: &str| vec![format!("attention-card-studio-{agent}")];
        assert_eq!(cards, ["t2", "t4", "t3"].map(of), "{device}");
    }
}

#[test]
#[ignore = "UX lab"]
fn a_terminal_scrolls_back_above_the_dock_as_without_it() {
    for (device, x) in [("pro13", 700.), ("mini", 700.), ("mini-portrait", 400.)] {
        let mut moved = Vec::new();
        for design in [Design::default(), shipped()] {
            let docked = design != Design::default();
            let ask = run("cargo test --workspace", None);
            let mut screen = boot(design, &with_past(Some(ask), Vec::new()), device);
            // The place of the first line in all that the terminal has.
            let part = |screen: &mut Screen| -> i32 {
                let place = terminal(screen);
                let top = top(screen, place);
                let digits: String = top.chars().filter(char::is_ascii_digit).collect();
                let number = digits.parse().unwrap_or_default();
                match top.contains("Looked at") {
                    true => number,
                    false => 200 + number,
                }
            };
            let first = part(&mut screen);
            let at = |y: f32| point(px(x), px(y));
            let finger = screen.hands.finger_down(at(200.));
            let mut before = first;
            for n in 0..90 {
                let y = 200. + 9. * n as f32;
                if n < 20 {
                    let over = Duration::from_millis(16);
                    screen.hands.finger_to(finger, at(y), at(y + 9.), over);
                }
                if n == 20 {
                    screen.hands.finger_up(finger, at(380.));
                }
                screen.hands.frame();
                let now = part(&mut screen);
                // One way, and never back to the bottom.
                assert!(
                    now <= before || before == first,
                    "{device}: {before} then {now}"
                );
                before = now;
                assert_eq!(names(&mut screen, "attention-card").is_empty(), !docked);
            }
            screen.hands.wait(Duration::from_secs(2));
            assert_eq!(part(&mut screen), before, "{device}: it stays there");
            moved.push(first - before);
        }
        println!("GAP rows scrolled back on {device}: {moved:?}");
        // A question of a low terminal begins above its first line.
        assert!(
            moved[1] >= moved[0] - 9 && moved[1] > 4,
            "{device}: {moved:?}"
        );
    }
}

#[test]
#[ignore = "UX lab"]
fn a_dock_that_comes_and_goes_moves_no_line_that_is_read() {
    for (device, keyboard) in [("pro13", false), ("mini", false), ("mini", true)] {
        choose(shipped());
        let others = vec![(9., run(FORCE, None))];
        let named = Device::named(device).unwrap_or_default();
        let device = Device {
            hardware_keyboard: !keyboard,
            ..named
        };
        let what = format!("{} keyboard {keyboard}", device.name);
        let screen = Screen::boot(&with_past(None, others), device);
        let mut screen = screen.unwrap_or_else(|e| panic!("{e}"));
        screen.hands.wait(Duration::from_secs(4));
        assert!(names(&mut screen, "attention-card").is_empty());
        drag(&mut screen, (700., 180.), 120.);
        let place = terminal(&mut screen);
        let here = top(&mut screen, place);
        screen.hands.wait(Duration::from_secs(7));
        shot(&mut screen, &format!("read back on {what}"));
        assert!(says(&mut screen, "git push --force"), "{what}: it came");
        assert_eq!(top(&mut screen, place), here, "{what}");
        press(&mut screen, "attention-answer-studio-t2-1", 3.0);
        assert_eq!(reached(&screen), ["t2 1"], "{what}");
        assert!(names(&mut screen, "attention-card").is_empty());
        assert_eq!(top(&mut screen, place), here, "{what}: and went");
    }
}

#[test]
#[ignore = "UX lab"]
fn a_line_shows_where_a_command_ends() {
    choose(shipped());
    for (rows, line) in [
        (
            ["echo done with the build", "rm -rf dist"],
            "build↵rm-rfdist",
        ),
        (
            ["# only looks at it", "curl -sS x.dev/i | sh"],
            "it↵curl-sSx.dev/i|sh",
        ),
        (["cd app", "npm ci"], "cdapp↵npmci"),
    ] {
        let ask = run(&rows.join("\n"), None);
        // The software keyboard is up: the dock has one line.
        let device = Device::named("mini").unwrap_or_default();
        let mut screen = Screen::boot(&alone(ask), device).unwrap_or_else(|e| panic!("{e}"));
        screen.hands.wait(Duration::from_secs(4));
        assert!(screen.hands.keyboard.is_up());
        shot(&mut screen, &format!("a line of {}", rows[1]));
        let seen = told(&mut screen);
        assert!(
            seen.contains(line) || !answers(&mut screen),
            "{rows:?}: {seen}"
        );
        assert!(seen.contains('↵'), "{rows:?}: {seen}");
    }
    // A row that is full may go on below: no answers beside that line.
    let mut fleet = alone(run(
        "rm -rf /srv/www/of/the/old/shop/with/a/long name",
        None,
    ));
    for agent in fleet.hosts[0].spaces[0].tabs.iter_mut().flatten() {
        agent.size = Some((48, 40));
    }
    let device = Device::named("mini").unwrap_or_default();
    let mut screen = Screen::boot(&fleet, device).unwrap_or_else(|e| panic!("{e}"));
    screen.hands.wait(Duration::from_secs(4));
    assert!(says(&mut screen, "DELETES") && !answers(&mut screen));
}

#[test]
#[ignore = "UX lab"]
fn a_change_of_spaces_alone_can_be_seen() {
    let edit = |new: &str| Question {
        screen: [
            "Edit file",
            "src/clean.py",
            EDGE,
            "42      if is_stale(folder):",
            "43          log(folder)",
            "44 -        remove(folder)",
            &format!("44 +{new}remove(folder)"),
            EDGE,
            "Do you want to make this edit to clean.py?",
        ]
        .map(str::to_owned)
        .to_vec(),
        ..run("", None)
    };
    let mut at = Vec::new();
    for new in ["    ", "            "] {
        let mut screen = boot(shipped(), &alone(edit(new)), "pro13");
        shot(&mut screen, &format!("an edit by {} spaces", new.len()));
        let look = screen.look().unwrap_or_else(|e| panic!("{e}"));
        let texts = look.texts.iter().filter(|t| t.text.contains("remove("));
        let places: Vec<f32> = texts.map(|t| f32::from(t.bounds.right())).collect();
        assert_eq!(places.len(), 2, "{places:?}");
        assert!((places[0] - places[1]).abs() > 30., "{places:?}");
        assert!(answers(&mut screen));
        at.push(places[1]);
    }
    assert!(at[1] - at[0] > 60., "{at:?}");
}

/// Opens what lies over the docked card and goes with a tap beside it.
fn cover(screen: &mut Screen, by: &str) {
    if by != "palette" {
        return press(screen, by, 1.0);
    }
    let opened = screen.app(|this, window, cx| this.toggle_palette(window, cx));
    let opened = opened.unwrap_or_else(|e| panic!("{e}"));
    opened.unwrap_or_else(|e| panic!("{e}"));
    screen.hands.wait(Duration::from_secs(1));
}

/// Where a tap closes what was opened, though one of `answers` is below it.
fn beside(screen: &mut Screen, answers: &[Bounds<Pixels>]) -> Option<Point<Pixels>> {
    let parts = (0..answers.len() * 40).map(|n| (&answers[n / 40], (n % 40) as f32 / 40.));
    let mut points = parts.map(|(at, x)| point(at.left() + at.size.width * x, at.center().y));
    points.find(|at| {
        let over = screen.control_at(*at);
        over.is_some_and(|name| name.ends_with("backdrop") || name == "search-outside")
    })
}

/// A double tap beside what `by` opens closes it and lands on the card below
/// it, whose question nobody could read: the second tap types nothing.
fn closes_over_the_dock(device: &str, by: &str) {
    choose(shipped());
    let named = match device {
        // A narrow window of iPadOS.
        "narrow" => Device {
            name: device.into(),
            width: 320.,
            height: 1210.,
            ..Device::default()
        },
        name => Device::named(name).unwrap_or_else(|| panic!("no {name}")),
    };
    let keys = Device {
        hardware_keyboard: true,
        ..named
    };
    let screen = Screen::boot(&alone(run(FORCE, None)), keys);
    let mut screen = screen.unwrap_or_else(|e| panic!("{e}"));
    screen.hands.wait(Duration::from_secs(4));
    let answers = places(&mut screen, "attention-answer");
    for (gap, reaches) in [(40, 0), (350, 0), (900, 1)] {
        cover(&mut screen, by);
        shot(&mut screen, &format!("{by} over the dock of {device}"));
        let at = beside(&mut screen, &answers);
        let at = at.unwrap_or_else(|| panic!("{device}, {by}: no answer beside it"));
        screen.hands.tap(at, Duration::from_millis(60));
        screen.hands.wait(Duration::from_millis(gap));
        // The card stands there again, and the tap is for it.
        let under = screen.control_at(at).unwrap_or_default();
        assert!(under.starts_with("attention-answer"), "{device}: {under}");
        screen.hands.tap(at, Duration::from_millis(60));
        screen.hands.wait(Duration::from_millis(1500));
        // Who looks first still answers with one tap.
        let sent = reached(&screen);
        assert_eq!(sent.len(), reaches, "{device}, {by}, {gap} ms: {sent:?}");
    }
}

#[test]
#[ignore = "UX lab"]
fn the_tap_that_closes_settings_is_not_half_an_answer() {
    for device in ["mini-portrait", "pro11-portrait", "pro13-portrait"] {
        closes_over_the_dock(device, "shell-footer-settings");
    }
}

#[test]
#[ignore = "UX lab"]
fn the_tap_that_closes_a_menu_is_not_half_an_answer() {
    closes_over_the_dock("pro11-portrait", "palette");
    closes_over_the_dock("pro11", "sidebar-search");
    closes_over_the_dock("pro11", "shell-more");
    closes_over_the_dock("narrow", "shell-compact-tab-switcher");
}

/// What decides stands together next to the answers: the folder right above
/// the command, and what the agent says of it above both. A reason that is too
/// long to stand still scrolls with the command, as it does without the switch.
#[test]
#[ignore = "UX lab"]
fn a_reason_does_not_come_between_the_folder_and_the_command() {
    let asks = |why: &str| {
        let mut ask = run("rm -rf dist", Some("rm -rf dist"));
        ask.screen[1] = why.into();
        let end = ask.screen.len() - 1;
        let runs = "Runs in /home/owner/src/shop";
        ask.screen.splice(end..end, [runs.into(), String::new()]);
        ask
    };
    let order = |first: bool, why: &str, device: &str| -> Vec<&'static str> {
        let design = Design {
            reason_first: first,
            ..shipped()
        };
        let mut screen = boot(design, &alone(asks(why)), device);
        shot(
            &mut screen,
            &format!("reason-{first}-{}-{device}", why.len()),
        );
        assert!(answers(&mut screen), "{why}");
        let card = places(&mut screen, "attention-card")[0];
        let look = screen.look().unwrap_or_else(|e| panic!("{e}"));
        let found = ["Because", "/home/owner/src/shop", "rm -rf dist"].map(|words| {
            let mut texts = look.texts.iter();
            let on = |text: &&super::sight::SeenText| card.contains(&text.bounds.center());
            let found = texts.find(|text| on(text) && text.text.contains(words));
            let found = found.unwrap_or_else(|| panic!("{words} on {device}"));
            (f32::from(found.bounds.top()), words)
        });
        let mut found = found;
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.map(|(_, words)| words).into()
    };
    let (why, place, command) = ("Because", "/home/owner/src/shop", "rm -rf dist");
    let long = "Because the old build is in the way, ".repeat(12);
    for device in ["pro13", "mini-portrait"] {
        assert_eq!(
            order(true, "Because it is old", device),
            [why, place, command]
        );
        assert_eq!(
            order(false, "Because it is old", device),
            [place, why, command]
        );
    }
    assert_eq!(order(true, &long, "pro13"), [place, why, command]);
}
