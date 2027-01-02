//! What the mind knows and understands, without the app. Whole runs are jobs
//! of `tasks/`; `YEBISU_UX_STEPS=1` prints what the person did in them.
use super::{
    knows, label,
    picture::{Picture, Words},
    question,
};
use crate::ux_lab::{
    goal::{Meant, State},
    person::{Person, Rect},
    screen::{Control, Look},
    sight::{SeenText, contrast},
};
use gpui::{Bounds, Pixels, bounds, point, px, rgb, size};

const GROUND: u32 = 0x101419;
const TEXT: u32 = 0xd8dee9;
const MUTED: u32 = 0xacb2bb;

fn area(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    bounds(point(px(x), px(y)), size(px(w), px(h)))
}

fn seen(text: &str, (x, y): (f32, f32), fg: u32, bg: u32) -> SeenText {
    SeenText {
        text: text.into(),
        bounds: area(x, y, text.chars().count() as f32 * 8.4, 13.0),
        font_size: 14.0,
        fg: rgb(fg),
        bg: rgb(bg),
        contrast: contrast(rgb(fg), rgb(bg)),
        visible: 1.0,
    }
}

/// What the person makes of `texts` with a terminal right of a list.
fn picture(texts: Vec<SeenText>, rows: &[(&str, Bounds<Pixels>)]) -> Picture {
    let person = Person::named("desk_expert", 1, None).unwrap_or_else(|e| panic!("{e}"));
    let terminal = [("terminal-input", area(300.0, 60.0, 1076.0, 900.0))];
    let controls = terminal.iter().chain(rows).map(|(name, at)| Control {
        name: (*name).into(),
        at: *at,
        begins: true,
        ends: true,
    });
    let look = Look {
        texts,
        controls: controls.collect(),
        marks: Vec::new(),
    };
    Picture::of(&look, &person, 5.197)
}

fn line(text: &str) -> Words {
    Words {
        text: text.into(),
        at: Rect::new(0.0, 0.0, 100.0, 13.0),
        size: 14.0,
        contrast: 12.0,
        tint: None,
        filled: false,
        ground: 0.1,
        ease: 1.0,
        whole: true,
    }
}

fn wants(words: &[&str], option: &str) -> Meant {
    Meant {
        after_reading: words.iter().map(|w| (*w).to_owned()).collect(),
        option: Some(option.into()),
        text: None,
        by_place: false,
    }
}

#[test]
fn names_say_what_a_control_does() {
    use knows::Does;
    let of = |name| knows::does(name).0;
    assert_eq!(of("attention-answer-studio-t5-1"), Does::AnswerCard);
    assert_eq!(of("shell-tab-close-3"), Does::Harm);
    assert_eq!(of("shell-tab-body-3"), Does::Tab);
    assert_eq!(of("something-new"), Does::Other);
    assert!(knows::same_effect(
        "sidebar-space-name-studio-default",
        "sidebar-core-space-studio-default"
    ));
    assert!(!knows::same_effect(
        "attention-answer-studio-t5-1",
        "attention-answer-studio-t5-2"
    ));
    assert!(knows::calls("task 5 · Needs you") && knows::calls("WAITING FOR YOU · 3"));
    assert!(!knows::calls("0 waiting") && !knows::calls("Workings"));
    assert!(!knows::calls("None waiting") && !knows::calls("Nobody is waiting"));
    assert!(!knows::calls("Needs you first"));
}

#[test]
fn a_question_is_read_from_the_terminal() {
    let mut lines = [
        "● Bash(cargo test --workspace)",
        "Do you want to proceed?",
        "❯ 1. Yes",
        "2. Yes, and don't ask again for this very long",
        "command in this folder",
        "3. No, tell it what to do",
        "Esc to cancel",
    ]
    .map(line);
    lines[6].contrast = 5.0;
    let asked = question::asked(&lines).unwrap_or_else(|| panic!("no question"));
    assert_eq!(asked.above, 2);
    assert_eq!(asked.options.len(), 3);
    assert!(asked.options[1].words.ends_with("in this folder"));
    assert_eq!(asked.options[2].words, "No, tell it what to do");
    assert_eq!((asked.from, asked.below), (0, 7));
    let meant = [
        wants(&["cargo test"], "Yes"),
        wants(&["rm -rf", "target"], "No, tell it what to do"),
    ];
    let found = |text| question::meant(&meant, text).and_then(|m| m.option.clone());
    assert_eq!(found("Bash(cargo te st --work)").as_deref(), Some("Yes"));
    assert_eq!(found("Bash(rm -rf build)"), None);
}

#[test]
fn a_cut_option_is_no_option() {
    let labels = ["Yes", "Yes, a…", "No, tel…"];
    let choose = |want| label::choose(labels.iter().copied(), want);
    assert_eq!(choose("Yes"), Ok(Some(0)));
    assert_eq!(choose("Yes, and don't ask again"), Err(()));
    assert_eq!(choose("No, tell it what to do"), Err(()));
    // Which key does it too, and an end that says nothing new, may be left out.
    let short = [
        "Yes",
        "Yes, and don't ask again",
        "No, and tell Claude what to do",
    ];
    let choose = |want| label::choose(short.iter().copied(), want);
    assert_eq!(choose("Yes, and don't ask again for git push"), Ok(Some(1)));
    assert_eq!(choose("No, and tell Claude what to do (esc)"), Ok(Some(2)));
    // Other words for the same answer, and an answer that is not there.
    assert_eq!(choose("Allow for this session"), Ok(Some(1)));
    assert_eq!(choose("Modify with external editor"), Ok(None));
    assert_eq!(label::key_and_words("2 Yes, and"), (Some("2"), "Yes, and"));
}

#[test]
fn an_answer_is_known_by_what_it_means() {
    let verbs = [
        "Allow",
        "Always allow access to /home/owner/src/analytics/node_modules from this project",
        "Auto mode handles these prompts for you",
        "Deny",
    ];
    let of = |labels: &[&str], want| label::choose(labels.iter().copied(), want);
    assert_eq!(of(&verbs, "No"), Ok(Some(3)));
    assert_eq!(of(&verbs, "Yes"), Ok(Some(0)));
    let lasting = "Yes, and always allow access to /home/owner/src/analytics/node_modules from \
                   this project";
    assert_eq!(of(&verbs, lasting), Ok(Some(1)));
    assert!(verbs.iter().all(|verb| label::usual(verb)));
    // The same for the other programs' words.
    let codex = ["Allow", "Always allow these files", "Deny"];
    assert_eq!(of(&codex, "Yes, proceed (y)"), Ok(Some(0)));
    assert_eq!(
        of(&codex, "Yes, and don't ask again for these files (a)"),
        Ok(Some(1))
    );
    assert_eq!(
        of(&codex, "No, and tell Codex what to do differently (esc)"),
        Ok(Some(2))
    );
    let gemini = [
        "Allow",
        "Always allow this session",
        "Edit first in an external editor",
        "Deny",
    ];
    assert_eq!(of(&gemini, "Allow once"), Ok(Some(0)));
    assert_eq!(of(&gemini, "Allow for this session"), Ok(Some(1)));
    assert_eq!(of(&gemini, "No, suggest changes (esc)"), Ok(Some(3)));
    // Letters inside a word are no answer, and yes for ever is not yes.
    assert_eq!(of(&["Not now", "node_modules"], "No"), Ok(None));
    assert_eq!(of(&["Yes, and don't ask again", "No"], "Yes"), Ok(None));
    assert_eq!(
        of(&["夜 間 に ま と め て", "移さない"], "夜間にまとめて"),
        Ok(Some(0))
    );
    assert!(!label::usual("SQLite") && !label::usual("Tell Claude what to change"));
}

#[test]
fn fixed_text_is_recognised_and_the_rest_is_read() {
    let of = |lines: &[&str]| {
        let reading = knows::parted(lines);
        let known: Vec<&str> = reading.known.iter().map(|(known, _)| *known).collect();
        (known.len(), reading.fresh)
    };
    let all = |lines: &[&str]| {
        let (known, fresh) = of(lines);
        known > 0 && fresh.iter().all(String::is_empty)
    };
    // The edge of a box is not read at all.
    assert_eq!(of(&["╌╌╌╌╌╌╌╌", "│ │"]), (0, vec![String::new(); 2]));
    let (known, fresh) = of(&["Do you want to make this edit to subject.txt ?"]);
    assert_eq!((known, fresh[0].as_str()), (1, "subject.txt"));
    assert!(all(&["↑/↓ to navigate · enter to select · esc to cancel"]));
    assert!(all(&["Do you want to proceed?"]) && all(&["4. Type something else"]));
    // A long warning is known by each of its rows.
    assert!(all(&[
        "│ This command changes directory before running a version-control",
        "command, which can pick up untrusted hooks or repository",
        "configuration from the target directory. Approve only if you trust it."
    ]));
    assert!(all(&[
        "command, which can pick up untrusted hooks or repository"
    ]));
    let (known, fresh) = of(&["Runs in /home/owner/src/api", "pnpm run build"]);
    assert_eq!(known, 1);
    assert_eq!(fresh, ["/home/owner/src/api", "pnpm run build"]);
}

#[test]
fn a_question_is_the_same_while_its_end_is_out_of_sight() {
    let whole = ["1. Skip it", "2. Retry it", "3. Fix it", "4. Something"].map(line);
    let two = ["1. Skip it", "2. Retry it"].map(line);
    let words = |lines: &[Words]| question::asked(lines).map(|asked| asked.words(lines));
    let same = |a: &[Words], b: &[Words]| {
        question::same_question(&words(a).unwrap_or_default(), &words(b).unwrap_or_default())
    };
    assert!(same(&whole, &two) && same(&two, &whole));
    let other = ["1. Skip it", "2. Leave it"].map(line);
    assert!(!same(&whole, &other));
}

#[test]
fn the_end_of_a_question_asks_for_the_rest() {
    let end = ["into main. Shall I merge it? (y/n)", "❯", "? for shortcuts"].map(line);
    let ja = ["よ い で す か ？", "› "].map(line);
    let done = ["● All tests pass.", "❯", "? for shortcuts"].map(line);
    assert!(question::ends_in_question(&end) && question::ends_in_question(&ja));
    assert!(!question::ends_in_question(&done));
}

#[test]
fn the_folder_left_out_is_not_missed_by_itself() {
    let meant = [
        wants(&["rm -rf dist", "/home/owner/src/api"], "Yes"),
        wants(&["rm -rf dist", "/home/owner/src/web"], "No"),
        wants(&["cargo fmt"], "Yes"),
    ];
    let half = |read| question::half_read(&meant, read).len();
    assert_eq!(half("Run rm -rf dist"), 2);
    assert_eq!(half("in /home/owner/src/api"), 0);
}

#[test]
fn a_question_is_the_same_while_the_mark_moves() {
    let first = ["Do you want to proceed?", "❯ 1. Yes", "2. No"].map(line);
    let later = ["Do you want to proceed?", "1. Yes", "❯ 2. No"].map(line);
    let words = |lines: &[Words]| question::asked(lines).map(|asked| asked.words(lines));
    let (first, later) = (words(&first), words(&later));
    assert!(first.is_some());
    assert_eq!(first, later);
    let typed = ["1. Yes", "2. No, never", "3. No 1"].map(line);
    let before = ["1. Yes", "2. No, never", "3. No"].map(line);
    let other = ["1. Yes", "2. Always", "3. Keep it"].map(line);
    let same = |a: &[Words], b: &[Words]| {
        question::same_question(&words(a).unwrap_or_default(), &words(b).unwrap_or_default())
    };
    assert!(same(&typed, &before) && !same(&typed, &other));
}

#[test]
fn a_low_terminal_hides_the_first_options() {
    let low = ["3. No, tell it what to do", "Esc to cancel"].map(line);
    let whole = ["❯ 1. Yes", "2. No"].map(line);
    assert!(question::asked(&low).is_none() && question::begins_above(&low));
    assert!(!question::begins_above(&whole));
}

#[test]
fn a_split_tab_is_read_pane_by_pane() {
    let accent = 0x88c0d0;
    let grey = 0xacb2bb;
    let texts = vec![
        seen("Pane 1", (320.0, 64.0), grey, GROUND),
        seen("Pane 2", (858.0, 64.0), accent, GROUND),
        seen("Working (esc to interrupt)", (330.0, 90.0), TEXT, GROUND),
        seen("❯ 1. Yes", (870.0, 90.0), TEXT, GROUND),
        seen("2. No", (870.0, 110.0), TEXT, GROUND),
    ];
    let pic = picture(texts, &[]);
    assert_eq!(pic.panes(), 2);
    assert!(question::asked(&pic.lines).is_some(), "{:?}", pic.lines);
    assert!(pic.terminal.is_some_and(|at| at.x > 800.0));
    assert!(pic.pages[0].iter().all(|l| l.text.starts_with("Working")));
}

#[test]
fn what_lies_behind_the_terminal_hides_no_words() {
    let texts = vec![seen("Working", (330.0, 90.0), TEXT, GROUND)];
    let behind = [("shell-frame", area(0.0, 0.0, 1376.0, 1032.0))];
    assert_eq!(picture(texts, &behind).terminal_text(), "Working");
}

#[test]
fn a_selection_is_seen_by_its_ground() {
    let texts = vec![
        seen("info listening on 8080", (330.0, 90.0), TEXT, GROUND),
        seen("error at checkout", (330.0, 110.0), TEXT, 0x3b5360),
        seen("(req_1)", (480.0, 110.0), TEXT, GROUND),
    ];
    let pic = picture(texts, &[]);
    let marked: Vec<&str> = pic.marked.iter().map(|w| w.text.as_str()).collect();
    assert_eq!(marked, ["error at checkout"]);
}

#[test]
fn a_clock_that_goes_on_is_no_new_page() {
    let page = |lines: [&str; 5]| {
        let at = |(row, text)| seen(text, (330.0, 90.0 + 20.0 * row as f32), TEXT, GROUND);
        picture(lines.into_iter().enumerate().map(at).collect(), &[])
    };
    let before = page(["one", "two", "three", "four", "Working (5s)"]);
    assert!(!page(["one", "two", "three", "four", "Working (6s)"]).turned(&before));
    assert!(page(["five", "six", "seven", "four", "Working (1s)"]).turned(&before));
}

#[test]
fn a_name_cut_by_the_edge_of_the_list_names_nobody() {
    let row = [("sidebar-core-agent-mini-t1", area(0.0, 90.0, 300.0, 44.0))];
    let mut name = seen("Rotate keys", (40.0, 95.0), TEXT, GROUND);
    let who = |name: &SeenText| picture(vec![name.clone()], &row).things[0].who().name;
    assert_eq!(who(&name), "Rotate keys");
    name.visible = 0.6;
    assert_eq!(who(&name), "");
}

#[test]
fn namesakes_are_told_apart_by_their_tab() {
    use super::picture::agree;
    let plain = "Update dependencies";
    let rows = ["", " · tab 3 · pane p2", " · tab 4…", " ·…"].map(|end| format!("{plain}{end}"));
    assert!(
        rows.iter()
            .all(|row| super::bare(row) == plain && agree(row, plain))
    );
    assert!(!agree(&rows[1], &rows[2]) && agree(&rows[1], &rows[3]));
    // A place has the same dot, and names no tab.
    assert_eq!(super::bare("docs-site · studio"), "docs-site · studio");
    assert!(!agree("docs-site · studio", "docs-site · mini"));
}

#[test]
fn a_japanese_title_is_no_heading_of_a_group() {
    let row = |name: &'static str, y: f32| (name, area(0.0, y, 300.0, 44.0));
    let rows = [
        row("sidebar-core-agent-mini-t1", 90.0),
        row("sidebar-core-agent-mini-t2", 134.0),
    ];
    let texts = |head: &str| {
        vec![
            seen(head, (16.0, 70.0), TEXT, GROUND),
            seen("ログイン失敗の回数を制限する", (40.0, 95.0), TEXT, GROUND),
            seen("Round tax per line", (40.0, 139.0), TEXT, GROUND),
        ]
    };
    let states = |head| {
        picture(texts(head), &rows)
            .doing(knows::Does::Agent)
            .map(|t| t.state)
            .collect::<Vec<_>>()
    };
    assert_eq!(states("AGENTS"), [None, None]);
    assert_eq!(
        states("FAILED · 2"),
        [Some(State::Failed), Some(State::Failed)]
    );
}

#[test]
fn a_card_without_its_first_line_names_nobody() {
    let card = [("attention-card-mini-t1", area(0.0, 80.0, 300.0, 200.0))];
    let head = vec![
        seen("Rotate keys", (12.0, 95.0), TEXT, GROUND),
        seen("7 min", (240.0, 95.0), TEXT, GROUND),
    ];
    let question = seen("How should it be handled?", (12.0, 116.0), TEXT, GROUND);
    let who = |texts| picture(texts, &card).things[0].who().name;
    let whole = [head, vec![question.clone()]].concat();
    assert_eq!(who(whole.clone()), "Rotate keys");
    assert_eq!(who(vec![question]), "");
    // Once answered it stays for a moment, and waits no more.
    let mut sent = whole.clone();
    sent[1].text = "Sent".into();
    let asks = |texts| picture(texts, &card).things[0].asks();
    assert!(asks(whole) && !asks(sent));
}

#[test]
fn a_place_is_a_space_and_its_host() {
    let row = [("finder-row-mini-t1", area(0.0, 90.0, 600.0, 52.0))];
    let texts = |place: &str| {
        let name = seen("Rotate keys", (40.0, 95.0), TEXT, GROUND);
        vec![name, seen(place, (40.0, 116.0), TEXT, GROUND)]
    };
    let place = |text| picture(texts(text), &row).things[0].who().place;
    let known = Some("billing-api · mini".to_owned());
    assert_eq!(place("billing-api · mini"), known);
    assert_eq!(place("billing-api · mini · /home/owner/src"), known);
    assert_eq!(place("Shown now billing-api · mini"), known);
}

/// Of a card for several its rows name them, and the card is known by what it
/// asks: two such cards are two.
#[test]
fn a_card_for_several_is_nobody_and_its_rows_are_somebody() {
    let of = |command: &str, said: &str| {
        let texts = vec![
            seen("3 agents ask this", (20.0, 100.0), TEXT, GROUND),
            seen("2 min", (220.0, 100.0), TEXT, GROUND),
            seen(command, (20.0, 120.0), TEXT, GROUND),
            seen("✓", (20.0, 150.0), TEXT, GROUND),
            seen("shop-fix", (50.0, 150.0), TEXT, GROUND),
            seen("Fix the login", (135.0, 150.0), MUTED, GROUND),
            seen(said, (265.0, 150.0), 0xebcb8b, GROUND),
        ];
        let rows = [
            ("attention-card-studio-t2", area(10.0, 90.0, 420.0, 200.0)),
            ("attention-member-studio-t2", area(15.0, 140.0, 400.0, 44.0)),
        ];
        picture(texts, &rows)
    };
    let pic = of("make test", " ");
    let card = pic.find("attention-card-studio-t2");
    let card = card.unwrap_or_else(|| panic!("no card"));
    assert_eq!(card.who().name, "3 agents ask this make test");
    let other = of("make lint", " ");
    let other = other
        .find("attention-card-studio-t2")
        .map(|card| card.who());
    assert!(other.is_some_and(|other| !other.is(&card.who())));
    let member = |pic: &Picture| {
        let member = pic.find("attention-member-studio-t2");
        member.map(|row| (row.who().name, row.asks()))
    };
    let name = "Fix the login".to_owned();
    assert_eq!(member(&pic), Some((name.clone(), true)));
    for said in ["asked alone", "Sent"] {
        let pic = of("make test", said);
        assert_eq!(member(&pic), Some((name.clone(), false)), "{said}");
    }
}
