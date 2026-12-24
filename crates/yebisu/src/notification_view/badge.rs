//! The app icon's badge: how many agents need the person or finished
//! unseen, on every connected host (herdr-app #397, #1026).
use crate::app::Smoke;
use yebisu_parity::inbox::Group;

pub(crate) struct Badge {
    /// The number the icon has, once this run set one.
    shown: Option<usize>,
    set: Box<dyn FnMut(usize)>,
}

impl Default for Badge {
    fn default() -> Self {
        Self {
            shown: None,
            set: Box::new(native::set),
        }
    }
}

impl Badge {
    /// Sets the icon to `count` when it differs. `None`, the setting is off,
    /// takes away a badge this run put there.
    pub(super) fn update(&mut self, count: Option<usize>) {
        let wanted = match (count, self.shown) {
            (None, None) => return,
            (count, _) => count.unwrap_or(0),
        };
        if self.shown != Some(wanted) {
            (self.set)(wanted);
        }
        self.shown = count.map(|_| wanted);
    }

    /// The next update sets the icon again: iPadOS may have refused before.
    pub(crate) fn forget(&mut self) {
        self.shown = None;
    }

    #[cfg(test)]
    pub(crate) fn record(&mut self, set: impl FnMut(usize) + 'static) {
        self.set = Box::new(set);
    }

    /// Asks iPadOS for the badge; only from the person's own tap.
    pub(crate) fn ask() {
        native::ask();
    }
}

impl Smoke {
    /// Runs on the app timer after the Inbox took the hosts' lists. In the
    /// background the hosts are gone and the icon keeps the last number.
    pub(crate) fn poll_badge(&mut self) {
        if !self.notifications.active && !self.on_mac {
            return;
        }
        let count = self.notifications.policy.badge.then(|| self.icon_badge());
        self.notifications.badge.update(count);
    }

    fn icon_badge(&self) -> usize {
        self.shown_inbox()
            .iter()
            .filter(|(group, _)| matches!(group, Group::NeedsYou | Group::Done))
            .map(|(_, rows)| rows.len())
            .sum()
    }
}

#[cfg(target_os = "ios")]
mod native {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::NSError;
    use objc2_user_notifications::{UNAuthorizationOptions, UNUserNotificationCenter};

    pub(super) fn set(count: usize) {
        let count = isize::try_from(count).unwrap_or(isize::MAX);
        UNUserNotificationCenter::currentNotificationCenter()
            .setBadgeCount_withCompletionHandler(count, None);
    }

    pub(super) fn ask() {
        UNUserNotificationCenter::currentNotificationCenter()
            .requestAuthorizationWithOptions_completionHandler(
                UNAuthorizationOptions::Alert | UNAuthorizationOptions::Badge,
                // The app becomes active again after the question, and the
                // badge is set again then.
                &RcBlock::new(|_: Bool, _: *mut NSError| {}),
            );
    }
}

#[cfg(not(target_os = "ios"))]
mod native {
    pub(super) fn set(_: usize) {}
    pub(super) fn ask() {}
}
