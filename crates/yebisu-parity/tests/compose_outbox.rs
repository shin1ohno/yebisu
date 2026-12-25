//! One message on its way: each step once, and an honest end.
use yebisu_parity::{
    Result,
    compose::{
        CANCEL_WAIT_MS, Outbox, PASTE_WAIT_MS, Phase, RETURN_DELAY_MS, Report, SendFailure, SendId,
        Sent, Step, TARGET_WAIT_MS, Target, Template, upload_limit_ms,
    },
};

const ID: SendId = SendId(7);

fn target() -> Target {
    Target {
        generation: 3,
        boot: "boot-a".into(),
        target: "%1".into(),
    }
}

fn outbox(text: &str, photos: usize, press_return: bool) -> Result<Outbox> {
    let template = Template::new(text, photos)?;
    Ok(Outbox::new(ID, target(), template, press_return, 1_000))
}

#[test]
fn text_goes_out_as_one_paste_and_then_return() -> Result<()> {
    let here = target();
    let mut out = outbox("ls -la", 0, true)?;
    assert_eq!(out.phase(), Phase::Waiting);
    assert_eq!(out.step(1_000, None), Step::Wait);
    assert_eq!(out.step(1_033, Some(&here)), Step::Paste("ls -la".into()));
    assert_eq!(out.phase(), Phase::Pasting);
    assert_eq!(out.step(1_066, Some(&here)), Step::Wait);
    assert!(out.report(ID, 1_070, Report::Pasted));
    assert_eq!(
        out.step(1_070 + RETURN_DELAY_MS - 1, Some(&here)),
        Step::Wait
    );
    assert_eq!(out.step(1_070 + RETURN_DELAY_MS, Some(&here)), Step::Return);
    assert_eq!(out.step(1_200, Some(&here)), Step::Finish(Sent::WithReturn));
    assert_eq!(out.step(9_999, None), Step::Finish(Sent::WithReturn));
    Ok(())
}

#[test]
fn return_is_not_pressed_when_it_is_off_or_the_pane_changed() -> Result<()> {
    let here = target();
    let mut out = outbox("ls", 0, false)?;
    out.step(1_000, Some(&here));
    out.report(ID, 1_000, Report::Pasted);
    assert_eq!(out.step(1_000, Some(&here)), Step::Finish(Sent::TextOnly));

    let other = Target {
        target: "%2".into(),
        ..target()
    };
    let mut out = outbox("ls", 0, true)?;
    out.step(1_000, Some(&here));
    out.report(ID, 1_000, Report::Pasted);
    assert_eq!(
        out.step(1_200, Some(&other)),
        Step::Finish(Sent::ReturnSkipped)
    );

    let mut out = outbox("ls", 0, true)?;
    out.step(1_000, Some(&here));
    out.report(ID, 1_000, Report::Pasted);
    assert_eq!(out.step(1_200, None), Step::Wait);
    assert_eq!(
        out.step(1_000 + RETURN_DELAY_MS + TARGET_WAIT_MS, None),
        Step::Finish(Sent::ReturnSkipped)
    );

    let mut out = outbox("ls", 0, true)?;
    out.step(1_000, Some(&here));
    out.report(ID, 1_000, Report::Pasted);
    assert_eq!(out.step(1_200, Some(&here)), Step::Return);
    assert!(out.report(ID, 1_200, Report::ReturnRefused));
    assert_eq!(
        out.step(1_233, Some(&here)),
        Step::Finish(Sent::ReturnSkipped)
    );
    Ok(())
}

/// The app comes back from the background and has a new connection to the
/// pane that the message was written for.
#[test]
fn a_message_that_did_not_leave_follows_its_pane_to_a_new_connection() -> Result<()> {
    let again = Target {
        generation: 4,
        ..target()
    };
    let mut out = outbox("ls", 0, true)?;
    assert_eq!(out.step(1_000, None), Step::Wait);
    out.follow(&again);
    assert_eq!(out.step(1_033, Some(&again)), Step::Paste("ls".into()));
    // The Return belongs to the connection that took the paste.
    assert!(out.report(ID, 1_040, Report::Pasted));
    let later = Target {
        generation: 5,
        ..target()
    };
    out.follow(&later);
    assert_eq!(
        out.step(1_040 + RETURN_DELAY_MS, Some(&later)),
        Step::Finish(Sent::ReturnSkipped)
    );
    // Photos that go to the host by themselves survive it too.
    let mut out = outbox("ls", 1, false)?;
    assert_eq!(out.step(1_000, Some(&target())), Step::Upload);
    out.follow(&again);
    assert_eq!(out.step(1_033, Some(&again)), Step::Wait);
    assert!(out.report(ID, 1_040, Report::Uploaded(vec!["/p.png".into()])));
    assert_eq!(
        out.step(1_050, Some(&again)),
        Step::Paste("ls /p.png".into())
    );
    for other in [
        Target {
            boot: "boot-b".into(),
            ..again.clone()
        },
        Target {
            target: "%2".into(),
            ..again
        },
    ] {
        let mut out = outbox("ls", 0, true)?;
        out.follow(&other);
        assert_eq!(
            out.step(1_000, Some(&other)),
            Step::Restore(SendFailure::TargetChanged)
        );
    }
    Ok(())
}

#[test]
fn nothing_goes_to_another_pane_boot_or_connection() -> Result<()> {
    for other in [
        Target {
            generation: 4,
            ..target()
        },
        Target {
            boot: "boot-b".into(),
            ..target()
        },
        Target {
            target: "%2".into(),
            ..target()
        },
    ] {
        let mut out = outbox("ls", 0, true)?;
        assert_eq!(
            out.step(1_000, Some(&other)),
            Step::Restore(SendFailure::TargetChanged)
        );
        // The pane that comes back later gets nothing.
        assert_eq!(
            out.step(1_033, Some(&target())),
            Step::Restore(SendFailure::TargetChanged)
        );
    }
    Ok(())
}

#[test]
fn a_missing_terminal_gets_five_seconds() -> Result<()> {
    let mut out = outbox("ls", 0, true)?;
    assert_eq!(out.step(1_000 + TARGET_WAIT_MS - 1, None), Step::Wait);
    assert_eq!(
        out.step(1_000 + TARGET_WAIT_MS, None),
        Step::Restore(SendFailure::NoTerminal)
    );
    // A clock that goes back starts the wait again and cannot hold it forever.
    let mut out = outbox("ls", 0, true)?;
    assert_eq!(out.step(10, None), Step::Wait);
    assert_eq!(
        out.step(10 + TARGET_WAIT_MS, None),
        Step::Restore(SendFailure::NoTerminal)
    );
    Ok(())
}

#[test]
fn photos_upload_first_and_share_the_one_paste() -> Result<()> {
    let here = target();
    let mut out = outbox("see", 2, true)?;
    assert_eq!(out.step(1_000, Some(&here)), Step::Upload);
    assert_eq!(out.phase(), Phase::Uploading);
    assert_eq!(out.step(1_033, Some(&here)), Step::Wait);
    let paths = vec!["/t/1 a.png".to_owned(), "/t/2.png".to_owned()];
    assert!(out.report(ID, 3_000, Report::Uploaded(paths)));
    assert_eq!(out.step(3_000, None), Step::Wait);
    assert_eq!(
        out.step(3_033, Some(&here)),
        Step::Paste("see /t/1\\ a.png /t/2.png".into())
    );
    assert!(out.report(ID, 3_040, Report::Pasted));
    assert_eq!(out.step(3_200, Some(&here)), Step::Return);
    assert_eq!(out.step(3_233, Some(&here)), Step::Finish(Sent::WithReturn));
    Ok(())
}

#[test]
fn a_worker_that_uploads_and_pastes_reports_once() -> Result<()> {
    let here = target();
    let mut out = outbox("see", 1, false)?;
    assert_eq!(out.step(1_000, Some(&here)), Step::Upload);
    assert!(out.report(ID, 2_000, Report::Pasted));
    assert!(!out.report(ID, 2_001, Report::Pasted));
    assert_eq!(out.step(2_033, Some(&here)), Step::Finish(Sent::TextOnly));
    Ok(())
}

#[test]
fn an_unsafe_or_missing_path_pastes_nothing() -> Result<()> {
    let here = target();
    for paths in [
        vec!["/a\u{1b}[201~".to_owned()],
        vec!["relative.png".to_owned()],
        vec![],
        vec!["/a.png".to_owned(), "/b.png".to_owned()],
    ] {
        let mut out = outbox("see", 1, true)?;
        out.step(1_000, Some(&here));
        out.report(ID, 2_000, Report::Uploaded(paths));
        assert_eq!(
            out.step(2_000, Some(&here)),
            Step::Restore(SendFailure::BadAnswer)
        );
    }
    Ok(())
}

#[test]
fn a_changed_pane_or_a_slow_upload_is_cancelled_before_the_draft_returns() -> Result<()> {
    let here = target();
    let other = Target {
        target: "%2".into(),
        ..target()
    };
    let mut out = outbox("see", 1, true)?;
    out.step(1_000, Some(&here));
    // A short gap in the connection is not a change of pane.
    assert_eq!(out.step(1_100, None), Step::Wait);
    assert_eq!(out.step(1_200, Some(&other)), Step::Cancel);
    assert_eq!(out.step(1_233, Some(&other)), Step::Wait);
    assert!(out.report(ID, 1_300, Report::Failed(SendFailure::Disconnected)));
    assert_eq!(
        out.step(1_300, Some(&other)),
        Step::Restore(SendFailure::TargetChanged)
    );

    let mut out = outbox("see", 1, true)?;
    out.step(1_000, Some(&here));
    let limit = upload_limit_ms(1);
    assert_eq!(out.step(1_000 + limit - 1, Some(&here)), Step::Wait);
    assert_eq!(out.step(1_000 + limit, Some(&here)), Step::Cancel);
    // Files that are on the host by now are not pasted.
    assert!(out.report(ID, 30_000, Report::Uploaded(vec!["/a.png".into()])));
    assert_eq!(
        out.step(30_000, Some(&here)),
        Step::Restore(SendFailure::TimedOut)
    );
    Ok(())
}

#[test]
fn a_paste_that_won_the_race_with_cancel_counts_as_sent_without_return() -> Result<()> {
    let here = target();
    // The worker pasted while the person tapped Cancel.
    let mut out = outbox("see", 1, true)?;
    out.step(1_000, Some(&here));
    out.cancel();
    assert_eq!(out.step(1_100, Some(&here)), Step::Cancel);
    assert!(out.report(ID, 1_200, Report::Pasted));
    assert_eq!(
        out.step(1_300, Some(&here)),
        Step::Finish(Sent::ReturnSkipped)
    );
    // The text is out, and the person taps Cancel before Return.
    let mut out = outbox("see", 0, true)?;
    out.step(1_000, Some(&here));
    out.report(ID, 1_001, Report::Pasted);
    out.cancel();
    assert_eq!(
        out.step(1_300, Some(&here)),
        Step::Finish(Sent::ReturnSkipped)
    );
    // Return is pressed already: Cancel comes too late.
    let mut out = outbox("see", 0, true)?;
    out.step(1_000, Some(&here));
    out.report(ID, 1_001, Report::Pasted);
    assert_eq!(out.step(1_300, Some(&here)), Step::Return);
    out.cancel();
    assert_eq!(out.step(1_333, Some(&here)), Step::Finish(Sent::WithReturn));
    // With the switch off, nothing was skipped.
    let mut out = outbox("see", 0, false)?;
    out.step(1_000, Some(&here));
    out.report(ID, 1_001, Report::Pasted);
    out.cancel();
    assert_eq!(out.step(1_300, Some(&here)), Step::Finish(Sent::TextOnly));
    Ok(())
}

#[test]
fn a_slow_paste_that_went_out_still_gets_its_return() -> Result<()> {
    let here = target();
    let mut out = outbox("ls", 0, true)?;
    out.step(1_000, Some(&here));
    let late = 1_000 + PASTE_WAIT_MS;
    assert_eq!(out.step(late, Some(&here)), Step::Cancel);
    assert!(out.report(ID, late + 10, Report::Pasted));
    assert_eq!(out.step(late + 500, Some(&here)), Step::Return);
    Ok(())
}

#[test]
fn silence_after_a_paste_is_never_called_unsent() -> Result<()> {
    let here = target();
    let mut out = outbox("ls", 0, true)?;
    out.step(1_000, Some(&here));
    assert_eq!(out.step(1_000 + PASTE_WAIT_MS, Some(&here)), Step::Cancel);
    let asked = 1_000 + PASTE_WAIT_MS;
    assert_eq!(out.step(asked + CANCEL_WAIT_MS - 1, None), Step::Wait);
    assert_eq!(
        out.step(asked + CANCEL_WAIT_MS, None),
        Step::Restore(SendFailure::MaybeSent)
    );
    let mut out = outbox("ls", 0, true)?;
    out.step(1_000, Some(&here));
    out.cancel();
    out.step(1_001, Some(&here));
    out.report(ID, 1_002, Report::Failed(SendFailure::MaybeSent));
    assert_eq!(
        out.step(1_003, Some(&here)),
        Step::Restore(SendFailure::MaybeSent)
    );
    Ok(())
}

#[test]
fn cancel_before_the_paste_sends_nothing() -> Result<()> {
    let mut out = outbox("ls", 0, true)?;
    out.cancel();
    assert_eq!(
        out.step(1_000, Some(&target())),
        Step::Restore(SendFailure::Cancelled)
    );
    Ok(())
}

#[test]
fn cancel_during_the_upload_or_the_paste_asks_once_and_says_cancelled() -> Result<()> {
    let here = target();
    for photos in [1, 0] {
        let mut out = outbox("see", photos, true)?;
        assert_ne!(out.step(1_000, Some(&here)), Step::Wait);
        out.cancel();
        assert_eq!(out.phase(), Phase::Cancelling);
        assert_eq!(out.step(1_001, Some(&here)), Step::Cancel);
        assert_eq!(out.step(1_002, Some(&here)), Step::Wait);
        assert!(out.report(ID, 1_003, Report::Failed(SendFailure::Refused)));
        assert_eq!(
            out.step(1_004, Some(&here)),
            Step::Restore(SendFailure::Cancelled)
        );
    }
    Ok(())
}

#[test]
fn an_answer_for_another_message_changes_nothing() -> Result<()> {
    let here = target();
    let mut out = outbox("ls", 0, true)?;
    assert!(!out.report(ID, 1_000, Report::Pasted));
    out.step(1_000, Some(&here));
    assert!(!out.report(SendId(6), 1_001, Report::Pasted));
    assert!(!out.report(SendId(6), 1_001, Report::Failed(SendFailure::Refused)));
    assert!(!out.report(ID, 1_001, Report::Uploaded(vec!["/a".into()])));
    assert_eq!(out.step(1_033, Some(&here)), Step::Wait);
    assert!(out.report(ID, 1_040, Report::Failed(SendFailure::Refused)));
    assert!(!out.report(ID, 1_041, Report::Pasted));
    assert_eq!(
        out.step(1_050, Some(&here)),
        Step::Restore(SendFailure::Refused)
    );
    Ok(())
}

#[test]
fn upload_time_grows_with_the_photos_up_to_two_minutes() {
    assert_eq!(upload_limit_ms(1), 20_000);
    assert_eq!(upload_limit_ms(3), 50_000);
    assert_eq!(upload_limit_ms(8), 120_000);
    assert_eq!(upload_limit_ms(usize::MAX), 120_000);
}

/// Any order of answers, panes and times pastes at most once, presses Return
/// only after a paste and in the right pane, and always ends.
#[test]
fn no_order_of_events_pastes_twice() -> Result<()> {
    let mut seed = 11_u64;
    let mut below = |limit: u64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % limit
    };
    let here = target();
    let other = Target {
        generation: 9,
        ..target()
    };
    for round in 0..3_000 {
        let photos = usize::try_from(below(3)).unwrap_or(0);
        let mut out = outbox("see", photos, below(2) == 0)?;
        let mut now = 1_000;
        let (mut pastes, mut uploads, mut returns, mut cancels) = (0, 0, 0, 0);
        let (mut worker_pasted, mut stopped) = (false, false);
        let mut end = None;
        for _ in 0..400 {
            now += below(4_000);
            let front = match below(8) {
                0 => None,
                1 if below(20) == 0 => Some(&other),
                _ => Some(&here),
            };
            match out.step(now, front) {
                Step::Upload => uploads += 1,
                Step::Paste(_) => pastes += 1,
                Step::Return => {
                    returns += 1;
                    assert!(pastes == 1 || worker_pasted, "{round}");
                    assert!(!stopped, "{round}");
                    assert_eq!(front, Some(&here), "{round}");
                }
                Step::Cancel => cancels += 1,
                Step::Wait => {}
                last => {
                    assert!(end.is_none() || end == Some(last.clone()), "{round}");
                    end = Some(last);
                }
            }
            if below(12) == 0 {
                out.cancel();
                stopped = true;
            }
            let report = match below(24) {
                0 => Report::Pasted,
                1 => Report::Uploaded(vec!["/p".into(); photos]),
                2 => Report::Failed(SendFailure::Disconnected),
                3 => Report::ReturnRefused,
                _ => continue,
            };
            let paste = report == Report::Pasted;
            if out.report(ID, now, report) && paste {
                assert!(uploads + pastes > 0, "{round}");
                worker_pasted = pastes == 0;
            }
        }
        assert!(
            pastes <= 1 && uploads <= 1 && returns <= 1 && cancels <= 1,
            "{round}"
        );
        assert!(!(worker_pasted && pastes > 0), "{round}");
        assert!(end.is_some(), "{round}");
    }
    Ok(())
}
