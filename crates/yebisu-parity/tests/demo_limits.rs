//! The demo's limits and small rules, each held by a test that fails when the
//! rule is gone.
mod demo_support;

use demo_support::{ENTER, ESC, Outcome, paste, shown};
use std::collections::BTreeMap;
use yebisu_parity::{
    Error,
    demo::{AgentState, DemoHerd, Start},
};

const CTRL_C: &[u8] = b"\x03";

fn state(herd: &DemoHerd, address: &str) -> Result<Option<AgentState>, Error> {
    Ok(herd.terminal(address)?.status.as_ref().map(|s| s.state))
}

#[test]
fn the_ninth_waiting_prompt_stays_in_the_draft() -> Outcome {
    let mut herd = DemoHerd::new(0);
    for n in 1..=9 {
        herd.input("t3", format!("next {n}").as_bytes())?;
        herd.input("t3", ENTER)?;
    }
    let text = shown(&herd, "t3")?;
    assert!(text.contains("❯ next 9\n"), "{text}");
    assert!(text.contains("8 waiting until this is done"), "{text}");
    Ok(())
}

#[test]
fn esc_gives_back_what_waited_and_what_was_being_written() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.input("t3", "一つ目\r".as_bytes())?;
    herd.input("t3", "二つ目\r".as_bytes())?;
    herd.input("t3", "書きかけ".as_bytes())?;
    herd.input("t3", ESC)?;
    let text = shown(&herd, "t3")?;
    assert!(text.contains("❯ 一つ目\n  二つ目\n  書きかけ\n"), "{text}");
    Ok(())
}

#[test]
fn ctrl_c_stops_the_work_then_clears_then_asks_before_it_leaves() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.input("t3", b"draft")?;
    herd.input("t3", CTRL_C)?;
    assert_eq!(state(&herd, "t3")?, Some(AgentState::Idle));
    assert!(shown(&herd, "t3")?.contains("❯ draft\n"), "the draft stays");
    herd.input("t3", CTRL_C)?;
    assert!(!shown(&herd, "t3")?.contains("❯ draft\n"));
    herd.input("t3", CTRL_C)?;
    assert!(shown(&herd, "t3")?.contains("Ctrl-C again to leave"));
    // Any other key takes it back.
    herd.input("t3", b"\x1b[C")?;
    assert!(!shown(&herd, "t3")?.contains("Ctrl-C again to leave"));
    herd.input("t3", CTRL_C)?;
    assert_eq!(state(&herd, "t3")?, Some(AgentState::Idle));
    herd.input("t3", CTRL_C)?;
    assert_eq!(state(&herd, "t3")?, None, "the shell is back");
    Ok(())
}

#[test]
fn a_line_end_of_two_bytes_is_one_return() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.input("lab/t1", b"one\r\n")?;
    assert_eq!(state(&herd, "lab/t1")?, Some(AgentState::Working));
    assert!(shown(&herd, "lab/t1")?.contains("❯ \n"), "nothing is left");
    herd.input("t2", b"echo x\r\n")?;
    assert!(shown(&herd, "t2")?.ends_with("% echo x\nx\ndemo@studio % "));
    Ok(())
}

#[test]
fn the_cut_note_goes_when_the_text_goes() -> Outcome {
    for (address, clear) in [("lab/t1", &b"\x03"[..]), ("t2", b"\x15")] {
        let mut herd = DemoHerd::new(0);
        herd.input(address, &paste(&"x".repeat(70_000)))?;
        assert!(shown(&herd, address)?.contains("the rest was cut"));
        herd.input(address, clear)?;
        assert!(!shown(&herd, address)?.contains("the rest was cut"));
    }
    Ok(())
}

#[test]
fn a_prompt_wraps_only_when_it_is_wider_than_the_pane() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.resize("lab/t1", 40, 24)?;
    // One cell stays free for the cursor, two are for the mark.
    herd.input("lab/t1", &paste(&"x".repeat(37)))?;
    let whole = format!("❯ {}\n", "x".repeat(37));
    assert!(shown(&herd, "lab/t1")?.contains(&whole));
    herd.input("lab/t1", b"y")?;
    let next = format!("❯ {}\n  y\n", "x".repeat(37));
    assert!(shown(&herd, "lab/t1")?.contains(&next));
    Ok(())
}

#[test]
fn many_short_lines_are_bounded_too() -> Outcome {
    let mut herd = DemoHerd::new(0);
    for _ in 0..600 {
        herd.input("t2", b"echo a\r")?;
    }
    let lines = herd.screen("t2")?.lines.len();
    assert!(lines <= 501, "{lines} lines");
    Ok(())
}

#[test]
fn the_time_of_a_state_is_when_it_began() -> Outcome {
    let mut herd = DemoHerd::new(10);
    herd.advance(9_000);
    let record = herd.terminal("t3")?;
    assert_eq!(record.status_ms, 10, "progress is no new state");
    herd.input("t3", ESC)?;
    assert_eq!(herd.terminal("t3")?.status_ms, 9_000);
    Ok(())
}

#[test]
fn a_shell_hears_nothing_of_a_helper() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.input("lab/t2", b"/exit\r")?;
    herd.advance(300_000);
    assert_eq!(state(&herd, "lab/t3")?, Some(AgentState::Done));
    assert!(!shown(&herd, "lab/t2")?.contains("Helper finished"));
    Ok(())
}

#[test]
fn the_newest_ended_terminal_is_still_listed() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.kill("t1")?;
    let mut last = String::new();
    for now in 1..=40 {
        herd.advance(now);
        last = herd.run(Start::default())?;
        herd.kill(&last)?;
    }
    assert!(herd.terminal(&last)?.finished_ms.is_some());
    assert_eq!(herd.terminal("t1").err(), Some(Error::Missing("terminal")));
    assert_eq!(herd.terminals().filter(|t| !t.live()).count(), 32);
    Ok(())
}

#[test]
fn labels_written_one_by_one_are_bounded() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let one = |n: usize| BTreeMap::from([(format!("x{n}"), "1".to_owned())]);
    let taken = (0..100).filter(|n| herd.label("t2", &one(*n)).is_ok());
    // The space, the tab and the seen turn are there already.
    assert_eq!(taken.count(), 29);
    // At the limit a label can still change and go.
    let seen = BTreeMap::from([("herdr.seen".to_owned(), "9".to_owned())]);
    herd.label("t2", &seen)?;
    herd.label("t2", &BTreeMap::from([("x0".to_owned(), String::new())]))?;
    herd.label("t2", &one(500))?;
    Ok(())
}

#[test]
fn photos_are_bounded_in_number_and_size() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let taken = (0..100).filter(|_| herd.put("t2", "a.png", 1).is_ok());
    assert_eq!(taken.count(), 64);
    let full = herd.put("t2", "a.png", 1);
    assert_eq!(full, Err(Error::Full("the terminal's files")));
    // Another terminal has its own room.
    let most = 16 << 20;
    herd.put("lab/t1", "a.png", most)?;
    let large = herd.put("lab/t1", "a.png", most + 1);
    assert!(matches!(large, Err(Error::TooLarge { .. })), "{large:?}");
    Ok(())
}

#[test]
fn a_long_prompt_is_repeated_in_twenty_lines() -> Outcome {
    let sent = |lines: usize| -> Result<String, Error> {
        let mut herd = DemoHerd::new(0);
        let text: Vec<String> = (1..=lines).map(|n| format!("row {n}")).collect();
        herd.input("lab/t1", &paste(&text.join("\n")))?;
        herd.input("lab/t1", ENTER)?;
        shown(&herd, "lab/t1")
    };
    assert!(sent(20)?.contains("  row 20\n"));
    assert!(!sent(20)?.contains("more lines"));
    assert!(sent(21)?.contains("  row 20\n  … 1 more lines\n"));
    Ok(())
}

#[test]
fn a_command_is_bounded() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let start = |argv: Vec<String>| Start {
        argv,
        ..Start::default()
    };
    herd.run(start(vec!["x".repeat(8_191)]))?;
    let over = herd.run(start(vec!["x".repeat(8_192)]));
    assert!(matches!(over, Err(Error::TooLarge { .. })), "{over:?}");
    let many = herd.run(start(vec![String::new(); 9_000]));
    assert!(matches!(many, Err(Error::TooLarge { .. })), "{many:?}");
    Ok(())
}

#[test]
fn no_character_that_hides_or_turns_text_is_shown() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let hidden = "\u{ad}\u{61c}\u{200b}\u{200e}\u{200f}\u{202a}\u{202e}\u{2060}\u{2066}\u{206f}\u{feff}\u{fff9}\u{fffb}\u{e0001}\u{e0fff}\u{85}\u{9b}";
    herd.input("lab/t1", &paste(&format!("a{hidden}b")))?;
    assert!(shown(&herd, "lab/t1")?.contains("❯ ab\n"));
    // Persian and joined emoji need their joiners.
    herd.input("t2", &paste("می\u{200c}خواهم👨\u{200d}👩"))?;
    assert!(shown(&herd, "t2")?.ends_with("% می\u{200c}خواهم👨\u{200d}👩"));
    Ok(())
}

#[test]
fn a_tab_that_does_not_fit_is_cut_and_said_so() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let room = 64 << 10;
    herd.input("t2", &paste(&"x".repeat(room - 2)))?;
    assert!(!shown(&herd, "t2")?.contains("the rest was cut"));
    herd.input("t2", &paste("\t"))?;
    assert!(shown(&herd, "t2")?.contains("the rest was cut"));
    Ok(())
}

#[test]
fn a_printed_line_is_bounded() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.input("t2", format!("echo {}\r", "語".repeat(5_000)).as_bytes())?;
    let screen = herd.screen("t2")?;
    let longest = screen.lines.iter().flatten().map(|span| span.text.len());
    let longest = longest.max().unwrap_or_default();
    assert!((2_000..=2_051).contains(&longest), "{longest} bytes");
    Ok(())
}

#[test]
fn the_history_keeps_the_newest_commands_and_no_empty_or_huge_one() -> Outcome {
    let mut herd = DemoHerd::new(0);
    for n in 1..=60 {
        herd.input("t2", format!("echo {n}\r").as_bytes())?;
    }
    herd.input("t2", b"  \r")?;
    herd.input("t2", format!("echo {}\r", "z".repeat(5_000)).as_bytes())?;
    herd.input("t2", b"\x1b[A")?;
    assert!(shown(&herd, "t2")?.ends_with("% echo 60"));
    herd.input("t2", &b"\x1b[A".repeat(200))?;
    assert!(shown(&herd, "t2")?.ends_with("% echo 11"));
    Ok(())
}

#[test]
fn ctrl_d_with_text_deletes_and_never_ends_the_shell() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.input("t2", b"abc\x01\x04")?;
    assert!(herd.terminal("t2")?.live());
    assert!(shown(&herd, "t2")?.ends_with("% bc"));
    herd.input("t2", b"\x04\x04")?;
    assert!(herd.terminal("t2")?.live());
    herd.input("t2", b"\x04")?;
    assert!(!herd.terminal("t2")?.live());
    Ok(())
}

#[test]
fn typing_works_again_after_a_paste_that_broke_off() -> Outcome {
    let mut herd = DemoHerd::new(0);
    // The connection ended inside the end mark.
    herd.input("t2", b"\x1b[200~ab\x1b[20")?;
    herd.input("t2", ESC)?;
    herd.input("t2", b"c")?;
    assert!(shown(&herd, "t2")?.ends_with("% abc"));
    Ok(())
}

#[test]
fn a_long_draft_shows_the_rows_at_the_cursor() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let rows: Vec<String> = (1..=12).map(|n| format!("row-{n:02}")).collect();
    herd.input("lab/t1", &paste(&rows.join("\n")))?;
    let text = shown(&herd, "lab/t1")?;
    assert!(
        text.contains("❯ row-05\n") || text.contains("  row-05\n"),
        "{text}"
    );
    assert!(text.contains("  row-12\n"), "{text}");
    assert!(!text.contains("row-04"), "{text}");
    let screen = herd.screen("lab/t1")?;
    let at: String = screen.lines[screen.row]
        .iter()
        .map(|s| s.text.as_str())
        .collect();
    assert_eq!(at, "  row-12");
    Ok(())
}

#[test]
fn return_with_a_modifier_writes_a_line_and_sends_nothing() -> Outcome {
    for key in [&b"\x1b\r"[..], b"\x1b\n", b"\n", b"\x1b[13;2u"] {
        let mut herd = DemoHerd::new(0);
        herd.input("lab/t1", b"one")?;
        herd.input("lab/t1", key)?;
        herd.input("lab/t1", b"two")?;
        assert_eq!(state(&herd, "lab/t1")?, Some(AgentState::Done), "{key:?}");
        let text = shown(&herd, "lab/t1")?;
        assert!(text.contains("❯ one\n  two\n"), "{key:?}: {text}");
    }
    Ok(())
}

#[test]
fn the_line_end_of_a_pasted_command_is_no_empty_line() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.input("t2", &paste("ls\r\n"))?;
    assert!(shown(&herd, "t2")?.ends_with("% ls"));
    Ok(())
}

#[test]
fn deleting_a_word_or_a_line_stops_where_it_should() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.input("lab/t1", &paste("一行目\nfix src/cart.rs"))?;
    herd.input("lab/t1", b"\x17")?;
    assert!(shown(&herd, "lab/t1")?.contains("❯ 一行目\n  fix \n"));
    herd.input("lab/t1", b"\x15")?;
    assert!(shown(&herd, "lab/t1")?.contains("❯ 一行目\n  \n"));
    Ok(())
}
