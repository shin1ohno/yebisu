//! Simulator QA (#277): split the software keyboard from inside the app, so
//! `SmokeQA+SplitInset.swift` can check the bottom inset a split keyboard
//! gives the terminal. XCUITest cannot split a keyboard (no gesture or menu
//! does it on the Simulator); UIKit's private `UIKeyboardImpl`
//! `setSplit:animated:` does. With `animated:YES` UIKit also undocks the
//! keyboard, as a split does on a device; with `animated:NO` it stays docked.
//!
//! The private calls are compiled into Simulator builds only (`main.rs`
//! declares this module for `test` and `target_abi = "sim"`; the calls
//! themselves for `target_abi = "sim"`), never into a device build. They run
//! only with `YEBISU_QA_SPLIT_INSET=1`.
//!
//! `tick` runs once a second. After the keyboard has been docked for
//! `DOCKED_TICKS`, it splits it; `SPLIT_TICKS` later it unsplits it (it stays
//! undocked at the bottom); `UNSPLIT_TICKS` later it docks it again
//! (`UIPeripheralHost setUndockedWithOffset:(0, 0)`), so the next test starts
//! from a docked keyboard. Each step is one `split-keyboard-qa` record in the
//! observation file.

/// Seconds the keyboard stays docked before the split.
pub(crate) const DOCKED_TICKS: u32 = 2;
/// Seconds the keyboard stays split before it is unsplit.
pub(crate) const SPLIT_TICKS: u32 = 10;
/// Seconds the keyboard stays unsplit and undocked before it is docked again.
pub(crate) const UNSPLIT_TICKS: u32 = 6;

/// What `tick` asks UIKit to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Split,
    Unsplit,
    Redock,
}

/// Where the sequence is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Stage {
    /// Waiting for the keyboard to stay docked; seconds docked so far.
    #[default]
    Waiting,
    Docked(u32),
    /// Split this many seconds ago.
    Split(u32),
    /// Unsplit this many seconds ago.
    Unsplit(u32),
    Done,
}

/// One second of the sequence: the next stage, and the step to run now.
/// `docked` is whether herdr-uikit reports the keyboard docked.
pub(crate) fn advance(stage: Stage, docked: bool) -> (Stage, Option<Step>) {
    match stage {
        Stage::Waiting | Stage::Docked(_) if !docked => (Stage::Waiting, None),
        Stage::Waiting => (Stage::Docked(1), None),
        Stage::Docked(seconds) if seconds + 1 >= DOCKED_TICKS => {
            (Stage::Split(0), Some(Step::Split))
        }
        Stage::Docked(seconds) => (Stage::Docked(seconds + 1), None),
        Stage::Split(seconds) if seconds + 1 >= SPLIT_TICKS => {
            (Stage::Unsplit(0), Some(Step::Unsplit))
        }
        Stage::Split(seconds) => (Stage::Split(seconds + 1), None),
        Stage::Unsplit(seconds) if seconds + 1 >= UNSPLIT_TICKS => {
            (Stage::Done, Some(Step::Redock))
        }
        Stage::Unsplit(seconds) => (Stage::Unsplit(seconds + 1), None),
        Stage::Done => (Stage::Done, None),
    }
}

#[cfg(all(target_os = "ios", target_abi = "sim"))]
mod uikit {
    use super::{Stage, Step, advance};
    use crate::{observation::Observation, shell::key_band::bar::Placement};
    use std::cell::Cell;

    thread_local! {
        static STAGE: Cell<Option<Stage>> = const { Cell::new(None) };
    }

    /// Runs the sequence while `YEBISU_QA_SPLIT_INSET=1`; see the module.
    pub(crate) fn tick(observation: &Observation, placement: Placement) {
        let stage = STAGE.with(Cell::get).or_else(|| {
            (std::env::var("YEBISU_QA_SPLIT_INSET").as_deref() == Ok("1")).then_some(Stage::Waiting)
        });
        let Some(stage) = stage else {
            STAGE.with(|cell| cell.set(Some(Stage::Done)));
            return;
        };
        let (next, step) = advance(stage, placement == Placement::Docked);
        STAGE.with(|cell| cell.set(Some(next)));
        if let Some(step) = step {
            let sent = send(step);
            let name = match step {
                Step::Split => "split",
                Step::Unsplit => "unsplit",
                Step::Redock => "redock",
            };
            observation.record(serde_json::json!({
                "kind": "split-keyboard-qa",
                "step": name,
                "sent": sent,
            }));
        }
    }

    /// (x, y) for `setUndockedWithOffset:animated:`.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Offset {
        x: f64,
        y: f64,
    }

    // SAFETY: a C struct of two doubles, laid out as CGPoint.
    #[allow(
        unsafe_code,
        reason = "Simulator QA passes a CGPoint to a private UIKit method"
    )]
    unsafe impl objc2::Encode for Offset {
        const ENCODING: objc2::Encoding =
            objc2::Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
    }

    /// Sends `step` to UIKit; false when the class, instance or method is
    /// missing.
    #[allow(
        unsafe_code,
        reason = "Simulator QA calls private UIKit keyboard methods on the main thread"
    )]
    fn send(step: Step) -> bool {
        use objc2::{
            msg_send,
            runtime::{AnyClass, AnyObject, Sel},
        };
        let responds = |object: *mut AnyObject, selector: Sel| -> bool {
            // SAFETY: a non-null Objective-C object from UIKit, on the main
            // thread; `respondsToSelector:` is NSObject's.
            !object.is_null() && unsafe { msg_send![object, respondsToSelector: selector] }
        };
        match step {
            Step::Split | Step::Unsplit => {
                let Some(class) = AnyClass::get(c"UIKeyboardImpl") else {
                    return false;
                };
                // SAFETY: `+activeInstance` returns the keyboard's
                // implementation object or nil.
                let keyboard: *mut AnyObject = unsafe { msg_send![class, activeInstance] };
                if !responds(keyboard, objc2::sel!(setSplit:animated:)) {
                    return false;
                }
                // A split animates (and undocks, as on a device); the
                // unsplit does not, so the keyboard stays undocked at the
                // bottom (#277's measured frames).
                let (on, animated) = (step == Step::Split, step == Step::Split);
                // SAFETY: `setSplit:animated:` takes two BOOLs (`"B","B"`).
                let _: () = unsafe { msg_send![keyboard, setSplit: on, animated: animated] };
                true
            }
            Step::Redock => {
                let Some(class) = AnyClass::get(c"UIPeripheralHost") else {
                    return false;
                };
                // SAFETY: `+sharedInstance` returns the keyboard host or nil.
                let host: *mut AnyObject = unsafe { msg_send![class, sharedInstance] };
                if !responds(host, objc2::sel!(setUndockedWithOffset:animated:)) {
                    return false;
                }
                let offset = Offset { x: 0.0, y: 0.0 };
                // SAFETY: the method takes a CGPoint and a BOOL.
                let _: () =
                    unsafe { msg_send![host, setUndockedWithOffset: offset, animated: true] };
                true
            }
        }
    }
}

#[cfg(all(target_os = "ios", target_abi = "sim"))]
pub(crate) use uikit::tick;

#[cfg(test)]
mod tests {
    use super::*;

    fn run(docked: &[bool]) -> Vec<Option<Step>> {
        let mut stage = Stage::default();
        docked
            .iter()
            .map(|&docked| {
                let (next, step) = advance(stage, docked);
                stage = next;
                step
            })
            .collect()
    }

    #[test]
    fn it_splits_after_the_keyboard_stays_docked() {
        assert_eq!(run(&[false, true, true]), [None, None, Some(Step::Split)]);
        // A keyboard that hides again starts the wait over.
        assert_eq!(
            run(&[true, false, true, true]),
            [None, None, None, Some(Step::Split)]
        );
    }

    #[test]
    fn it_unsplits_then_redocks_once_whatever_the_placement() {
        let mut stage = Stage::Split(0);
        let mut steps = Vec::new();
        for second in 0..(SPLIT_TICKS + UNSPLIT_TICKS + 5) {
            // The placement is Undocked while split; it must not matter.
            let (next, step) = advance(stage, second % 3 == 0);
            stage = next;
            if let Some(step) = step {
                steps.push((second, step));
            }
        }
        assert_eq!(
            steps,
            [
                (SPLIT_TICKS - 1, Step::Unsplit),
                (SPLIT_TICKS + UNSPLIT_TICKS - 1, Step::Redock),
            ]
        );
        assert_eq!(stage, Stage::Done);
    }
}
