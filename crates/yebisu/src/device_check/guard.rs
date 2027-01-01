//! What yebisu must not do while a gesture runs, because it would take the owner out
//! of the session or change what is his: open an address whose opening another
//! gesture proves, and replace the key of this installation. The app asks with
//! `check_guard!`, which is `false` in every build without the session.
//!
//! And the notification that calls the owner back: iPadOS itself counts the time,
//! also while yebisu is suspended.
use super::{acts::Copying, recorder, tap};
use crate::Error;
use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
    mpsc::sync_channel,
};
use std::time::Duration;

/// The tag of the session's own notification. Opening yebisu with it does nothing
/// else.
const CALL: &str = "yebisu-device-check-back";
/// The longest a gesture sends the owner away for.
pub(super) const LONGEST_CALL: u64 = 120_000;

static STAYS: AtomicBool = AtomicBool::new(false);
/// How long after yebisu left the screen the owner is called.
static CALLS: Mutex<Option<Duration>> = Mutex::new(None);

fn calls() -> std::sync::MutexGuard<'static, Option<Duration>> {
    CALLS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// From now on, until [`lift`], addresses are recorded and not opened.
pub(super) fn stay() {
    STAYS.store(true, Ordering::Release);
}

/// The owner is called back `ms` after yebisu leaves the screen in this gesture. The
/// answer says whether iPadOS will show it: without his permission he would wait on the
/// Home screen for nothing.
pub(super) fn call_back(ms: u64) -> Copying {
    *calls() = Some(Duration::from_millis(ms));
    let (sender, allowed) = sync_channel(1);
    system::ask(move |allowed| {
        let why = "iPadOS shows no notification of yebisu's";
        let answer = allowed.then_some(());
        let _ = sender.try_send(answer.ok_or_else(|| Error::DeviceCheck(why.into())));
    });
    allowed
}

/// A gesture is over, or was given up: nothing of it holds any more.
pub(super) fn lift() {
    STAYS.store(false, Ordering::Release);
    if calls().take().is_some() {
        system::withdraw(CALL);
    }
}

/// The app starts, or opens another window on a Mac: nothing of an earlier gesture
/// holds. A call that the process before it left with iPadOS, because the owner closed
/// the app meanwhile, would come in another gesture.
pub(super) fn start() {
    lift();
    system::withdraw(CALL);
}

/// yebisu went to the background, or is on the screen again.
pub(super) fn lifecycle(away: bool) {
    let Some(after) = *calls() else {
        return;
    };
    if away {
        system::call(CALL, after);
    } else {
        system::withdraw(CALL);
    }
}

/// Whether yebisu keeps an address to itself now.
pub(crate) fn stays_here() -> bool {
    tap::running().is_some() && STAYS.load(Ordering::Acquire)
}

/// Whether the key of this installation has to stay. A slip on "Confirm
/// replacement" would lock the owner out of his hosts, so while a session records
/// the button does nothing.
pub(crate) fn keeps_the_key() -> bool {
    let kept = tap::running().is_some();
    if kept {
        recorder::key_kept();
    }
    kept
}

/// Whether the notification `tag` is the session's own.
pub(crate) fn called(tag: &str) -> bool {
    tag == CALL
}

#[cfg(not(target_os = "ios"))]
mod system {
    use std::time::Duration;

    pub(super) fn ask(answer: impl Fn(bool)) {
        #[cfg(test)]
        let allowed = super::tests::ALLOWED.get();
        #[cfg(not(test))]
        let allowed = false;
        answer(allowed);
    }
    pub(super) fn call(_tag: &str, _after: Duration) {
        #[cfg(test)]
        super::tests::CALLED.with_borrow_mut(|called| called.push(Some(_after)));
    }
    pub(super) fn withdraw(_tag: &str) {
        #[cfg(test)]
        super::tests::CALLED.with_borrow_mut(|called| called.push(None));
    }
}

#[cfg(target_os = "ios")]
mod system {
    #![allow(
        unsafe_code,
        reason = "hands one local notification to the public notification centre"
    )]
    use objc2::{
        class, msg_send,
        rc::Retained,
        runtime::{AnyClass, AnyObject},
    };
    use objc2_foundation::{NSArray, NSString};
    use std::time::Duration;

    /// What the owner reads. It names no host and nothing of the session's.
    const TITLE: &str = "yebisu";
    const BODY: &str = "戻ってください。";

    fn centre() -> Option<Retained<AnyObject>> {
        // herdr-uikit links the framework; without it there is nobody to ask.
        let class = AnyClass::get(c"UNUserNotificationCenter")?;
        // SAFETY: a class property that returns the app's one centre.
        unsafe { msg_send![class, currentNotificationCenter] }
    }

    /// Whether the owner lets yebisu show notifications. iPadOS answers on a thread of
    /// its own, and asks him nothing.
    pub(super) fn ask(answer: impl Fn(bool) + Send + Sync + 'static) {
        use herdr_uikit::Authorization::{Authorized, Ephemeral, Provisional};
        herdr_uikit::notification_authorization(move |state| {
            answer(matches!(state, Authorized | Ephemeral | Provisional));
        });
    }

    pub(super) fn call(tag: &str, after: Duration) {
        let Some(centre) = centre() else { return };
        let (tag, title, body) = (
            NSString::from_str(tag),
            NSString::from_str(TITLE),
            NSString::from_str(BODY),
        );
        // SAFETY: public classes of UserNotifications with their documented
        // arguments; the interval is above zero, and the completion handler is
        // nullable.
        unsafe {
            let content: Retained<AnyObject> = msg_send![class!(UNMutableNotificationContent), new];
            let () = msg_send![&*content, setTitle: &*title];
            let () = msg_send![&*content, setBody: &*body];
            let sound: Option<Retained<AnyObject>> =
                msg_send![class!(UNNotificationSound), defaultSound];
            let () = msg_send![&*content, setSound: sound.as_deref()];
            let trigger: Retained<AnyObject> = msg_send![
                class!(UNTimeIntervalNotificationTrigger),
                triggerWithTimeInterval: after.as_secs_f64().max(1.0),
                repeats: false
            ];
            let request: Retained<AnyObject> = msg_send![
                class!(UNNotificationRequest),
                requestWithIdentifier: &*tag,
                content: &*content,
                trigger: &*trigger
            ];
            let none: Option<&AnyObject> = None;
            let () = msg_send![
                &*centre,
                addNotificationRequest: &*request,
                withCompletionHandler: none
            ];
        }
    }

    pub(super) fn withdraw(tag: &str) {
        let Some(centre) = centre() else { return };
        let tags = NSArray::from_retained_slice(&[NSString::from_str(tag)]);
        // SAFETY: both take an array of identifiers and return nothing.
        unsafe {
            let () = msg_send![&*centre, removePendingNotificationRequestsWithIdentifiers: &*tags];
            let () = msg_send![&*centre, removeDeliveredNotificationsWithIdentifiers: &*tags];
        }
    }
}

#[cfg(test)]
#[path = "guard_tests.rs"]
pub(crate) mod tests;
