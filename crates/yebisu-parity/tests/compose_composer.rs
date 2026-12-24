//! The sheet's reducer: photos, dictation, Send, Close and Discard.
use yebisu_parity::{
    Error, Result,
    compose::{
        AttachFailure, AttachmentId, AttachmentState, Composer, Desk, DictateFailure, Dictating,
        DictationId, DraftKey, EditKey, Effect, MAX_IMAGE_BYTES, MAX_TEXT_BYTES, Msg, Notice,
    },
};

fn key() -> DraftKey {
    DraftKey {
        host: "mini".into(),
        target: "%1".into(),
    }
}

fn open() -> Result<Composer> {
    Desk::default().open(&key(), true)
}

fn insert(text: &str) -> Msg {
    Msg::Insert {
        range: None,
        text: text.into(),
    }
}

fn mark(text: &str) -> Msg {
    Msg::Mark {
        range: None,
        text: text.into(),
        selected: None,
    }
}

fn loading(id: u64, name: &str) -> Msg {
    Msg::AttachLoading(AttachmentId(id), name.into())
}

fn ready(id: u64, bytes: usize) -> Msg {
    Msg::AttachReady {
        id: AttachmentId(id),
        bytes,
        width: 100,
        height: 50,
    }
}

fn start(sheet: &mut Composer) -> Result<DictationId> {
    match sheet.update(Msg::DictateToggle).as_slice() {
        [Effect::StartDictation(id)] => Ok(*id),
        _ => Err(Error::Invalid("the effects")),
    }
}

fn heard(session: DictationId, text: &str) -> Msg {
    Msg::DictatePartial {
        session,
        text: text.into(),
        segment_end: false,
    }
}

#[test]
fn an_empty_sheet_cannot_send() -> Result<()> {
    let mut sheet = open()?;
    assert_eq!(sheet.can_send(), Err(Error::Missing("a message")));
    assert_eq!(sheet.update(insert(" \n　")), []);
    assert_eq!(sheet.update(Msg::Send), []);
    let view = sheet.view();
    assert!(!view.can_send && !view.send_again);
    assert_eq!(
        view.notice,
        Some(&Notice::Refused(Error::Missing("a message")))
    );
    sheet.update(insert("x"));
    assert!(sheet.view().can_send);
    assert_eq!(sheet.view().notice, None);
    Ok(())
}

#[test]
fn two_taps_on_send_send_once() -> Result<()> {
    let mut sheet = open()?;
    sheet.update(insert("/compact"));
    assert_eq!(sheet.update(Msg::Send), [Effect::Send]);
    assert_eq!(sheet.update(Msg::Send), []);
    assert_eq!(sheet.update(Msg::SendAgain), []);
    assert_eq!(sheet.can_send(), Err(Error::AlreadySent));
    // The IME commits late: nothing is added to the message.
    assert_eq!(sheet.update(insert("late")), []);
    assert_eq!(sheet.update(Msg::Discard), []);
    assert_eq!(sheet.draft().text, "/compact");
    Ok(())
}

#[test]
fn photos_load_show_and_leave() -> Result<()> {
    let mut sheet = open()?;
    assert_eq!(
        sheet.update(Msg::PickPhotos),
        [Effect::PresentPhotos {
            screenshots: false,
            limit: 1
        }]
    );
    sheet.update(loading(1, "IMG_1.HEIC"));
    assert_eq!(
        sheet.update(Msg::PickPhotos),
        [Effect::PresentPhotos {
            screenshots: false,
            limit: 7
        }]
    );
    sheet.update(loading(2, "a\n\u{202e}b\u{1b}"));
    assert_eq!(sheet.can_send(), Err(Error::NotReady("a photo")));
    sheet.update(ready(1, 2_000));
    sheet.update(Msg::AttachFailed(
        AttachmentId(2),
        AttachFailure::Unreadable,
    ));
    assert_eq!(sheet.can_send(), Err(Error::Invalid("a photo")));
    assert_eq!(sheet.view().photos[1].name, "a b");
    sheet.update(Msg::Remove(AttachmentId(2)));
    assert_eq!(sheet.can_send(), Ok(()));
    assert_eq!(
        sheet.view().photos[0].state,
        AttachmentState::Ready {
            bytes: 2_000,
            width: 100,
            height: 50
        }
    );
    assert_eq!(
        sheet.update(Msg::PickScreenshot),
        [Effect::PresentPhotos {
            screenshots: true,
            limit: 1
        }]
    );
    assert!(sheet.uses(AttachmentId(1)) && !sheet.uses(AttachmentId(2)));
    // A second answer for one photo changes nothing.
    sheet.update(ready(1, 3_000));
    sheet.update(Msg::AttachFailed(
        AttachmentId(1),
        AttachFailure::Unreadable,
    ));
    assert_eq!(sheet.view().photos[0].bytes(), 2_000);
    // The bytes of a photo that was removed come late.
    sheet.update(ready(2, 10));
    assert_eq!(sheet.view().photos.len(), 1);
    Ok(())
}

#[test]
fn photos_are_bounded_in_number_size_and_name() -> Result<()> {
    let mut sheet = open()?;
    for id in 0..9 {
        sheet.update(loading(id, &"長".repeat(100_000)));
    }
    assert_eq!(sheet.view().photos.len(), 8);
    assert!(sheet.view().photos[0].name.len() <= 256);
    assert_eq!(
        sheet.view().notice,
        Some(&Notice::Refused(Error::Full("the photo list")))
    );
    assert_eq!(sheet.update(Msg::PickPhotos), []);
    let failed = |sheet: &Composer, at: usize| sheet.view().photos[at].state;
    sheet.update(ready(0, MAX_IMAGE_BYTES + 1));
    assert_eq!(
        failed(&sheet, 0),
        AttachmentState::Failed(AttachFailure::TooLarge)
    );
    sheet.update(ready(1, 0));
    assert_eq!(
        failed(&sheet, 1),
        AttachmentState::Failed(AttachFailure::Unreadable)
    );
    sheet.update(Msg::AttachReady {
        id: AttachmentId(2),
        bytes: 10,
        width: u32::MAX,
        height: u32::MAX,
    });
    assert_eq!(
        failed(&sheet, 2),
        AttachmentState::Failed(AttachFailure::TooLarge)
    );
    // One id names one photo.
    sheet.update(Msg::Remove(AttachmentId(0)));
    sheet.update(loading(1, "again"));
    assert_eq!(
        sheet.view().notice,
        Some(&Notice::Refused(Error::Invalid("the photo")))
    );
    assert_eq!(sheet.view().photos.len(), 7);
    Ok(())
}

#[test]
fn dictated_words_show_at_once_and_settle_when_done() -> Result<()> {
    let mut sheet = open()?;
    sheet.update(insert("Please"));
    let session = start(&mut sheet)?;
    assert_eq!(sheet.view().dictating, Dictating::Listening(session));
    sheet.update(heard(session, "fix"));
    sheet.update(heard(session, "fix this"));
    assert_eq!(sheet.view().text, "Please fix this");
    assert_eq!(sheet.view().provisional, Some(6..15));
    sheet.update(Msg::DictatePartial {
        session,
        text: "Fix this.".into(),
        segment_end: true,
    });
    sheet.update(heard(session, "Thank"));
    assert_eq!(
        sheet.update(Msg::DictateToggle),
        [Effect::StopDictation(session)]
    );
    assert_eq!(sheet.view().dictating, Dictating::Finishing(session));
    sheet.update(Msg::DictateDone {
        session,
        text: "Thank you.".into(),
    });
    assert_eq!(sheet.view().text, "Please Fix this. Thank you.");
    assert_eq!(
        (sheet.view().provisional, sheet.view().dictating),
        (None, Dictating::Off)
    );
    // The next dictation starts from nothing.
    let next = start(&mut sheet)?;
    sheet.update(heard(next, "Bye"));
    assert_eq!(sheet.view().text, "Please Fix this. Thank you. Bye");
    Ok(())
}

#[test]
fn typing_during_dictation_keeps_both_and_stops_the_microphone() -> Result<()> {
    for typed in [insert("!"), mark("か"), Msg::Paste("P".into())] {
        let mut sheet = open()?;
        let session = start(&mut sheet)?;
        sheet.update(heard(session, "hello"));
        assert_eq!(sheet.update(typed), [Effect::CancelDictation(session)]);
        let text = sheet.view().text.to_owned();
        assert!(text.starts_with("hello") && text.len() > 5, "{text}");
        // Results that come late change nothing.
        sheet.update(heard(session, "hello world"));
        sheet.update(Msg::DictateDone {
            session,
            text: "hello world".into(),
        });
        assert_eq!(sheet.view().text, text);
    }
    Ok(())
}

#[test]
fn an_empty_ime_call_or_a_caret_move_does_not_stop_dictation() -> Result<()> {
    let mut sheet = open()?;
    let session = start(&mut sheet)?;
    sheet.update(heard(session, "hello"));
    assert_eq!(sheet.update(mark("")), []);
    assert_eq!(sheet.update(insert("")), []);
    assert_eq!(
        sheet.update(Msg::Key {
            key: EditKey::Left,
            extend: false
        }),
        []
    );
    sheet.update(heard(session, "hello world"));
    assert_eq!(sheet.view().text, "hello world");
    assert_eq!(
        sheet.update(Msg::Key {
            key: EditKey::Backspace,
            extend: false
        }),
        [Effect::CancelDictation(session)]
    );
    assert_eq!(sheet.view().text, "helo world");
    Ok(())
}

#[test]
fn dictation_starts_after_the_composed_text() -> Result<()> {
    let mut sheet = open()?;
    sheet.update(Msg::Mark {
        range: None,
        text: "今日は天気".into(),
        selected: Some(0..3),
    });
    let session = start(&mut sheet)?;
    assert_eq!(sheet.view().marked, None);
    sheet.update(heard(session, "です"));
    assert_eq!(sheet.view().text, "今日は天気です");
    Ok(())
}

#[test]
fn a_failed_or_stopped_dictation_keeps_the_words() -> Result<()> {
    let mut sheet = open()?;
    let first = start(&mut sheet)?;
    sheet.update(heard(first, "one"));
    sheet.update(Msg::DictateFailed {
        session: first,
        failure: DictateFailure::Interrupted,
    });
    assert_eq!(sheet.view().text, "one");
    assert_eq!(
        sheet.view().notice,
        Some(&Notice::Dictation(DictateFailure::Interrupted))
    );
    let second = start(&mut sheet)?;
    assert_ne!(first, second);
    sheet.update(Msg::DictatePartial {
        session: first,
        text: "old".into(),
        segment_end: true,
    });
    sheet.update(heard(second, "two"));
    assert_eq!(
        sheet.update(Msg::DictateStop),
        [Effect::CancelDictation(second)]
    );
    assert_eq!(sheet.update(Msg::DictateStop), []);
    assert_eq!(sheet.view().text, "one two");
    // A recognizer that never answers cannot hold the button.
    let third = start(&mut sheet)?;
    sheet.update(Msg::DictateToggle);
    assert_eq!(
        sheet.update(Msg::DictateToggle),
        [Effect::CancelDictation(third)]
    );
    Ok(())
}

#[test]
fn send_takes_marked_and_dictated_text() -> Result<()> {
    let mut sheet = open()?;
    let session = start(&mut sheet)?;
    sheet.update(heard(session, "hello"));
    assert_eq!(
        sheet.update(Msg::Send),
        [Effect::CancelDictation(session), Effect::Send]
    );
    assert_eq!(sheet.draft().text, "hello");
    let mut sheet = open()?;
    sheet.update(insert("直して"));
    sheet.update(mark("ください"));
    assert_eq!(sheet.update(Msg::Send), [Effect::Send]);
    assert_eq!(sheet.draft().text, "直してください");
    Ok(())
}

#[test]
fn a_refused_send_does_not_stop_the_microphone() -> Result<()> {
    let mut sheet = open()?;
    let session = start(&mut sheet)?;
    assert_eq!(sheet.update(Msg::Send), []);
    assert_eq!(sheet.view().dictating, Dictating::Listening(session));
    Ok(())
}

#[test]
fn too_much_text_is_refused_and_the_draft_stays() -> Result<()> {
    let mut sheet = open()?;
    sheet.update(insert("keep"));
    let session = start(&mut sheet)?;
    sheet.update(Msg::Paste("x".repeat(MAX_TEXT_BYTES)));
    assert_eq!(sheet.view().text, "keep");
    assert_eq!(
        sheet.view().notice,
        Some(&Notice::Refused(Error::TooLarge {
            what: "the text",
            limit: MAX_TEXT_BYTES
        }))
    );
    sheet.update(heard(session, "this"));
    assert_eq!(
        sheet.update(heard(session, &"y".repeat(MAX_TEXT_BYTES))),
        [Effect::CancelDictation(session)]
    );
    assert_eq!(sheet.view().text, "keep this");
    Ok(())
}

#[test]
fn close_keeps_everything_and_discard_keeps_nothing() -> Result<()> {
    let mut sheet = open()?;
    sheet.update(insert("half"));
    sheet.update(loading(1, "a.png"));
    let session = start(&mut sheet)?;
    sheet.update(heard(session, "done"));
    assert_eq!(
        sheet.update(Msg::Close),
        [Effect::CancelDictation(session), Effect::Close]
    );
    assert_eq!(sheet.draft().text, "half done");
    assert_eq!(sheet.draft().attachments.len(), 1);
    assert_eq!(sheet.update(Msg::Close), []);
    let mut sheet = open()?;
    sheet.update(insert("half"));
    sheet.update(loading(1, "a.png"));
    assert_eq!(sheet.update(Msg::Discard), [Effect::Close]);
    assert!(sheet.draft().is_empty());
    Ok(())
}

#[test]
fn notices_are_plain_sentences() {
    for notice in [
        Notice::Refused(Error::NotReady("a photo")),
        Notice::Dictation(DictateFailure::Denied),
    ] {
        assert!(!notice.to_string().is_empty());
    }
    assert_eq!(
        Notice::Refused(Error::NotReady("a photo")).to_string(),
        "a photo is not ready"
    );
}

#[test]
fn an_empty_clipboard_or_a_control_key_deletes_nothing() -> Result<()> {
    for msg in [
        Msg::Paste(String::new()),
        Msg::Paste("\u{1b}\u{0}".into()),
        insert("\u{3}"),
        mark("\u{1b}"),
    ] {
        let mut sheet = open()?;
        sheet.update(insert("a long prompt"));
        let session = start(&mut sheet)?;
        sheet.update(heard(session, "and more"));
        sheet.update(Msg::SelectAll);
        assert_eq!(sheet.update(msg.clone()), [], "{msg:?}");
        assert_eq!(sheet.view().text, "a long prompt and more", "{msg:?}");
        assert_eq!(sheet.view().selected, 0..22, "{msg:?}");
        assert_eq!(sheet.view().dictating, Dictating::Listening(session));
    }
    Ok(())
}

#[test]
fn the_last_result_never_repeats_a_segment_that_ended() -> Result<()> {
    // The worker had only the last partial to end with.
    for (last, text) in [
        ("Fix this bug.", "Fix this bug."),
        ("fix this bug", "fix this bug"),
        ("\u{7}", "Fix this bug."),
        ("Then test", "Fix this bug. Then test"),
    ] {
        let mut sheet = open()?;
        let session = start(&mut sheet)?;
        sheet.update(Msg::DictatePartial {
            session,
            text: "Fix this bug.".into(),
            segment_end: true,
        });
        sheet.update(Msg::DictateDone {
            session,
            text: last.into(),
        });
        assert_eq!(sheet.view().text, text, "{last:?}");
        assert_eq!(sheet.view().dictating, Dictating::Off);
    }
    Ok(())
}

#[test]
fn a_reason_goes_away_when_it_is_no_longer_true() -> Result<()> {
    let mut sheet = open()?;
    sheet.update(insert("look"));
    sheet.update(loading(1, "a.png"));
    sheet.update(Msg::Send);
    let waits = Notice::Refused(Error::NotReady("a photo"));
    assert_eq!(sheet.view().notice, Some(&waits));
    sheet.update(ready(1, 10));
    assert_eq!((sheet.view().can_send, sheet.view().notice), (true, None));

    let mut sheet = open()?;
    let session = start(&mut sheet)?;
    sheet.update(Msg::Send);
    assert!(sheet.view().notice.is_some());
    sheet.update(heard(session, "hello"));
    assert_eq!((sheet.view().can_send, sheet.view().notice), (true, None));
    Ok(())
}

#[test]
fn a_late_result_does_not_hide_what_the_person_has_to_read() -> Result<()> {
    let mut sheet = open()?;
    sheet.update(loading(1, "a.png"));
    let old = start(&mut sheet)?;
    sheet.update(Msg::DictateStop);
    sheet.update(Msg::Paste("x".repeat(MAX_TEXT_BYTES + 1)));
    assert!(sheet.view().notice.is_some());
    for late in [
        Msg::AttachFailed(AttachmentId(1), AttachFailure::Unreadable),
        Msg::DictateFailed {
            session: old,
            failure: DictateFailure::Failed,
        },
        ready(1, 10),
        heard(old, "x"),
    ] {
        sheet.update(late.clone());
        assert!(
            matches!(
                sheet.view().notice,
                Some(Notice::Refused(Error::TooLarge { .. }))
            ),
            "{late:?}"
        );
    }
    Ok(())
}

#[test]
fn the_bytes_of_a_photo_that_cannot_go_are_free() -> Result<()> {
    let mut sheet = open()?;
    sheet.update(loading(1, "a.png"));
    assert!(sheet.uses(AttachmentId(1)));
    sheet.update(ready(1, MAX_IMAGE_BYTES + 1));
    assert_eq!(sheet.view().photos.len(), 1);
    assert!(!sheet.uses(AttachmentId(1)));
    Ok(())
}

#[test]
fn a_last_result_that_is_too_long_still_ends_the_dictation() -> Result<()> {
    let mut sheet = open()?;
    let session = start(&mut sheet)?;
    sheet.update(heard(session, "keep"));
    assert_eq!(
        sheet.update(Msg::DictateDone {
            session,
            text: "y".repeat(MAX_TEXT_BYTES),
        }),
        []
    );
    let view = sheet.view();
    assert_eq!((view.text, view.dictating), ("keep", Dictating::Off));
    assert_eq!(view.provisional, None);
    assert!(view.notice.is_some());
    Ok(())
}
