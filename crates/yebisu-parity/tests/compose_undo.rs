//! Undo and Redo in the message field.
use yebisu_parity::{
    Error, Result,
    compose::{
        AttachmentId, Composer, Desk, DictationId, DraftKey, EditKey, Editor, Effect,
        MAX_TEXT_BYTES, MAX_UNDO_STEPS, Msg, Report, SendFailure, Step, Target,
    },
};

fn typed(editor: &mut Editor, text: &str) -> Result<()> {
    text.chars()
        .try_for_each(|c| editor.replace(None, &c.to_string()))
}

/// The texts that Undo goes back over, the present one first.
fn back(editor: &mut Editor) -> Vec<String> {
    let mut texts = vec![editor.text().to_owned()];
    while editor.undo() {
        texts.push(editor.text().to_owned());
    }
    texts
}

#[test]
fn undo_takes_back_word_by_word_and_redo_brings_them_again() -> Result<()> {
    let mut e = Editor::default();
    assert!(!e.undo() && !e.redo());
    typed(&mut e, "fix the  bug\nnow")?;
    let texts = [
        "fix the  bug\nnow",
        "fix the  bug\n",
        "fix the  ",
        "fix ",
        "",
    ];
    assert_eq!(back(&mut e), texts);
    for text in texts.into_iter().rev().skip(1) {
        assert!(e.redo());
        assert_eq!(e.text(), text);
        let end = e.len_utf16();
        assert_eq!(e.selected(), end..end);
    }
    assert!(!e.redo());
    Ok(())
}

#[test]
fn a_new_change_ends_redo() -> Result<()> {
    let mut e = Editor::default();
    typed(&mut e, "one two")?;
    assert!(e.undo());
    typed(&mut e, "six")?;
    assert!(!e.redo());
    assert_eq!(back(&mut e), ["one six", "one ", ""]);
    Ok(())
}

#[test]
fn a_moved_caret_begins_a_step_and_the_same_caret_does_not() -> Result<()> {
    let mut e = Editor::default();
    typed(&mut e, "ab")?;
    // UIKit tells the caret after each key.
    e.select(2..2, false);
    typed(&mut e, "c")?;
    e.key(EditKey::Left, false);
    e.key(EditKey::Right, false);
    typed(&mut e, "d")?;
    e.select(0..0, false);
    typed(&mut e, "x")?;
    assert_eq!(back(&mut e), ["xabcd", "abcd", "abc", ""]);

    // A run of deletions ends there too.
    let mut e = Editor::with_text("abcd")?;
    e.key(EditKey::Backspace, false);
    e.key(EditKey::Left, false);
    e.key(EditKey::Right, false);
    e.key(EditKey::Backspace, false);
    assert_eq!(back(&mut e), ["ab", "abc", "abcd"]);
    Ok(())
}

#[test]
fn a_run_of_backspaces_is_one_step_and_the_selection_comes_back() -> Result<()> {
    let mut e = Editor::with_text("one two three")?;
    for _ in 0..5 {
        e.key(EditKey::Backspace, false);
    }
    e.select(0..3, true);
    e.key(EditKey::Delete, false);
    // Delete goes on from there, and forward.
    e.key(EditKey::Delete, false);
    assert_eq!(e.text(), "two ");
    assert!(e.undo());
    assert_eq!(
        (e.text(), e.selected(), e.reversed()),
        ("one two ", 0..3, true)
    );
    assert!(e.undo());
    assert_eq!((e.text(), e.selected()), ("one two three", 13..13));
    // The draft itself was not written here.
    assert!(!e.undo());
    assert!(e.redo() && e.redo());
    assert_eq!((e.text(), e.selected()), ("two ", 0..0));
    Ok(())
}

/// A paste, a cut and a word that the keyboard corrects are one step each.
#[test]
fn a_paste_and_a_correction_are_steps_of_their_own() -> Result<()> {
    let mut e = Editor::default();
    typed(&mut e, "teh")?;
    e.replace(Some(0..3), "the")?;
    e.paste("b")?;
    e.paste("c")?;
    typed(&mut e, "d")?;
    assert_eq!(back(&mut e), ["thebcd", "thebc", "theb", "the", "teh", ""]);
    Ok(())
}

/// かんじ to 漢字: the marks in between never show again.
#[test]
fn a_composition_is_one_step() -> Result<()> {
    let mut e = Editor::with_text("a-b")?;
    e.select(1..2, false);
    for text in ["ｋ", "か", "かんじ", "漢字"] {
        e.mark(None, text, None)?;
        // The IME has the keys now.
        assert!(!e.undo() && !e.redo());
        assert_eq!(e.marked(), Some(1..1 + text.chars().count()));
    }
    e.replace(None, "漢字")?;
    e.mark(None, "で", None)?;
    e.unmark();
    typed(&mut e, "x")?;
    assert_eq!(e.text(), "a漢字でxb");
    assert_eq!(back(&mut e), ["a漢字でxb", "a漢字でb", "a漢字b", "a-b"]);
    assert_eq!(e.selected(), 1..2);
    Ok(())
}

/// The IME can also take text before its mark, and text can come beside it.
#[test]
fn a_composition_that_grows_is_still_one_step() -> Result<()> {
    let mut e = Editor::with_text("abcdef")?;
    e.mark(Some(3..4), "X", None)?;
    e.mark(Some(1..5), "YZ", None)?;
    e.replace(Some(0..0), "0")?;
    e.replace(None, "W")?;
    assert_eq!(e.text(), "0aWf");
    assert_eq!(back(&mut e), ["0aWf", "abcdef"]);
    assert!(e.redo());
    assert_eq!(e.text(), "0aWf");
    Ok(())
}

#[test]
fn a_composition_that_is_given_up_is_no_step() -> Result<()> {
    let mut e = Editor::default();
    typed(&mut e, "ab")?;
    e.mark(None, "ｋ", None)?;
    e.mark(None, "", None)?;
    assert!(e.undo());
    assert_eq!(e.text(), "", "one Undo was for nothing");
    Ok(())
}

/// Only so many steps, and only so much text, are kept.
#[test]
fn the_history_is_bounded() -> Result<()> {
    let mut e = Editor::default();
    for _ in 0..MAX_UNDO_STEPS + 20 {
        typed(&mut e, "a ")?;
    }
    let texts = back(&mut e);
    assert_eq!(texts.len(), MAX_UNDO_STEPS + 1);
    assert_eq!(e.text(), "a ".repeat(20));

    let long = |c: &str| c.repeat(MAX_TEXT_BYTES);
    let mut e = Editor::with_text(&long("a"))?;
    for c in ["b", "c"] {
        e.select_all();
        e.paste(&long(c))?;
    }
    assert!(e.undo());
    assert!(e.text() == long("b"));
    assert!(!e.undo(), "more text than the limit is kept");
    // A change that was refused is no step.
    e.select(0..0, false);
    assert!(e.replace(None, "x").is_err());
    assert!(e.redo());
    Ok(())
}

/// Whatever was typed, every step back and forward is the text of then.
#[test]
fn every_step_is_undone_and_redone_exactly() -> Result<()> {
    let mut seed = 7_u64;
    let mut next = |below: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        usize::try_from(seed >> 33).unwrap_or(0) % below
    };
    for _ in 0..300 {
        let mut e = Editor::with_text("日本 𝒳 e\u{301}nd")?;
        let start = e.text().to_owned();
        for _ in 0..30 {
            let (a, b) = (next(14), next(14));
            match next(8) {
                0 => e.select(a.min(b)..a.max(b), a > b),
                1 => e.key(EditKey::Backspace, false),
                2 => e.key(EditKey::RemoveWord, false),
                3 => e.mark((a % 2 == 0).then_some(a..b.max(a)), "か𝒳", None)?,
                4 => e.unmark(),
                5 => e.set_provisional("said 𝒳")?,
                6 => e.settle_provisional(),
                _ => e.replace((a % 3 == 0).then_some(a..b.max(a)), "é")?,
            }
        }
        e.unmark();
        let end = e.text().to_owned();
        let texts = back(&mut e);
        assert_eq!(texts.last(), Some(&start));
        for text in texts.iter().rev().skip(1) {
            assert!(e.redo());
            assert_eq!(e.text(), text);
        }
        assert_eq!(e.text(), end);
        assert!(!e.redo());
    }
    Ok(())
}

// The open sheet.

fn key() -> DraftKey {
    DraftKey {
        host: "mini".into(),
        target: "%1".into(),
    }
}

fn target() -> Target {
    Target {
        generation: 1,
        boot: "boot".into(),
        target: "%1".into(),
    }
}

fn insert(sheet: &mut Composer, text: &str) {
    for c in text.chars() {
        sheet.update(Msg::Insert {
            range: None,
            text: c.into(),
        });
    }
}

fn dictate(sheet: &mut Composer) -> Result<DictationId> {
    match sheet.update(Msg::DictateToggle).as_slice() {
        [Effect::StartDictation(id)] => Ok(*id),
        _ => Err(Error::Invalid("the effects")),
    }
}

/// Undo while the person speaks takes the words back and stops listening.
#[test]
fn a_dictation_is_one_step() -> Result<()> {
    let mut sheet = Desk::default().open(&key(), true)?;
    insert(&mut sheet, "Say:");
    let session = dictate(&mut sheet)?;
    for text in ["fix", "fix the", "fix the bug"] {
        let segment_end = false;
        sheet.update(Msg::DictatePartial {
            session,
            text: text.into(),
            segment_end,
        });
    }
    assert_eq!(sheet.view().text, "Say: fix the bug");
    assert_eq!(sheet.update(Msg::Undo), [Effect::CancelDictation(session)]);
    assert_eq!(sheet.view().text, "Say:");
    let late = Msg::DictateDone {
        session,
        text: "fix the bug".into(),
    };
    sheet.update(late);
    assert_eq!(sheet.view().text, "Say:");
    sheet.update(Msg::Redo);
    assert_eq!(sheet.view().text, "Say: fix the bug");
    Ok(())
}

/// What was sent is gone: the next message begins with nothing to undo, and
/// the sheet that sent it takes no Undo any more.
#[test]
fn undo_never_brings_back_a_sent_message() -> Result<()> {
    let mut desk = Desk::default();
    let mut sheet = desk.open(&key(), true)?;
    insert(&mut sheet, "ship it");
    sheet.update(Msg::Send);
    let id = desk.send(&mut sheet, target(), 0)?.id;
    sheet.update(Msg::Undo);
    assert_eq!(sheet.view().text, "ship it");
    assert!(matches!(desk.step(1, Some(&target())), Step::Paste(_)));
    desk.report(id, 2, Report::Pasted);
    assert_eq!(desk.step(500, Some(&target())), Step::Return);
    assert!(matches!(desk.step(501, Some(&target())), Step::Finish(_)));
    let mut next = desk.open(&key(), true)?;
    next.update(Msg::Undo);
    next.update(Msg::Redo);
    assert_eq!(next.view().text, "");
    // Neither does a draft that is opened again go back before it.
    insert(&mut next, "one two");
    next.update(Msg::Close);
    desk.keep(&next)?;
    let mut again = desk.open(&key(), true)?;
    again.update(Msg::Undo);
    assert_eq!(again.view().text, "one two");
    Ok(())
}

/// A message that perhaps arrived was deleted, and Undo brings it back: it
/// still says so, and Send still asks for Send again.
#[test]
fn a_message_that_may_be_sent_comes_back_as_one() -> Result<()> {
    let mut desk = Desk::default();
    let mut sheet = desk.open(&key(), true)?;
    insert(&mut sheet, "ship it");
    sheet.update(Msg::Send);
    let id = desk.send(&mut sheet, target(), 0)?.id;
    assert!(matches!(desk.step(1, Some(&target())), Step::Paste(_)));
    desk.report(id, 2, Report::Failed(SendFailure::MaybeSent));
    let failed = desk.step(3, Some(&target()));
    assert_eq!(failed, Step::Restore(SendFailure::MaybeSent));
    let mut sheet = desk.open(&key(), true)?;
    let maybe = |sheet: &Composer| (sheet.view().failure.is_some(), sheet.view().send_again);
    assert_eq!(maybe(&sheet), (true, true));
    sheet.update(Msg::SelectAll);
    sheet.update(Msg::Key {
        key: EditKey::Backspace,
        extend: false,
    });
    assert_eq!(maybe(&sheet), (false, false));
    insert(&mut sheet, "new");
    sheet.update(Msg::Undo);
    assert_eq!((sheet.view().text, maybe(&sheet)), ("", (false, false)));
    sheet.update(Msg::Undo);
    assert_eq!(
        (sheet.view().text, maybe(&sheet)),
        ("ship it", (true, true))
    );
    // Forward again, the new message is a new one.
    sheet.update(Msg::Redo);
    sheet.update(Msg::Redo);
    assert_eq!((sheet.view().text, maybe(&sheet)), ("new", (false, false)));
    // And one that goes on from the old one is the old one.
    sheet.update(Msg::Undo);
    sheet.update(Msg::Undo);
    insert(&mut sheet, "!");
    assert_eq!(maybe(&sheet), (true, true));
    sheet.update(Msg::Redo);
    assert_eq!(maybe(&sheet), (true, true));
    // So much was written since that Undo does not reach the old one.
    sheet.update(Msg::SelectAll);
    sheet.update(Msg::Key {
        key: EditKey::Backspace,
        extend: false,
    });
    insert(&mut sheet, &"a ".repeat(MAX_UNDO_STEPS + 20));
    for _ in 0..MAX_UNDO_STEPS + 20 {
        sheet.update(Msg::Undo);
    }
    assert!(sheet.view().text.starts_with("a "));
    assert_eq!(maybe(&sheet), (false, false));
    Ok(())
}

/// The old message is deleted, and the new one is a photo: it was never sent,
/// whatever Undo and Redo find to do.
#[test]
fn a_photo_after_the_old_message_is_a_new_one() -> Result<()> {
    let mut desk = Desk::default();
    let mut sheet = desk.open(&key(), true)?;
    insert(&mut sheet, "ship it");
    sheet.update(Msg::Send);
    let id = desk.send(&mut sheet, target(), 0)?.id;
    assert!(matches!(desk.step(1, Some(&target())), Step::Paste(_)));
    desk.report(id, 2, Report::Failed(SendFailure::MaybeSent));
    desk.step(3, Some(&target()));
    let mut sheet = desk.open(&key(), true)?;
    sheet.update(Msg::SelectAll);
    sheet.update(Msg::Key {
        key: EditKey::Backspace,
        extend: false,
    });
    sheet.update(Msg::AttachLoading(AttachmentId(9), "a.png".into()));
    sheet.update(Msg::Redo);
    assert_eq!(sheet.view().failure, None);
    sheet.update(Msg::Undo);
    assert_eq!(sheet.view().text, "ship it");
    assert!(sheet.view().failure.is_some());
    Ok(())
}

/// Undo is for the text: a photo that was removed stays removed.
#[test]
fn undo_leaves_the_photos() -> Result<()> {
    let mut sheet = Desk::default().open(&key(), true)?;
    insert(&mut sheet, "look");
    sheet.update(Msg::AttachLoading(AttachmentId(9), "a.png".into()));
    sheet.update(Msg::Undo);
    assert_eq!((sheet.view().text, sheet.view().photos.len()), ("", 1));
    sheet.update(Msg::Remove(AttachmentId(9)));
    sheet.update(Msg::Redo);
    assert_eq!((sheet.view().text, sheet.view().photos.len()), ("look", 0));
    Ok(())
}
