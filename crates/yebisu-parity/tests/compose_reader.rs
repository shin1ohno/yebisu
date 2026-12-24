//! What some programs need beside one paste and Return.
use yebisu_parity::{
    Result,
    compose::{
        Desk, DraftKey, Msg, Outbox, RETURN_DELAY_MS, Reader, Report, SendId, Sent, Step, Target,
        Template,
    },
};

const ID: SendId = SendId(1);

fn target() -> Target {
    Target {
        generation: 1,
        boot: "boot".into(),
        target: "pane".into(),
    }
}

/// Every step until the end, with a report after each one that needs it.
fn steps(text: &str, photos: usize, reader: Reader) -> Result<Vec<Step>> {
    let here = target();
    let mut out =
        Outbox::new(ID, here.clone(), Template::new(text, photos)?, true, 0).read_by(reader);
    let mut seen = Vec::new();
    for now in (0..50_u64).map(|tick| tick * 40) {
        let step = out.step(now, Some(&here));
        match &step {
            Step::Wait => continue,
            Step::Upload | Step::Paste(_) | Step::Type(_) => {
                // Nothing follows the text before it is written.
                assert_eq!(out.step(now + 1, Some(&here)), Step::Wait);
                assert_eq!(out.step(now + 2 * RETURN_DELAY_MS, Some(&here)), Step::Wait);
                out.report(ID, now, Report::Pasted);
            }
            _ => {}
        }
        let end = matches!(step, Step::Finish(_) | Step::Restore(_));
        seen.push(step);
        if end {
            break;
        }
    }
    Ok(seen)
}

#[test]
fn issue_491_codex_gets_a_right_key_between_the_paste_and_return() -> Result<()> {
    let text = "line1\nline2\nline3";
    for app in ["codex", "Codex"] {
        assert_eq!(
            steps(text, 0, Reader::new(Some(app), false))?,
            [
                Step::Paste(text.into()),
                Step::Right,
                Step::Return,
                Step::Finish(Sent::WithReturn),
            ]
        );
    }
    for app in [Some("claude"), Some("claude-code"), Some(""), None] {
        assert_eq!(
            steps(text, 0, Reader::new(app, false))?,
            [
                Step::Paste(text.into()),
                Step::Return,
                Step::Finish(Sent::WithReturn),
            ]
        );
    }
    Ok(())
}

#[test]
fn issue_1017_a_question_gets_the_answer_as_one_key() -> Result<()> {
    for key in ["2", "y", "2\n"] {
        assert_eq!(
            steps(key, 0, Reader::new(Some("claude"), true))?,
            [
                Step::Type(key.trim_end().into()),
                Step::Finish(Sent::TextOnly),
            ]
        );
    }
    assert_eq!(
        steps("2", 0, Reader::new(Some("claude"), false))?,
        [
            Step::Paste("2".into()),
            Step::Return,
            Step::Finish(Sent::WithReturn),
        ]
    );
    Ok(())
}

#[test]
fn longer_text_for_a_question_stays_one_paste() -> Result<()> {
    // Typed into a menu, the 2 in the middle would choose an option.
    for text in ["use 2 workers", "12", "は", "?", "- "] {
        assert_eq!(
            steps(text, 0, Reader::new(None, true))?.first(),
            Some(&Step::Paste(text.into())),
        );
    }
    assert_eq!(
        steps("2", 1, Reader::new(None, true))?.first(),
        Some(&Step::Upload)
    );
    Ok(())
}

#[test]
fn the_desk_hands_the_reader_to_the_message() -> Result<()> {
    let mut desk = Desk::default();
    let key = DraftKey {
        host: "host".into(),
        target: "pane".into(),
    };
    let mut sheet = desk.open(&key, true)?;
    sheet.update(Msg::Insert {
        range: None,
        text: "2".into(),
    });
    sheet.update(Msg::Send);
    desk.send_to(&mut sheet, target(), Reader::new(None, true), 0)?;
    assert_eq!(desk.step(0, Some(&target())), Step::Type("2".into()));
    Ok(())
}
