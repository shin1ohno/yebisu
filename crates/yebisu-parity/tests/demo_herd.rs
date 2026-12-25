//! What a person can do with the demo herd, with no protocol in between.
mod demo_support;

use demo_support::{ENTER, ESC, Outcome, paste, shown};
use yebisu_parity::{
    Error,
    demo::{self, AgentState, DemoHerd, Record},
};

fn state(herd: &DemoHerd, address: &str) -> Result<Option<AgentState>, Error> {
    Ok(herd.terminal(address)?.status.as_ref().map(|s| s.state))
}

fn progress(herd: &DemoHerd, address: &str) -> Result<Option<u8>, Error> {
    Ok(herd
        .terminal(address)?
        .status
        .as_ref()
        .and_then(|s| s.progress))
}

/// `turn > herdr.seen`, herdr-app's `docs/labels.md`.
fn unread(record: &Record) -> bool {
    let seen = record.labels.get("herdr.seen").and_then(|s| s.parse().ok());
    seen.is_some_and(|seen: u64| record.turn > seen)
}

#[test]
fn the_seed_has_two_machines_and_every_state() {
    let herd = DemoHerd::new(1_000);
    let seed: Vec<_> = herd
        .terminals()
        .map(|t| {
            let status = t.status.as_ref();
            (
                t.address.as_str(),
                status.map(|s| (s.app.as_str(), s.state, s.progress)),
                t.parent.as_deref(),
            )
        })
        .collect();
    let blocked = AgentState::Blocked;
    assert_eq!(blocked.kind(), Some("permission"));
    assert_eq!(
        seed,
        [
            ("t1", Some(("claude", blocked, None)), None),
            ("t2", None, None),
            ("t3", Some(("codex", AgentState::Working, Some(40))), None),
            ("lab/t1", Some(("claude", AgentState::Done, None)), None),
            ("lab/t2", Some(("claude", AgentState::Idle, None)), None),
            (
                "lab/t3",
                Some(("claude", AgentState::Working, None)),
                Some("lab/t2")
            ),
            (
                "lab/t4",
                Some(("claude", AgentState::Idle, None)),
                Some("lab/t2")
            ),
            ("lab/t5", Some(("codex", AgentState::Error, None)), None),
            ("lab/t6", None, None),
        ]
    );
    let new: Vec<_> = herd.terminals().filter(|t| unread(t)).collect();
    assert_eq!(new.len(), 1);
    assert_eq!(new[0].address, "lab/t1");
    assert!(herd.terminals().all(|t| t.live() && t.created_ms <= 1_000));
    assert_eq!(demo::HOST, "demo@demo.invalid");
    assert_eq!((demo::MACHINE, demo::OTHER_MACHINE), ("studio", "lab"));
}

#[test]
fn yes_runs_the_command_and_ends_done_and_unread() -> Outcome {
    for answer in [b"1".as_slice(), b"y", ENTER] {
        let mut herd = DemoHerd::new(0);
        assert!(shown(&herd, "t1")?.contains("Do you want to proceed?"));
        herd.input("t1", answer)?;
        assert_eq!(state(&herd, "t1")?, Some(AgentState::Working));
        assert!(!shown(&herd, "t1")?.contains("Do you want to proceed?"));
        assert!(herd.advance(3_000));
        assert!(shown(&herd, "t1")?.contains("12 passed"));
        assert!(herd.advance(5_000));
        assert_eq!(state(&herd, "t1")?, Some(AgentState::Done));
        assert_eq!(herd.terminal("t1")?.turn, 3);
        assert!(unread(herd.terminal("t1")?));
    }
    Ok(())
}

#[test]
fn no_and_esc_refuse_without_running_and_keep_the_turn() -> Outcome {
    let down = b"\x1b[B\x1b[B\r";
    for answer in [b"3".as_slice(), b"n", ESC, down] {
        let mut herd = DemoHerd::new(0);
        herd.input("t1", answer)?;
        assert_eq!(state(&herd, "t1")?, Some(AgentState::Idle), "{answer:?}");
        assert_eq!(herd.terminal("t1")?.turn, 2);
        herd.advance(60_000);
        assert_eq!(state(&herd, "t1")?, Some(AgentState::Idle));
        assert!(!shown(&herd, "t1")?.contains("12 passed"));
    }
    Ok(())
}

#[test]
fn dont_ask_again_is_kept_for_later_prompts() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.input("t1", b"2")?;
    herd.advance(10_000);
    herd.input("t1", b"run the tests again")?;
    herd.input("t1", ENTER)?;
    let mut now = 10_000;
    while state(&herd, "t1")? == Some(AgentState::Working) && now < 60_000 {
        now += 500;
        herd.advance(now);
    }
    assert_eq!(state(&herd, "t1")?, Some(AgentState::Done));

    let mut herd = DemoHerd::new(0);
    herd.input("t1", b"1")?;
    herd.advance(10_000);
    herd.input("t1", "もう一度テストして".as_bytes())?;
    herd.input("t1", ENTER)?;
    herd.advance(20_000);
    let blocked = AgentState::Blocked;
    assert_eq!(state(&herd, "t1")?, Some(blocked));
    Ok(())
}

#[test]
fn a_pasted_answer_waits_for_return_and_other_text_never_says_yes() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.input("t1", &paste("1"))?;
    let blocked = Some(AgentState::Blocked);
    assert_eq!(state(&herd, "t1")?, blocked);
    herd.input("t1", ENTER)?;
    assert_eq!(state(&herd, "t1")?, Some(AgentState::Working));

    let mut herd = DemoHerd::new(0);
    herd.input("t1", &paste("先に型チェックだけ走らせて"))?;
    assert_eq!(state(&herd, "t1")?, blocked);
    assert!(shown(&herd, "t1")?.contains("先に型チェックだけ走らせて"));
    herd.input("t1", ENTER)?;
    herd.advance(30_000);
    let text = shown(&herd, "t1")?;
    assert!(!text.contains("12 passed"), "{text}");
    assert!(text.contains("❯ 先に型チェックだけ走らせて"), "{text}");
    assert_eq!(state(&herd, "t1")?, Some(AgentState::Done));
    Ok(())
}

#[test]
fn esc_on_a_question_keeps_what_was_written() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.input("t1", &paste("先に型だけ見て"))?;
    herd.input("t1", ESC)?;
    assert_eq!(state(&herd, "t1")?, Some(AgentState::Idle));
    assert!(shown(&herd, "t1")?.contains("❯ 先に型だけ見て"));
    herd.input("t1", ENTER)?;
    assert_eq!(state(&herd, "t1")?, Some(AgentState::Working));
    Ok(())
}

#[test]
fn esc_interrupts_a_working_agent_for_good() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.advance(2_000);
    assert_eq!(progress(&herd, "t3")?, Some(41));
    herd.advance(20_000);
    assert_eq!(progress(&herd, "t3")?, Some(50));
    herd.input("t3", ESC)?;
    assert_eq!(state(&herd, "t3")?, Some(AgentState::Idle));
    assert_eq!(progress(&herd, "t3")?, None);
    assert_eq!(herd.terminal("t3")?.turn, 1);
    assert!(shown(&herd, "t3")?.contains("Interrupted"));
    herd.advance(600_000);
    assert_eq!(state(&herd, "t3")?, Some(AgentState::Idle));
    Ok(())
}

#[test]
fn esc_leaves_a_waiting_agent_and_its_draft_alone() -> Outcome {
    let mut herd = DemoHerd::new(0);
    for address in ["lab/t1", "lab/t2", "lab/t5"] {
        herd.input(address, "下書き".as_bytes())?;
        let (before, seq) = (herd.terminal(address)?.clone(), herd.seq());
        herd.input(address, ESC)?;
        assert_eq!(*herd.terminal(address)?, before);
        assert_eq!(herd.seq(), seq);
        assert!(shown(&herd, address)?.contains("❯ 下書き"));
    }
    Ok(())
}

#[test]
fn progress_ends_done_after_two_minutes() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.advance(119_999);
    assert_eq!(progress(&herd, "t3")?, Some(99));
    assert!(herd.advance(120_000));
    assert_eq!(state(&herd, "t3")?, Some(AgentState::Done));
    assert_eq!(herd.terminal("t3")?.turn, 1);
    Ok(())
}

#[test]
fn a_japanese_prompt_is_shown_sent_and_answered() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let prompt = "レジの合計を直して。\n税込みで 1 円ずれます。";
    herd.input("lab/t1", &paste(prompt))?;
    let text = shown(&herd, "lab/t1")?;
    assert!(text.contains("❯ レジの合計を直して。\n  税込みで 1 円ずれます。"));
    assert_eq!(state(&herd, "lab/t1")?, Some(AgentState::Done), "not sent");
    herd.input("lab/t1", ENTER)?;
    assert_eq!(state(&herd, "lab/t1")?, Some(AgentState::Working));
    let status = herd.terminal("lab/t1")?.status.clone().ok_or("no status")?;
    assert_eq!(status.msg, "レジの合計を直して。");
    herd.advance(10_000);
    assert_eq!(state(&herd, "lab/t1")?, Some(AgentState::Done));
    let text = shown(&herd, "lab/t1")?;
    assert!(text.contains("「レジの合計を直して。」"), "{text}");
    Ok(())
}

#[test]
fn a_prompt_for_a_working_agent_waits_its_turn() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.input("t3", b"then fix the footer\r")?;
    assert_eq!(progress(&herd, "t3")?, Some(40));
    herd.advance(120_000);
    assert_eq!(state(&herd, "t3")?, Some(AgentState::Working));
    herd.advance(130_000);
    assert_eq!(state(&herd, "t3")?, Some(AgentState::Done));
    assert!(shown(&herd, "t3")?.contains("❯ then fix the footer"));
    assert_eq!(herd.terminal("t3")?.turn, 2);
    Ok(())
}

#[test]
fn return_tries_again_after_an_error() -> Outcome {
    let mut herd = DemoHerd::new(0);
    assert!(shown(&herd, "lab/t5")?.contains("529"));
    herd.input("lab/t5", ENTER)?;
    assert_eq!(state(&herd, "lab/t5")?, Some(AgentState::Working));
    herd.advance(30_000);
    assert_eq!(state(&herd, "lab/t5")?, Some(AgentState::Done));
    // Return with nothing written does nothing elsewhere.
    let before = herd.seq();
    herd.input("lab/t2", ENTER)?;
    assert_eq!(herd.seq(), before);
    Ok(())
}

#[test]
fn a_helper_that_finishes_is_told_to_the_agent_that_started_it() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let title = herd
        .terminal("lab/t3")?
        .title
        .clone()
        .ok_or("no helper title")?;
    let line = format!("Helper finished: {title}");
    assert!(!shown(&herd, "lab/t2")?.contains(&line));
    herd.advance(300_000);
    assert_eq!(state(&herd, "lab/t3")?, Some(AgentState::Done));
    assert!(shown(&herd, "lab/t2")?.contains(&line));
    assert_eq!(state(&herd, "lab/t2")?, Some(AgentState::Idle));
    Ok(())
}

#[test]
fn the_shell_edits_whole_characters_and_runs_a_few_commands() -> Outcome {
    let mut herd = DemoHerd::new(0);
    // A family is one character of seven code points; が here is two.
    herd.input("t2", "echo 日本語👨‍👩‍👧‍👦か\u{3099}".as_bytes())?;
    herd.input("t2", b"\x7f\x7f")?;
    assert!(shown(&herd, "t2")?.ends_with("% echo 日本語"));
    herd.input("t2", b"\x1b[D\x1b[D")?;
    herd.input("t2", "の".as_bytes())?;
    herd.input("t2", ENTER)?;
    let text = shown(&herd, "t2")?;
    assert!(text.contains("% echo 日の本語\n日の本語\n"), "{text}");
    herd.input("t2", b"ls\rgit status\rnope\r")?;
    let text = shown(&herd, "t2")?;
    assert!(text.contains("Cargo.toml"));
    assert!(text.contains("On branch main"));
    assert!(text.contains("command not found: nope"));
    herd.input("t2", b"\x1b[A")?;
    assert!(shown(&herd, "t2")?.ends_with("% nope"));
    herd.input("t2", b"\x03")?;
    assert!(shown(&herd, "t2")?.ends_with("% "));
    herd.input("t2", b"clear\r")?;
    assert!(!shown(&herd, "t2")?.contains("git status"));
    Ok(())
}

#[test]
fn a_character_may_come_in_two_pieces() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let text = "語👍";
    for at in 1..text.len() {
        herd.input("t2", &text.as_bytes()[..at])?;
        herd.input("t2", &text.as_bytes()[at..])?;
        assert!(shown(&herd, "t2")?.ends_with("% 語👍"), "cut at {at}");
        herd.input("t2", b"\x15")?;
    }
    // Bytes that can never be text are shown as such, and end nothing.
    herd.input("t2", &[0xff, b'a', 0xc3])?;
    herd.input("t2", b"b")?;
    assert!(shown(&herd, "t2")?.ends_with("% \u{fffd}a\u{fffd}b"));
    Ok(())
}

#[test]
fn a_pasted_command_waits_for_return() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.input("t2", &paste("echo one\necho two\n"))?;
    let text = shown(&herd, "t2")?;
    assert!(!text.contains("\none"), "{text}");
    herd.input("t2", ENTER)?;
    let text = shown(&herd, "t2")?;
    assert!(text.contains("\none\ntwo\n"), "{text}");
    Ok(())
}

#[test]
fn exit_ends_the_shell_and_an_agent_can_start_in_one() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.input("lab/t6", b"codex\r")?;
    assert_eq!(state(&herd, "lab/t6")?, Some(AgentState::Idle));
    herd.input("lab/t6", b"/exit\r")?;
    assert_eq!(state(&herd, "lab/t6")?, None);
    herd.input("lab/t6", b"exit\r")?;
    let record = herd.terminal("lab/t6")?;
    assert!(!record.live());
    assert_eq!(record.reason.as_deref(), Some("exited"));
    assert_eq!(record.exit_code, Some(0));
    assert_eq!(
        herd.input("lab/t6", b"x"),
        Err(Error::NotReady("terminal")),
        "nothing runs there"
    );
    Ok(())
}

#[test]
fn a_photo_is_stored_by_name_and_shown_as_an_image() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let first = herd.put("lab/t1", "paste.png", 1_234)?;
    let second = herd.put("lab/t1", "paste.png", 99)?;
    assert!(first.starts_with('/') && first.ends_with("/paste.png"));
    assert!(second.ends_with("/paste-2.png"));
    for name in ["", "..", "a/b.png", "a\nb.png", &"x".repeat(500)] {
        assert!(herd.put("lab/t1", name, 1).is_err(), "{name:?}");
    }
    herd.input("lab/t1", &paste(&format!("この写真 {second} を見て")))?;
    let text = shown(&herd, "lab/t1")?;
    assert!(text.contains("❯ この写真 [Image #2] を見て"), "{text}");
    Ok(())
}

/// Everything a viewer can read, to compare two herds.
fn all(herd: &DemoHerd) -> Result<Vec<(Record, String)>, Error> {
    herd.terminals()
        .map(|t| Ok((t.clone(), shown(herd, &t.address)?)))
        .collect()
}

#[test]
fn the_same_times_give_the_same_herd_however_they_are_cut() -> Outcome {
    let mut jump = DemoHerd::new(5);
    let mut steps = DemoHerd::new(5);
    for herd in [&mut jump, &mut steps] {
        herd.input("t1", b"1")?;
        herd.input("lab/t1", b"write a test for it\r")?;
    }
    for now in (5..200_005).step_by(777) {
        steps.advance(now);
    }
    steps.advance(200_005);
    jump.advance(200_005);
    assert_eq!(all(&jump)?, all(&steps)?);
    assert_eq!(jump.seq(), steps.seq());

    // The clock never goes back, and nothing is left to do at the end.
    assert!(!jump.advance(3));
    assert_eq!(jump.now_ms(), 200_005);
    jump.advance(u64::MAX);
    assert!(!jump.advance(u64::MAX));
    assert_eq!(jump.next_due(), None);
    Ok(())
}

#[test]
fn next_due_is_the_first_time_something_changes() -> Outcome {
    let mut herd = DemoHerd::new(0);
    for _ in 0..50 {
        let Some(due) = herd.next_due() else { break };
        assert!(due > herd.now_ms());
        assert!(!herd.advance(due - 1), "nothing before {due}");
        assert!(herd.advance(due), "something at {due}");
    }
    assert!(herd.now_ms() > 10_000);
    Ok(())
}

#[test]
fn hostile_text_stays_text() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let hostile = "a\u{1b}]0;x\u{7}\u{202e}b\u{2066}\u{9b}31m\u{0}שלום";
    herd.input("lab/t1", &paste(hostile))?;
    herd.input("lab/t1", ENTER)?;
    herd.advance(10_000);
    let text = shown(&herd, "lab/t1")?;
    assert!(text.contains("שלום"));
    let bad = |c: char| (c.is_control() && c != '\n') || "\u{202e}\u{2066}".contains(c);
    assert!(!text.contains(bad), "{text:?}");
    Ok(())
}

#[test]
fn a_huge_or_unfinished_paste_is_cut_and_said_so() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.input("lab/t1", &paste(&"あ".repeat(400_000)))?;
    let text = shown(&herd, "lab/t1")?;
    assert!(text.len() < 32 << 10, "{} bytes shown", text.len());
    assert!(text.contains("cut"), "{text}");
    herd.input("lab/t1", ENTER)?;
    herd.advance(20_000);
    assert!(shown(&herd, "lab/t1")?.len() < 128 << 10);

    // Esc alone ends a paste that never ended, and the keys work again.
    let mut herd = DemoHerd::new(0);
    herd.input("t3", b"\x1b[200~never ends")?;
    herd.input("t3", ESC)?;
    herd.input("t3", ESC)?;
    assert_eq!(state(&herd, "t3")?, Some(AgentState::Idle));
    Ok(())
}

#[test]
fn a_paste_may_come_in_pieces() -> Outcome {
    let whole = paste("一行目\n二行目");
    for cut in 1..whole.len() {
        let mut herd = DemoHerd::new(0);
        // A client cuts only long pastes, never inside the opening mark.
        if cut < 6 {
            continue;
        }
        herd.input("lab/t1", &whole[..cut])?;
        herd.input("lab/t1", &whole[cut..])?;
        let text = shown(&herd, "lab/t1")?;
        assert!(text.contains("❯ 一行目\n  二行目"), "cut at {cut}: {text}");
    }
    Ok(())
}
