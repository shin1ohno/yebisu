//! Answers stand only beside a question that was shown whole, whatever it
//! holds and however long it is, and a tap is for the question it was aimed
//! at. The questions are drawn as the real programs draw them.
use super::{
    cards::{agent, asking, at_work, middle, names, press, reached, says, work},
    facts::{dock, run},
    fleet::{FleetSpec, Question, Step},
    screen::{Device, Screen},
};
use crate::shell::design::{Design, Inbox, Labels, QuestionForm, choose};
use std::time::Duration;

const FORCE: &str = "git push --force origin main";

pub(super) fn boot(design: Design, fleet: &FleetSpec, device: &str) -> Screen {
    choose(design);
    let device = Device {
        hardware_keyboard: true,
        ..Device::named(device).unwrap_or_else(|| panic!("no {device}"))
    };
    let screen = Screen::boot(fleet, device);
    let mut screen = screen.unwrap_or_else(|e| panic!("{e}"));
    screen.hands.wait(Duration::from_secs(4));
    screen
}

/// One host on which one agent asks `ask`, in a terminal with room for it.
pub(super) fn alone(ask: Question) -> FleetSpec {
    let rows = ask.screen.len() + ask.options.len() + 12;
    let mut fleet = asking(vec![vec![ask]]);
    for agent in fleet.hosts[0].spaces[0].tabs.iter_mut().flatten() {
        agent.size = Some((100, u16::try_from(rows).unwrap_or(u16::MAX).max(40)));
    }
    fleet
}

/// A command of `rows` rows with `one` as its row `at`.
pub(super) fn steps(rows: usize, one: &str, at: usize) -> String {
    let step = |n: usize| match n == at {
        true => one.to_owned(),
        false => format!("echo step {n}"),
    };
    (0..rows).map(step).collect::<Vec<_>>().join("\n")
}

/// All that the screen says, without white space.
pub(super) fn all(screen: &mut Screen) -> String {
    let look = screen.look().unwrap_or_else(|e| panic!("{e}"));
    let texts = look.texts.iter().flat_map(|text| text.text.chars());
    texts.filter(|c| !c.is_whitespace()).collect()
}

pub(super) fn answers(screen: &mut Screen) -> bool {
    !names(screen, "attention-answer").is_empty()
}

/// Reads the docked question to its end; what was on the screen until its
/// answers came. The mark has to stand there all the time.
pub(super) fn read_on(screen: &mut Screen, mark: &str) -> String {
    let mut seen = all(screen);
    for _ in 0..30 {
        assert!(says(screen, mark), "{mark}");
        if answers(screen) {
            return seen;
        }
        let next = ["attention-turn", "attention-more"];
        let next = next
            .into_iter()
            .find(|name| !names(screen, name).is_empty());
        press(screen, next.unwrap_or_else(|| panic!("no way on")), 0.6);
        seen.push_str(&all(screen));
    }
    panic!("the answers never came");
}

/// Codex 0.180.0 before it runs `rows`.
fn codex(rows: &[&str]) -> FleetSpec {
    let title = "Would you like to run the following command?";
    let mut screen = vec![title, "", "Environment: local", "", "Reason: Tidy up", ""];
    screen.extend(rows);
    screen.push("");
    let options = [
        "Yes, proceed (y)",
        "No, and tell Codex what to do differently (esc)",
    ];
    let ask = Question {
        screen: screen.into_iter().map(str::to_owned).collect(),
        options: options.map(str::to_owned).to_vec(),
        no: Some(2),
        ..run("", None)
    };
    let mut fleet = alone(ask);
    for agent in fleet.hosts[0].spaces[0].tabs.iter_mut().flatten() {
        agent.app = "codex".into();
    }
    fleet
}

/// `YEBISU_UX_JOB`: one question of Claude Code, and what is tapped on it.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct Job {
    design: serde_json::Value,
    device: String,
    command: String,
    /// In the terminal that is shown.
    shown: bool,
    keyboard: bool,
    taps: Vec<String>,
    out: String,
}

#[test]
#[ignore = "pictures of one question"]
fn pictures() {
    let job = std::env::var("YEBISU_UX_JOB").unwrap_or_default();
    let job: Job = serde_json::from_str(&job).unwrap_or_else(|e| panic!("job: {e}"));
    super::choose(&job.design).unwrap_or_else(|e| panic!("design: {e}"));
    let ask = run(&job.command, Some("git push"));
    let fleet = match job.shown {
        true => in_front(vec![ask], 1.),
        false => alone(ask),
    };
    let device = Device {
        hardware_keyboard: !job.keyboard,
        ..Device::named(&job.device).unwrap_or_default()
    };
    let mut screen = Screen::boot(&fleet, device).unwrap_or_else(|e| panic!("{e}"));
    screen.hands.wait(Duration::from_secs(4));
    for shot in 0..=job.taps.len() {
        if shot > 0 {
            press(&mut screen, &job.taps[shot - 1], 1.0);
        }
        let picture = screen.picture().unwrap_or_else(|e| panic!("{e}"));
        let path = format!("{}/whole{shot}.png", job.out);
        picture.save(path).unwrap_or_else(|e| panic!("{e}"));
        println!("CONTROLS {:?}", names(&mut screen, "attention"));
    }
}

#[test]
#[ignore = "UX lab"]
fn every_row_of_a_codex_command_stands_beside_its_answers() {
    let title = "Would you like to run the following command?";
    let bullets = [
        "$ rm -rf dist && git commit -am 'Release 2.0",
        "",
        "• faster start",
        "• fewer errors'",
    ];
    let spoof = [
        "$ git push --force origin main ; : <<x",
        title,
        "",
        "$ git status",
    ];
    let rule = [
        "$ git clean -fdx",
        "cat > README.md <<'E'",
        "Title",
        "─────",
        "E",
    ];
    for (rows, first, mark) in [
        (&bullets[..], "rm-rfdist&&gitcommit", "DELETES"),
        (&spoof[..], "gitpush--forceoriginmain", "REWRITES HISTORY"),
        (&rule[..], "gitclean-fdx", "DELETES"),
    ] {
        for (inbox, form, labels) in [
            (Inbox::Dock, QuestionForm::Facts, Labels::Whole),
            (Inbox::Dock, QuestionForm::Facts, Labels::Verb),
            (Inbox::Dock, QuestionForm::Whole, Labels::Whole),
            (Inbox::Main, QuestionForm::Facts, Labels::Verb),
        ] {
            let design = Design {
                inbox,
                question_form: form,
                labels,
                question_lines: 0,
                ..dock()
            };
            let mut screen = boot(design, &codex(rows), "pro13");
            let said = all(&mut screen);
            assert!(said.contains(first), "{inbox:?} {form:?}: {said}");
            assert!(says(&mut screen, mark), "{inbox:?} {form:?}: {mark}");
            assert!(answers(&mut screen), "{inbox:?} {form:?}");
            for row in rows {
                let words: String = row.chars().filter(|c| !c.is_whitespace()).collect();
                let words = words.trim_start_matches('$');
                assert!(said.contains(words), "{inbox:?} {form:?}: {row}");
            }
        }
    }
}

#[test]
#[ignore = "UX lab"]
fn a_question_of_many_rows_is_read_to_its_end_before_it_is_answered() {
    for (rows, at) in [(13, 0), (13, 12), (20, 0), (20, 19), (60, 0), (60, 59)] {
        for (device, form) in [
            ("pro13", QuestionForm::Facts),
            ("mini", QuestionForm::Facts),
            ("mini-portrait", QuestionForm::Facts),
            ("mini", QuestionForm::Whole),
        ] {
            let design = Design {
                question_form: form,
                question_lines: 0,
                ..dock()
            };
            let ask = run(&steps(rows, FORCE, at), None);
            let mut screen = boot(design, &alone(ask), device);
            assert!(!answers(&mut screen), "{rows} rows on {device}");
            let seen = read_on(&mut screen, "REWRITES HISTORY");
            for step in (0..rows).filter(|step| *step != at) {
                assert!(
                    seen.contains(&format!("echostep{step}")),
                    "{step} on {device}"
                );
            }
            assert!(seen.contains("gitpush--forceoriginmain"), "{device}");
            press(&mut screen, "attention-answer-studio-t2-1", 1.5);
            assert_eq!(reached(&screen), ["t2 1"]);
        }
    }
}

#[test]
#[ignore = "UX lab"]
fn a_card_in_a_list_opens_to_all_rows() {
    for inbox in [Inbox::Main, Inbox::Sidebar] {
        for form in [QuestionForm::Facts, QuestionForm::Whole] {
            let design = Design {
                inbox,
                question_form: form,
                question_lines: 0,
                ..dock()
            };
            let ask = run(&steps(20, FORCE, 19), None);
            let mut screen = boot(design, &alone(ask), "pro13");
            assert!(!answers(&mut screen) && says(&mut screen, "REWRITES HISTORY"));
            press(&mut screen, "attention-more-studio-t2", 1.0);
            assert!(says(&mut screen, "echo step 0"), "{inbox:?} {form:?}");
            assert!(says(&mut screen, "echo step 18"), "{inbox:?} {form:?}");
            assert!(
                all(&mut screen).contains("gitpush--force"),
                "{inbox:?} {form:?}"
            );
            press(&mut screen, "attention-answer-studio-t2-1", 1.5);
            assert_eq!(reached(&screen), ["t2 1"]);
        }
    }
}

#[test]
#[ignore = "UX lab"]
fn what_the_terminal_itself_does_not_show_is_answered_there() {
    // Sixty rows do not fit the agent's terminal.
    for at in [0, 59] {
        let ask = run(&steps(60, FORCE, at), None);
        for inbox in [Inbox::Dock, Inbox::Main] {
            let design = Design { inbox, ..dock() };
            let fleet = asking(vec![vec![ask.clone()]]);
            let mut screen = boot(design, &fleet, "pro13");
            assert!(!answers(&mut screen), "{inbox:?}");
            // It says so, and there is one way: to the terminal.
            assert!(says(&mut screen, "This may not be all of it"));
            assert!(names(&mut screen, "attention-more").is_empty());
            press(&mut screen, "attention-reply-studio-t2", 1.5);
            assert_eq!(reached(&screen), [""; 0]);
            let shown = screen.world.shown();
            let shown = shown.last().map(|shown| shown.terminals.clone());
            assert_eq!(shown, Some(vec!["t2".to_owned()]));
            // There it is read and answered: no card stands in its way.
            assert!(names(&mut screen, "attention-card").is_empty());
        }
    }
}

#[test]
#[ignore = "UX lab"]
fn a_docked_card_loses_nothing_at_its_top() {
    let warning = "This command changes directory before running a version-control command, which \
                   can pick up untrusted hooks or repository configuration from the target \
                   directory. Approve only if you trust it.";
    for device in ["mini-portrait", "mini", "pro13", "pro11-portrait"] {
        for rows in [1, 4, 6, 9, 12] {
            let mut ask = run(&steps(rows, FORCE, 0), Some("git push"));
            let end = ask.screen.len() - 1;
            ask.screen.splice(end..end, [warning.into(), String::new()]);
            let mut screen = boot(dock(), &alone(ask), device);
            let what = format!("{rows} rows on {device}");
            for words in ["task 0", "REWRITES HISTORY", "Run"] {
                assert!(says(&mut screen, words), "{what}: {words}");
            }
            let seen = all(&mut screen);
            if answers(&mut screen) {
                assert!(seen.contains("gitpush--forceoriginmain"), "{what}");
                assert!(seen.contains("Approveonlyifyoutrustit."), "{what}");
                let last = format!("echostep{}", rows - 1);
                assert!(rows == 1 || seen.contains(&last), "{what}");
            } else {
                let seen = read_on(&mut screen, "REWRITES HISTORY");
                assert!(seen.contains("gitpush--forceoriginmain"), "{what}");
                assert!(seen.contains("Approveonlyifyoutrustit."), "{what}");
            }
        }
    }
}

fn pad() -> Design {
    Design {
        answer_pad: true,
        question_form: QuestionForm::Facts,
        labels: Labels::Verb,
        risk_mark: true,
        ..Design::default()
    }
}

/// The same command in two folders, with the same warning and answers.
fn twins() -> Vec<Question> {
    let of = |folder: &str| {
        let command = format!("cd /home/owner/src/{folder} && git clean -fdx");
        let mut ask = run(&command, None);
        let end = ask.screen.len() - 1;
        let warning = "This command changes directory before running a version-control command. \
                       Approve only if you trust it.";
        ask.screen.splice(end..end, [warning.into(), String::new()]);
        ask
    };
    vec![of("shop"), of("infra")]
}

/// The first agent, which is on the screen, asks `asks` in turn.
pub(super) fn in_front(asks: Vec<Question>, pause: f64) -> FleetSpec {
    let mut fleet = asking(Vec::new());
    let mut plan = vec![work(1.5)];
    for ask in asks {
        plan.extend([Step::Ask(ask), work(pause)]);
    }
    plan.push(work(900.));
    fleet.hosts[0].spaces[0].tabs = vec![vec![agent("task", plan)]];
    fleet
}

#[test]
#[ignore = "UX lab"]
fn a_second_tap_is_no_answer_to_the_next_question() {
    for pause in [0.05, 0.3] {
        for apart in [100, 150, 200, 250, 300] {
            let mut screen = boot(pad(), &in_front(twins(), pause), "pro13");
            let allow = middle(&mut screen, "pad-answer-1");
            screen.hands.tap(allow, Duration::from_millis(60));
            screen.hands.wait(Duration::from_millis(apart));
            screen.hands.tap(allow, Duration::from_millis(60));
            screen.hands.wait(Duration::from_secs(3));
            assert_eq!(reached(&screen), ["t1 1"], "{apart} ms apart, {pause} s");
            assert!(says(&mut screen, "src/infra"));
            press(&mut screen, "pad-answer-1", 1.0);
            assert_eq!(reached(&screen), ["t1 1", "t1 1"]);
        }
    }
}

#[test]
#[ignore = "UX lab"]
fn a_question_answered_elsewhere_takes_the_tap_aimed_at_it() {
    for after in [0, 50, 100, 150, 200, 250] {
        let mut screen = boot(pad(), &in_front(twins(), 0.05), "pro13");
        let allow = middle(&mut screen, "pad-answer-1");
        screen.world.type_at("studio", "t1", "1");
        screen.hands.wait(Duration::from_millis(after));
        screen.hands.tap(allow, Duration::from_millis(60));
        screen.hands.wait(Duration::from_secs(3));
        // The first tap may still reach the first question before the other
        // device's key does; the second folder is never cleaned by it.
        assert_eq!(reached(&screen), ["t1 1"], "{after} ms");
    }
}

#[test]
#[ignore = "UX lab"]
fn a_dangerous_command_is_marked_whatever_shows_it() {
    let command = "cd app\nnpm ci\nnpm run build\nrm -rf /srv/releases";
    for (labels, form) in [
        (Labels::Verb, QuestionForm::Facts),
        (Labels::Whole, QuestionForm::Whole),
    ] {
        for device in ["pro13", "mini"] {
            let design = Design {
                labels,
                question_form: form,
                ..pad()
            };
            let fleet = in_front(vec![run(command, None)], 1.);
            let mut screen = boot(design, &fleet, device);
            assert!(!names(&mut screen, "pad-answer-1").is_empty());
            assert!(says(&mut screen, "DELETES"), "{labels:?} on {device}");
        }
    }
    // An apostrophe above it, and a layout nobody knows.
    let comment = run("# Don't keep the old build\nrm -rf dist", None);
    let unknown = Question {
        screen: ["Bash command", "  rm -rf dist", "Do you want to proceed?"]
            .map(str::to_owned)
            .to_vec(),
        ..run("", None)
    };
    for ask in [comment, unknown] {
        let mut screen = at_work(dock(), vec![vec![ask]]);
        assert!(says(&mut screen, "DELETES") && answers(&mut screen));
    }
}

#[test]
#[ignore = "UX lab"]
fn one_line_has_answers_only_for_words_that_fit_it() {
    let mut beside = 0;
    for letter in [
        "W",
        "M",
        "@",
        "m",
        "i",
        "DROP_WORLD_MAP_",
        "somewhat_",
        "長い",
    ] {
        for count in [4, 12, 20, 28, 36, 44, 52, 60] {
            let word: String = letter.chars().cycle().take(count).collect();
            let command = format!("X={word} git clean -fdx");
            choose(dock());
            // The software keyboard is up: the dock has one line.
            let device = Device::named("mini").unwrap_or_default();
            let screen = Screen::boot(&alone(run(&command, None)), device);
            let mut screen = screen.unwrap_or_else(|e| panic!("{e}"));
            screen.hands.wait(Duration::from_secs(4));
            assert!(screen.hands.keyboard.is_up());
            assert!(says(&mut screen, "DELETES"), "{command}");
            if answers(&mut screen) {
                beside += 1;
                let look = screen.look().unwrap_or_else(|e| panic!("{e}"));
                // The two rows of words at the left of the answers.
                let words = look.texts.into_iter().filter(|text| {
                    let left = f32::from(text.bounds.origin.x);
                    left > 300. && !["Allow", "Deny", "⋯", "1 waiting"].contains(&text.text.trim())
                });
                let words = words.flat_map(|text| text.text.chars().collect::<Vec<_>>());
                let seen: String = words.filter(|c| !c.is_whitespace()).collect();
                let whole: String = command.chars().filter(|c| *c != ' ').collect();
                assert!(seen.contains(&whole), "{command}: {seen}");
            }
        }
    }
    println!("GAP one line: answers beside {beside} of 64 commands");
    assert!(beside > 8, "a short command has its answers there");
}
