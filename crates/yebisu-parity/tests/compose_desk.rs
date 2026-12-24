//! Drafts and sending together: a draft outlives every failure.
use yebisu_parity::{
    Error, Result,
    compose::{
        AttachFailure, AttachmentId, AttachmentState, Composer, Desk, DraftKey, Effect,
        MAX_ALL_IMAGE_BYTES, MAX_DRAFTS, MAX_IMAGE_BYTES, Msg, Phase, Report, ReturnMemory,
        SendFailure, Sent, Step, Target,
    },
};

fn key(target: &str) -> DraftKey {
    DraftKey {
        host: "mini".into(),
        target: target.into(),
    }
}

fn front(target: &str) -> Target {
    Target {
        generation: 1,
        boot: "b".into(),
        target: target.into(),
    }
}

fn write(sheet: &mut Composer, text: &str) {
    sheet.update(Msg::Insert {
        range: None,
        text: text.into(),
    });
}

/// Opens the sheet of `%1`, writes `text` and taps Send.
fn send(desk: &mut Desk, text: &str) -> Result<Composer> {
    let mut sheet = desk.open(&key("%1"), true)?;
    write(&mut sheet, text);
    assert_eq!(sheet.update(Msg::Send), [Effect::Send]);
    desk.send(&mut sheet, front("%1"), 0)?;
    Ok(sheet)
}

#[test]
fn a_closed_sheet_opens_again_as_it_was() -> Result<()> {
    let mut desk = Desk::default();
    let mut sheet = desk.open(&key("%1"), true)?;
    write(&mut sheet, "half a thought");
    sheet.update(Msg::SetReturn(false));
    sheet.update(Msg::Close);
    desk.keep(&sheet)?;
    let mut other = desk.open(&key("%2"), true)?;
    assert_eq!(other.view().text, "");
    write(&mut other, "second");
    other.update(Msg::Close);
    desk.keep(&other)?;
    let again = desk.open(&key("%1"), true)?;
    assert_eq!(again.view().text, "half a thought");
    assert_eq!(again.view().selected, 14..14);
    assert!(!again.view().press_return);
    let targets: Vec<_> = desk
        .drafts()
        .iter()
        .map(|(key, _)| key.target.clone())
        .collect();
    assert_eq!(targets, ["%2", "%1"]);
    // An empty sheet leaves no draft.
    let mut other = desk.open(&key("%2"), true)?;
    other.update(Msg::Discard);
    desk.keep(&other)?;
    assert_eq!(desk.drafts().len(), 1);
    Ok(())
}

#[test]
fn only_a_confirmed_send_drops_the_draft() -> Result<()> {
    let mut desk = Desk::default();
    let mut sheet = send(&mut desk, "ls")?;
    let here = front("%1");
    let Some((id, _, Phase::Waiting)) = desk.sending() else {
        return Err(Error::Missing("the message"));
    };
    // The same sheet cannot send again, and cannot bring the draft back.
    assert_eq!(
        desk.send(&mut sheet, front("%1"), 1).err(),
        Some(Error::AlreadySent)
    );
    assert_eq!(desk.keep(&sheet), Err(Error::AlreadySent));
    assert_eq!(desk.step(1, Some(&here)), Step::Paste("ls".into()));
    assert_eq!(desk.drafts().len(), 1);
    assert!(desk.report(id, 2, Report::Pasted));
    assert_eq!(desk.step(100, Some(&here)), Step::Return);
    assert_eq!(desk.drafts().len(), 1);
    assert_eq!(desk.step(133, Some(&here)), Step::Finish(Sent::WithReturn));
    assert_eq!(desk.drafts().len(), 0);
    assert_eq!(desk.step(166, Some(&here)), Step::Wait);
    assert!(desk.sending().is_none());
    assert!(!desk.report(id, 170, Report::Pasted));
    assert_eq!(
        desk.send(&mut sheet, front("%1"), 200).err(),
        Some(Error::AlreadySent)
    );
    assert_eq!(desk.keep(&sheet), Err(Error::AlreadySent));
    Ok(())
}

#[test]
fn the_draft_survives_every_failure() -> Result<()> {
    for failure in [
        SendFailure::NoTerminal,
        SendFailure::TargetChanged,
        SendFailure::Upload,
        SendFailure::BadAnswer,
        SendFailure::TimedOut,
        SendFailure::Refused,
        SendFailure::Disconnected,
        SendFailure::Cancelled,
        SendFailure::MaybeSent,
    ] {
        let mut desk = Desk::default();
        send(&mut desk, "長い 下書き\n/x")?;
        let here = front("%1");
        desk.step(1, Some(&here));
        let id = desk
            .sending()
            .map(|(id, _, _)| id)
            .ok_or(Error::Missing("id"))?;
        assert!(desk.report(id, 2, Report::Failed(failure)));
        assert_eq!(desk.step(3, Some(&here)), Step::Restore(failure));
        let sheet = desk.open(&key("%1"), true)?;
        assert_eq!(sheet.view().text, "長い 下書き\n/x");
        assert_eq!(sheet.view().failure, Some(failure));
        assert!(!failure.to_string().is_empty());
        assert_eq!(sheet.view().send_again, failure == SendFailure::MaybeSent);
        // Nothing goes out again without the person.
        assert_eq!(desk.step(9_999, Some(&here)), Step::Wait);
    }
    Ok(())
}

#[test]
fn a_message_that_may_be_sent_needs_a_second_answer() -> Result<()> {
    let mut desk = Desk::default();
    send(&mut desk, "deploy")?;
    let here = front("%1");
    desk.step(1, Some(&here));
    let id = desk
        .sending()
        .map(|(id, _, _)| id)
        .ok_or(Error::Missing("id"))?;
    desk.report(id, 2, Report::Failed(SendFailure::MaybeSent));
    desk.step(3, Some(&here));
    let mut sheet = desk.open(&key("%1"), true)?;
    assert_eq!(sheet.update(Msg::Send), []);
    assert_eq!(sheet.can_send(), Err(Error::AlreadySent));
    sheet.update(Msg::Close);
    desk.keep(&sheet)?;
    let mut sheet = desk.open(&key("%1"), true)?;
    assert_eq!(sheet.update(Msg::Send), []);
    assert_eq!(sheet.update(Msg::SendAgain), [Effect::Send]);
    // A new message after the old one was deleted needs no question.
    let mut sheet = desk.open(&key("%1"), true)?;
    sheet.update(Msg::SelectAll);
    write(&mut sheet, "");
    write(&mut sheet, "other");
    assert_eq!(sheet.update(Msg::Send), [Effect::Send]);
    Ok(())
}

#[test]
fn one_message_goes_at_a_time() -> Result<()> {
    let mut desk = Desk::default();
    send(&mut desk, "first")?;
    assert_eq!(
        desk.open(&key("%1"), true).err(),
        Some(Error::NotReady("the last message"))
    );
    assert_eq!(
        desk.discard(&key("%1")),
        Err(Error::NotReady("the last message"))
    );
    let mut sheet = desk.open(&key("%2"), true)?;
    write(&mut sheet, "second");
    sheet.update(Msg::Send);
    assert_eq!(
        desk.send(&mut sheet, front("%2"), 1).err(),
        Some(Error::NotReady("the last message"))
    );
    // The sheet is open again, with its text and the reason.
    assert_eq!(sheet.view().text, "second");
    assert!(sheet.view().can_send && sheet.view().notice.is_some());
    desk.cancel();
    assert_eq!(desk.step(2, None), Step::Restore(SendFailure::Cancelled));
    assert_eq!(sheet.update(Msg::Send), [Effect::Send]);
    let going = desk.send(&mut sheet, front("%2"), 3)?;
    assert_eq!(going.template.render(&[])?, "second");
    Ok(())
}

#[test]
fn a_sheet_sends_only_to_its_own_pane_and_only_after_send() -> Result<()> {
    let mut desk = Desk::default();
    let mut sheet = desk.open(&key("%1"), true)?;
    write(&mut sheet, "x");
    assert_eq!(
        desk.send(&mut sheet, front("%1"), 0).err(),
        Some(Error::NotReady("the message"))
    );
    sheet.update(Msg::Send);
    assert_eq!(
        desk.send(&mut sheet, front("%2"), 0).err(),
        Some(Error::Invalid("the pane"))
    );
    assert!(sheet.view().can_send);
    assert!(front("%1").same_pane(&Target {
        generation: 2,
        ..front("%1")
    }));
    assert!(!front("%1").same_pane(&front("%2")));
    Ok(())
}

#[test]
fn the_message_says_what_goes_and_if_the_ime_was_open() -> Result<()> {
    let mut desk = Desk::default();
    let mut sheet = desk.open(&key("%1"), true)?;
    let (a, b) = (desk.new_photo(), desk.new_photo());
    assert_ne!(a, b);
    for id in [a, b] {
        sheet.update(Msg::AttachLoading(id, "p".into()));
        sheet.update(Msg::AttachReady {
            id,
            bytes: 5,
            width: 1,
            height: 1,
        });
    }
    sheet.update(Msg::Remove(a));
    sheet.update(Msg::Mark {
        range: None,
        text: "見て".into(),
        selected: None,
    });
    sheet.update(Msg::Send);
    let going = desk.send(&mut sheet, front("%1"), 0)?;
    assert_eq!(going.photos, [b]);
    assert!(going.composed && going.press_return);
    assert_eq!(going.template.render(&["/p.png".into()])?, "見て /p.png");
    assert_eq!(desk.step(0, Some(&front("%1"))), Step::Upload);
    assert!(desk.uses(b) && !desk.uses(a));
    Ok(())
}

#[test]
fn a_photo_that_loads_after_close_reaches_its_draft() -> Result<()> {
    let mut desk = Desk::default();
    let mut sheet = desk.open(&key("%1"), true)?;
    let (good, bad) = (desk.new_photo(), desk.new_photo());
    sheet.update(Msg::AttachLoading(good, "a".into()));
    sheet.update(Msg::AttachLoading(bad, "b".into()));
    sheet.update(Msg::Close);
    desk.keep(&sheet)?;
    assert!(desk.photo_ready(good, 9, 3, 4));
    assert!(desk.photo_failed(bad, AttachFailure::Unsupported));
    assert!(!desk.photo_ready(AttachmentId(999), 9, 3, 4));
    let sheet = desk.open(&key("%1"), true)?;
    assert_eq!(
        sheet.view().photos[0].state,
        AttachmentState::Ready {
            bytes: 9,
            width: 3,
            height: 4
        }
    );
    assert_eq!(
        sheet.view().photos[1].state,
        AttachmentState::Failed(AttachFailure::Unsupported)
    );
    Ok(())
}

#[test]
fn a_full_desk_refuses_a_new_draft_and_drops_none() -> Result<()> {
    let mut desk = Desk::default();
    for n in 0..MAX_DRAFTS {
        let mut sheet = desk.open(&key(&format!("%{n}")), false)?;
        write(&mut sheet, "text");
        sheet.update(Msg::Close);
        desk.keep(&sheet)?;
    }
    assert_eq!(
        desk.open(&key("%new"), false).err(),
        Some(Error::Full("the draft list"))
    );
    assert_eq!(desk.open(&key("%0"), false)?.view().text, "text");
    desk.discard(&key("%3"))?;
    assert!(desk.open(&key("%new"), false).is_ok());
    assert_eq!(desk.drafts().len(), MAX_DRAFTS - 1);
    assert!(matches!(
        desk.open(&key(&"x".repeat(5_000)), false),
        Err(Error::TooLarge { .. })
    ));
    Ok(())
}

#[test]
fn photos_of_all_drafts_share_one_memory_limit() -> Result<()> {
    let mut desk = Desk::default();
    let photos = MAX_ALL_IMAGE_BYTES / MAX_IMAGE_BYTES;
    let mut last = AttachmentState::Loading;
    for n in 0..=photos {
        let id = desk.new_photo();
        let mut sheet = desk.open(&key(&format!("%{n}")), false)?;
        sheet.update(Msg::AttachLoading(id, "p".into()));
        sheet.update(Msg::AttachReady {
            id,
            bytes: MAX_IMAGE_BYTES,
            width: 10,
            height: 10,
        });
        last = sheet.view().photos[0].state;
        if n < photos {
            assert!(matches!(last, AttachmentState::Ready { .. }), "{n}");
        }
        sheet.update(Msg::Close);
        desk.keep(&sheet)?;
    }
    assert_eq!(last, AttachmentState::Failed(AttachFailure::NoRoom));
    // A draft's own photos do not count twice when it opens again.
    let id = desk.new_photo();
    let mut sheet = desk.open(&key("%0"), false)?;
    let old = sheet.view().photos[0].id;
    sheet.update(Msg::Remove(old));
    sheet.update(Msg::AttachLoading(id, "p".into()));
    sheet.update(Msg::AttachReady {
        id,
        bytes: MAX_IMAGE_BYTES,
        width: 10,
        height: 10,
    });
    assert_eq!(sheet.view().photos[0].bytes(), MAX_IMAGE_BYTES);
    Ok(())
}

#[test]
fn return_starts_on_for_an_agent_and_remembers_each_kind() -> Result<()> {
    let mut desk = Desk::default();
    assert!(desk.open(&key("%1"), true)?.view().press_return);
    assert!(!desk.open(&key("%2"), false)?.view().press_return);
    let mut sheet = desk.open(&key("%1"), true)?;
    sheet.update(Msg::SetReturn(false));
    write(&mut sheet, "x");
    sheet.update(Msg::Send);
    desk.send(&mut sheet, front("%1"), 0)?;
    assert!(!desk.open(&key("%3"), true)?.view().press_return);
    // A choice made for agents never presses Return in a shell.
    let mut sheet = desk.open(&key("%3"), true)?;
    sheet.update(Msg::SetReturn(true));
    sheet.update(Msg::Close);
    desk.keep(&sheet)?;
    assert!(!desk.open(&key("%4"), false)?.view().press_return);
    let kept = ReturnMemory {
        agent: Some(true),
        shell: None,
    };
    assert_eq!(desk.returns(), kept);
    let mut next = Desk::new(ReturnMemory {
        agent: None,
        shell: Some(true),
    });
    assert!(next.open(&key("%1"), false)?.view().press_return);
    Ok(())
}
