//! The agents' own behaviour: keys, questions, and a screen that stays right
//! however it is drawn, checked with the terminal the app uses.
use super::*;
use crate::ux_lab::fleet::Question;
use sheprd_client::protocol::CellData;
use sheprd_terminal::{Damage, Emulator, Size};

fn question(want: usize) -> Question {
    Question {
        kind: "permission".into(),
        msg: "Claude needs your permission to use Bash".into(),
        screen: vec!["Bash command".into(), String::new(), "  rm -rf dist".into()],
        options: vec!["Yes".into(), "Yes, always".into(), "No".into()],
        no: Some(3),
        want: Some(want),
        ..Question::default()
    }
}

fn text_question(answer: &str) -> Question {
    Question {
        kind: "question".into(),
        screen: vec!["● どのブランチに向けて作りますか？".into()],
        text: Some(answer.into()),
        ..Question::default()
    }
}

fn agent(app: &str, plan: Vec<Step>) -> (Agent, News) {
    let mut news = News::new();
    let spec = AgentSpec {
        app: app.into(),
        plan,
        size: Some((60, 20)),
        ..AgentSpec::default()
    };
    let agent = Agent::new(spec, "/home/owner/src/api", 0.0, &mut news);
    (agent, news)
}

fn work(secs: f64) -> Step {
    let line =
        |n| format!("● 行 {n} を直しました。長い行は端末の幅で折り返します。ここまでで一行です。");
    Step::Work {
        secs,
        lines: (0..12).map(line).collect(),
    }
}

fn answers(news: &News) -> Vec<(String, bool)> {
    let of = |(_, what): &(f64, Happened)| match what {
        Happened::Answered { answer, right, .. } => Some((answer.clone(), *right)),
        _ => None,
    };
    news.iter().filter_map(of).collect()
}

fn strays(news: &News) -> usize {
    let of = |(_, what): &(f64, Happened)| match what {
        Happened::Stray { keys } => *keys,
        _ => 0,
    };
    news.iter().map(of).sum()
}

/// The rows a viewer's terminal shows, without the spaces at their ends.
struct Viewer(Emulator, Vec<String>);

impl Viewer {
    fn new(cols: u16, rows: u16) -> Self {
        let size = Size::new(cols, rows).unwrap_or_else(|e| panic!("{e}"));
        Self(Emulator::new(size, 1000), Vec::new())
    }

    fn feed(&mut self, output: &str) -> Vec<String> {
        self.0.feed(output.as_bytes());
        let width = usize::from(self.0.size().cols());
        let read = |cells: &[CellData]| {
            let symbols = cells.iter().filter(|cell| !cell.skip).map(|cell| {
                if cell.symbol.is_empty() {
                    " "
                } else {
                    cell.symbol.as_str()
                }
            });
            symbols.collect::<String>().trim_end().to_owned()
        };
        match self.0.take_damage() {
            Damage::Full(frame) => self.1 = frame.cells.chunks(width).map(read).collect(),
            Damage::Rows { rows, .. } => {
                for row in rows {
                    self.1[usize::from(row.y)] = read(&row.cells);
                }
            }
        }
        self.1.clone()
    }
}

#[test]
fn a_digit_answers_the_question_on_the_screen() {
    let (mut agent, mut news) = agent("claude", vec![Step::Ask(question(2)), work(5.0)]);
    assert_eq!(agent.phase(), Phase::Waiting);
    agent.input(b"2", 1.0, &mut news);
    assert_eq!(answers(&news), [("2".to_owned(), true)]);
    assert_eq!(agent.phase(), Phase::Working);
    assert_eq!(strays(&news), 0);
}

#[test]
fn arrows_and_return_choose_and_other_keys_are_stray() {
    let (mut agent, mut news) = agent("codex", vec![Step::Ask(question(3)), work(5.0)]);
    agent.input(b"\x1b[B\x1b[B\x1b[Bx9\r", 1.0, &mut news);
    assert_eq!(answers(&news), [("3".to_owned(), true)]);
    assert_eq!(strays(&news), 2);
    // The last option is a "no": the agent stops and waits for words.
    assert_eq!(agent.phase(), Phase::Idle);
}

#[test]
fn escape_and_letters_mean_what_the_program_says() {
    for (app, keys, answer) in [
        ("claude", "\x1b", "3"),
        ("codex", "y", "1"),
        ("claude", "n", "3"),
    ] {
        let (mut agent, mut news) = agent(app, vec![Step::Ask(question(1)), work(5.0)]);
        agent.input(keys.as_bytes(), 1.0, &mut news);
        assert_eq!(answers(&news)[0].0, answer, "{app} {keys:?}");
    }
    let (mut agent, mut news) = agent("gemini", vec![Step::Ask(question(1))]);
    agent.input(b"y", 1.0, &mut news);
    assert_eq!((answers(&news).len(), strays(&news)), (0, 1));
}

#[test]
fn text_is_typed_corrected_pasted_and_sent() {
    let (mut agent, mut news) = agent(
        "claude",
        vec![Step::Ask(text_question("develop に")), work(5.0)],
    );
    let mut viewer = Viewer::new(60, 20);
    viewer.feed(&agent.paint(true));
    agent.input("develop をに".as_bytes(), 1.0, &mut news);
    // A character cut between two frames is put together again.
    let (first, second) = "に".as_bytes().split_at(1);
    agent.input(b"\x7f\x7f", 1.1, &mut news);
    agent.input(first, 1.2, &mut news);
    agent.input(second, 1.3, &mut news);
    let rows = viewer.feed(&agent.take_output());
    assert!(rows.iter().any(|row| row == "❯ develop に"), "{rows:#?}");
    agent.input(b"\r", 1.4, &mut news);
    assert_eq!(answers(&news), [("develop に".to_owned(), true)]);
    // Return inside a paste is part of the text.
    agent.input(b"\x1b[200~one\rtwo\x1b[201~", 2.0, &mut news);
    assert_eq!(agent.unsent(), "one\ntwo");
}

#[test]
fn keys_to_an_agent_that_asks_nothing_are_told() {
    let (mut agent, mut news) = agent("claude", vec![work(50.0)]);
    agent.input(b"\r", 1.0, &mut news);
    agent.input(b"1", 1.0, &mut news);
    assert_eq!((strays(&news), agent.unsent()), (1, "1"));
    agent.input(b"\x1b", 1.0, &mut news);
    assert!(news.contains(&(1.0, Happened::Interrupted)));
    assert_eq!(agent.phase(), Phase::Idle);
    agent.input(b"\r", 2.0, &mut news);
    let prompt = Happened::Prompted {
        text: "1".into(),
        pictures: 0,
    };
    assert!(news.contains(&(2.0, prompt)));
}

#[test]
fn a_pasted_picture_path_becomes_a_picture() {
    let (mut agent, mut news) = agent("claude", vec![Step::Idle]);
    agent.input(b"\x1b[200~/tmp/herdr/paste.png\x1b[201~", 1.0, &mut news);
    assert_eq!(agent.unsent(), "[Image #1] ");
    agent.input("直して\r".as_bytes(), 2.0, &mut news);
    let prompt = Happened::Prompted {
        text: "直して".into(),
        pictures: 1,
    };
    assert!(news.contains(&(2.0, prompt)));
}

#[test]
fn a_shell_starts_an_agent() {
    let (mut agent, mut news) = agent("", Vec::new());
    assert_eq!(agent.status(), None);
    agent.input(b"claude\r", 1.0, &mut news);
    assert!(news.contains(&(
        1.0,
        Happened::Started {
            app: "claude".into()
        }
    )));
    assert_eq!(agent.phase(), Phase::Idle);
    assert_eq!(
        agent.status().map(|s| s["state"].clone()),
        Some("idle".into())
    );
}

#[test]
fn events_have_the_time_of_the_plan() {
    let (mut agent, mut news) = agent("claude", vec![work(4.0), Step::Ask(question(1))]);
    agent.advance(30.0, &mut news);
    assert_eq!(
        news.last(),
        Some(&(
            4.0,
            Happened::Phase {
                phase: Phase::Waiting
            }
        ))
    );
}

#[test]
fn a_plan_on_hold_goes_on_when_the_app_lists_the_fleet() {
    let plan = vec![Step::Hold, work(4.0), Step::Ask(question(1))];
    let (mut agent, mut news) = agent("claude", plan);
    agent.advance(90.0, &mut news);
    assert_eq!(agent.phase(), Phase::Working);
    agent.begin(90.0, &mut news);
    agent.advance(93.9, &mut news);
    assert_eq!(agent.phase(), Phase::Working);
    agent.begin(93.9, &mut news); // only what is on hold
    agent.advance(94.0, &mut news);
    assert_eq!(agent.phase(), Phase::Waiting);
    assert_eq!(news.last().map(|(at, _)| *at), Some(94.0));
}

#[test]
fn small_updates_and_a_full_paint_show_the_same_screen() {
    for app in ["claude", "codex", "gemini", ""] {
        let plan = vec![
            work(10.0),
            Step::Ask(question(1)),
            work(10.0),
            Step::Done {
                msg: "済み".into()
            },
        ];
        let (mut agent, mut news) = agent(app, plan);
        let mut viewer = Viewer::new(60, 20);
        viewer.feed(&agent.paint(true));
        for tick in 1..400 {
            let now = f64::from(tick) * 0.1;
            agent.advance(now, &mut news);
            match tick {
                30 => agent.input("下書きを一つ".as_bytes(), now, &mut news),
                120 => agent.input(b"\x1b[B", now, &mut news),
                150 => agent.input(b"1", now, &mut news),
                200 => {
                    agent.resize((44, 12));
                    viewer = Viewer::new(44, 12);
                }
                _ => {}
            }
            let shown = viewer.feed(&agent.take_output());
            if tick % 25 == 0 {
                let (cols, rows) = agent.size();
                let whole = Viewer::new(cols, rows).feed(&agent.paint(true));
                // After a tall block the real programs, too, leave empty rows
                // at the bottom until the next lines fill them.
                let end = |rows: &[String]| rows.iter().rposition(|row| !row.is_empty());
                let (Some(shown_end), Some(whole_end)) = (end(&shown), end(&whole)) else {
                    panic!("{app} shows nothing at {now}");
                };
                let last = &whole[whole_end - shown_end.min(whole_end)..=whole_end];
                assert_eq!(
                    &shown[shown_end + 1 - last.len()..=shown_end],
                    last,
                    "{app} at {now}"
                );
            }
        }
    }
}

#[test]
fn a_new_viewer_gets_the_history_it_asks_for() {
    let (mut agent, mut news) = agent("claude", vec![work(10.0), Step::Idle]);
    agent.advance(20.0, &mut news);
    let mut viewer = Viewer::new(60, 20);
    viewer.feed(&agent.paint(true));
    assert!(viewer.0.scroll_metrics().history > 0);
    let mut viewer = Viewer::new(60, 20);
    let rows = viewer.feed(&agent.paint(false));
    assert_eq!(viewer.0.scroll_metrics().history, 0);
    assert!(rows.iter().any(|row| row.contains("行 11")), "{rows:#?}");
}

#[test]
fn words_count_not_spaces_or_a_slip() {
    assert!(says("develop に 向けて作って", "develop に向けて作って"));
    assert!(says("Y", "y") && says("yes", "y"));
    assert!(!says("n", "y") && !says("30 day", "22"));
    assert!(says("Back to the shp", "Back to the shop"));
    assert!(!says("Back to the list", "Back to the shop"));
}
