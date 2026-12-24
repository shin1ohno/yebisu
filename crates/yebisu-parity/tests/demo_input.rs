//! Input that a person must not lose, and answers they did not give: keys as
//! the pinned emulator writes them, questions that open at a bad moment, and
//! drafts that move.
mod demo_support;

use demo_support::{ENTER, ESC, Outcome, paste, shown};
use std::collections::BTreeMap;
use yebisu_parity::{
    Error,
    demo::{AgentState, DemoHerd, MACHINE, Start},
};

const BLOCKED: Option<AgentState> = Some(AgentState::Blocked);
const IDLE: Option<AgentState> = Some(AgentState::Idle);
const WORKING: Option<AgentState> = Some(AgentState::Working);
/// Option with Backspace, as xterm and the pinned emulator send it.
const OPTION_BACKSPACE: &[u8] = b"\x1b\x7f";

fn state(herd: &DemoHerd, address: &str) -> Result<Option<AgentState>, Error> {
    Ok(herd.terminal(address)?.status.as_ref().map(|s| s.state))
}

/// `lab/t1` works on a prompt that leads to a question two seconds later.
fn asks_soon() -> Result<DemoHerd, Error> {
    let mut herd = DemoHerd::new(0);
    herd.input("lab/t1", b"run the tests\r")?;
    herd.advance(1_900);
    assert_eq!(state(&herd, "lab/t1")?, WORKING);
    Ok(herd)
}

#[test]
fn a_question_that_opens_between_paste_and_return_is_not_approved() -> Outcome {
    // Compose sends one paste, and Return 80 ms later.
    let mut herd = asks_soon()?;
    herd.input("lab/t1", &paste("コミットはしないで"))?;
    herd.advance(2_000);
    assert_eq!(state(&herd, "lab/t1")?, BLOCKED);
    herd.input("lab/t1", ENTER)?;
    herd.advance(30_000);
    let text = shown(&herd, "lab/t1")?;
    assert!(!text.contains("12 passed"), "{text}");
    assert!(text.contains("\n❯ コミットはしないで\n"), "{text}");
    Ok(())
}

#[test]
fn a_key_typed_into_a_draft_does_not_answer_the_question_that_just_opened() -> Outcome {
    let mut herd = asks_soon()?;
    herd.input("lab/t1", b"wh")?;
    herd.advance(2_000);
    for key in ["y", " ", "1"] {
        herd.input("lab/t1", key.as_bytes())?;
    }
    assert_eq!(state(&herd, "lab/t1")?, BLOCKED);
    assert!(shown(&herd, "lab/t1")?.ends_with("     why 1"));
    // The person can still say yes, and keeps the draft.
    herd.input("lab/t1", b"\x1b[A\x1b[A\r")?;
    assert_eq!(state(&herd, "lab/t1")?, WORKING);
    assert!(shown(&herd, "lab/t1")?.contains("❯ why 1"));
    Ok(())
}

#[test]
fn a_waiting_prompt_comes_back_when_the_command_is_refused() -> Outcome {
    for refuse in [ESC, b"3", b"\x03"] {
        let mut herd = asks_soon()?;
        herd.input("lab/t1", "次は README\r".as_bytes())?;
        herd.advance(2_000);
        assert_eq!(state(&herd, "lab/t1")?, BLOCKED);
        herd.input("lab/t1", refuse)?;
        assert_eq!(state(&herd, "lab/t1")?, IDLE);
        let text = shown(&herd, "lab/t1")?;
        assert!(text.contains("❯ 次は README"), "{refuse:?}: {text}");
        assert!(!text.contains("waiting until"), "{refuse:?}: {text}");
    }
    Ok(())
}

#[test]
fn a_waiting_prompt_runs_after_what_was_written_instead() -> Outcome {
    let mut herd = asks_soon()?;
    herd.input("lab/t1", b"then the footer\r")?;
    herd.advance(2_000);
    herd.input("lab/t1", &paste("only the header"))?;
    herd.input("lab/t1", ENTER)?;
    herd.advance(30_000);
    let text = shown(&herd, "lab/t1")?;
    let at = |what: &str| text.find(what).ok_or(format!("no {what:?} in {text}"));
    assert!(at("❯ only the header")? < at("❯ then the footer")?);
    assert_eq!(state(&herd, "lab/t1")?, Some(AgentState::Done));
    Ok(())
}

#[test]
fn option_backspace_deletes_a_word_and_is_not_esc() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.input("t3", b"fix the footer")?;
    herd.input("t3", OPTION_BACKSPACE)?;
    assert_eq!(state(&herd, "t3")?, WORKING, "it was not interrupted");
    let text = shown(&herd, "t3")?;
    assert!(text.contains("❯ fix the \n"), "{text}");
    herd.input("t1", OPTION_BACKSPACE)?;
    assert_eq!(state(&herd, "t1")?, BLOCKED, "it was not refused");
    Ok(())
}

#[test]
fn option_with_another_key_is_not_esc() -> Outcome {
    let mut herd = DemoHerd::new(0);
    for key in ["\u{1b}b", "\u{1b}\u{3}", "\u{1b}\t", "\u{1b}\0", "\u{1b}å"] {
        herd.input("t3", key.as_bytes())?;
        assert_eq!(state(&herd, "t3")?, WORKING, "{key:?}");
    }
    // The letter that Option made is text.
    assert!(shown(&herd, "t3")?.contains("❯ å\n"));
    // Option with Esc is Esc.
    herd.input("t3", b"\x1b\x1b")?;
    assert_eq!(state(&herd, "t3")?, IDLE);
    Ok(())
}

#[test]
fn a_mouse_report_is_never_return() -> Outcome {
    let mut herd = DemoHerd::new(0);
    for report in [&b"\x1b[M !!"[..], b"\x1b[<0;3;4M", b"\x1b[<0;3;4m"] {
        herd.input("t1", report)?;
        assert_eq!(state(&herd, "t1")?, BLOCKED, "{report:?}");
        assert!(shown(&herd, "t1")?.contains("❯ 1. Yes"), "{report:?}");
    }
    // Enter on the number pad is Return.
    herd.input("t1", b"\x1bOM")?;
    assert_eq!(state(&herd, "t1")?, WORKING);
    Ok(())
}

#[test]
fn a_full_width_answer_from_a_japanese_keyboard_counts() -> Outcome {
    for (answer, then) in [("１", WORKING), ("ｙ", WORKING), ("３", IDLE), ("Ｎ", IDLE)] {
        let mut herd = DemoHerd::new(0);
        herd.input("t1", answer.as_bytes())?;
        assert_eq!(state(&herd, "t1")?, then, "{answer}");
    }
    Ok(())
}

#[test]
fn a_cut_answer_to_a_question_says_so() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.input("t1", &paste(&"長い指示。".repeat(10_000)))?;
    assert!(shown(&herd, "t1")?.contains("the rest was cut"));
    Ok(())
}

#[test]
fn only_a_prompt_about_tests_leads_to_a_question() -> Outcome {
    let ends = |prompt: &str| -> Result<Option<AgentState>, Error> {
        let mut herd = DemoHerd::new(0);
        herd.input("lab/t1", &paste(prompt))?;
        herd.input("lab/t1", ENTER)?;
        herd.advance(10_000);
        state(&herd, "lab/t1")
    };
    for prompt in ["What is the latest change?", "Who won the contest?"] {
        assert_eq!(ends(prompt)?, Some(AgentState::Done), "{prompt}");
    }
    for prompt in [
        "Test it",
        "run all tests.",
        "もう一度テストして",
        "ユニットテストも",
    ] {
        assert_eq!(ends(prompt)?, BLOCKED, "{prompt}");
    }
    Ok(())
}

#[test]
fn up_and_down_give_back_a_half_written_command() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.input("t2", b"ls\rpwd\r")?;
    herd.input("t2", "echo 書きかけ".as_bytes())?;
    herd.input("t2", b"\x1b[A\x1b[A\x1b[A")?;
    assert!(shown(&herd, "t2")?.ends_with("% ls"));
    herd.input("t2", b"\x1b[B")?;
    assert!(shown(&herd, "t2")?.ends_with("% pwd"));
    herd.input("t2", b"\x1b[B\x1b[B")?;
    assert!(shown(&herd, "t2")?.ends_with("% echo 書きかけ"));
    // The next command starts with nothing kept.
    herd.input("t2", b"\r\x1b[A\x1b[B")?;
    assert!(shown(&herd, "t2")?.ends_with("% "));
    Ok(())
}

#[test]
fn ctrl_k_deletes_to_the_end_of_the_line() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.input("lab/t1", &paste("一行目\n二行目"))?;
    herd.input("lab/t1", b"\x01\x1b[C\x0b")?;
    let text = shown(&herd, "lab/t1")?;
    assert!(text.contains("❯ 一行目\n  二\n"), "{text}");
    Ok(())
}

#[test]
fn a_long_pasted_script_says_what_did_not_run() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let script: Vec<String> = (1..=40).map(|n| format!("echo line-{n}")).collect();
    herd.input("t2", &paste(&script.join("\n")))?;
    herd.input("t2", ENTER)?;
    let text = shown(&herd, "t2")?;
    assert!(text.contains("\nline-32\n"), "{text}");
    assert!(!text.contains("\nline-33\n"), "{text}");
    assert!(text.contains("8 more lines did not run"), "{text}");
    Ok(())
}

#[test]
fn pwd_is_the_folder_of_the_terminal() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.input("t2", b"pwd\r")?;
    assert!(shown(&herd, "t2")?.contains("\n/home/demo/shop\n"));
    herd.input("lab/t6", b"pwd\r")?;
    assert!(shown(&herd, "lab/t6")?.contains("\n/home/demo/sensors\n"));
    let home = herd.run(Start {
        cwd: Some(String::new()),
        ..Start::default()
    })?;
    assert_eq!(herd.terminal(&home)?.cwd, "/home/demo");
    herd.input(&home, b"pwd\r")?;
    assert!(shown(&herd, &home)?.contains("\n/home/demo\n"));
    // A folder is text from outside: it cannot turn the line around.
    let turned = herd.run(Start {
        cwd: Some("/home/\u{202e}demo".to_owned()),
        ..Start::default()
    })?;
    herd.input(&turned, b"pwd\r")?;
    assert!(shown(&herd, &turned)?.contains("\n/home/demo\n"));
    // The shell that is back after an agent is in the same folder.
    herd.input("t2", b"claude\r/exit\rclear\rpwd\r")?;
    assert!(shown(&herd, "t2")?.contains("/home/demo/shop\n"));
    Ok(())
}

#[test]
fn every_photo_has_its_own_path_and_its_own_number() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let mut paths = Vec::new();
    for name in ["a-2.png", "a.png", "a.png", "b-4x", "b", "b"] {
        paths.push(herd.put("lab/t1", name, 1)?);
    }
    let mut own = paths.clone();
    own.sort();
    own.dedup();
    assert_eq!(own.len(), paths.len(), "{paths:?}");
    herd.input("lab/t1", &paste(&paths.join(" ")))?;
    let all = "❯ [Image #1] [Image #2] [Image #3] [Image #4] [Image #5] [Image #6]\n";
    let text = shown(&herd, "lab/t1")?;
    assert!(text.contains(all), "{text}");
    Ok(())
}

#[test]
fn a_photo_name_is_one_word_for_a_shell() -> Outcome {
    let mut herd = DemoHerd::new(0);
    // The app writes a backslash before every character that a shell reads.
    let path = herd.put("lab/t1", "IMG (1)'$x;写真.png", 1)?;
    let safe = |c: char| !c.is_ascii() || c.is_ascii_alphanumeric() || "/._-+,:@%".contains(c);
    assert!(path.chars().all(safe), "{path}");
    assert!(path.contains("写真.png"), "{path}");
    Ok(())
}

#[test]
fn closing_an_agent_spares_helpers_that_have_a_pane() -> Outcome {
    let mut herd = DemoHerd::new(0);
    // Close Space ends each terminal in turn; a refusal is an error there.
    for address in ["lab/t2", "lab/t3"] {
        herd.kill(address)?;
    }
    assert!(herd.terminal("lab/t4")?.live());
    // A helper in no space is hidden, and ends with its agent.
    let mut herd = DemoHerd::new(0);
    let nowhere = BTreeMap::from([("herdr.space".to_owned(), String::new())]);
    herd.label("lab/t4", &nowhere)?;
    herd.kill("lab/t2")?;
    assert!(herd.terminal("lab/t3")?.live());
    let ended = herd.terminal("lab/t4")?;
    assert_eq!(ended.reason.as_deref(), Some("killed"));
    assert_eq!(ended.status, None);
    Ok(())
}

#[test]
fn a_terminal_can_start_on_the_named_own_machine() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let address = herd.run(Start {
        on: Some(MACHINE.to_owned()),
        ..Start::default()
    })?;
    assert_eq!(address, "t4");
    assert_eq!(herd.terminal(&address)?.machine(), MACHINE);
    Ok(())
}
