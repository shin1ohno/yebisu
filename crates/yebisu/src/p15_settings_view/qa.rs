#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
static LATE_CALLBACK: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
pub(super) fn record_late(value: u8) {
    LATE_CALLBACK.store(value, std::sync::atomic::Ordering::Release);
}

use crate::{app::Smoke, p15_settings_view::editor::IoState};
use gpui::Window;
use serde_json::{Value, json};

#[cfg(test)]
thread_local! {
    static TEST_PUBLISHER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn test_publisher_enabled() -> bool {
    TEST_PUBLISHER.with(std::cell::Cell::get)
}

#[cfg(all(test, not(target_os = "ios")))]
pub(super) fn enable_test_publisher(value: bool) {
    TEST_PUBLISHER.with(|enabled| enabled.set(value));
}

impl Smoke {
    pub(crate) fn host_settings_qa(&self) -> (Value, Value) {
        if !self.host_entry_current()
            || self.host_entry.draft.as_ref().is_none_or(|draft| {
                draft.token.as_ref().is_none_or(|token| {
                    crate::hosts::settings_file_guard::current_epoch() != Some(token.epoch)
                })
            })
        {
            return (Value::Null, json!([]));
        }
        let status =
            crate::host_settings::service::Service::global().status(std::time::Instant::now());
        if self.host_entry_fence.as_ref().is_some_and(|fence| {
            !fence.current(
                &self.host_entry,
                self.terminal.live.connected,
                &self.terminal.reconnect.target,
                self.terminal.link.generation,
                &status,
            )
        }) {
            return (Value::Null, json!([]));
        }
        let (target, shown) = self.host_settings_status();
        (
            json!(super::host_line(&target)),
            json!(super::host_settings_texts(&shown)),
        )
    }

    pub(crate) fn host_entry_qa(&self, window: &Window) -> Value {
        if !self.host_entry_current() {
            return Value::Null;
        }
        let Some(draft) = self.host_entry.draft.as_ref() else {
            return Value::Null;
        };
        let focused = self
            .host_entry_focus
            .as_ref()
            .is_some_and(|focus| focus.is_focused(window));
        let state = match draft.state {
            IoState::Loading => "loading",
            IoState::Unsaved => "unsaved",
            IoState::Saving => "saving",
            IoState::Saved => "saved",
            IoState::NotSaved => "not-saved",
        };
        let fixture = cfg!(all(
            target_os = "ios",
            target_abi = "sim",
            feature = "test-support"
        )) && std::env::var_os("YEBISU_P15_ENTRY_QA").is_some();
        let status =
            crate::host_settings::service::Service::global().status(std::time::Instant::now());
        let read_request = self
            .host_entry_fence
            .as_ref()
            .filter(|fence| {
                fence.current(
                    &self.host_entry,
                    self.terminal.live.connected,
                    &self.terminal.reconnect.target,
                    self.terminal.link.generation,
                    &status,
                )
            })
            .map(|fence| fence.request_id());
        json!({"target":draft.identity.target, "focus":focused, "draft_path": if fixture { Some(draft.path.as_str()) } else { None }, "marked":self.host_entry_marked, "dirty":draft.dirty, "valid":!self.host_entry_invalid && crate::host_settings::ConfigPath::new(&draft.path).is_ok(), "desired_approval":draft.approved, "saved_approval":draft.saved.as_ref().map(|file| file.reader_approved), "io":state, "editor_epoch":draft.identity.editor_epoch, "edit_revision":draft.identity.edit_revision, "read_request":read_request, "read_intents":self.host_entry_read_count, "availability":self.host_settings_status().1.status, "denied":self.host_entry.is_denied()})
    }
}

pub(crate) fn late_callback_state() -> Value {
    #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
    {
        let result = match LATE_CALLBACK.load(std::sync::atomic::Ordering::Acquire) {
            1 => "refused",
            2 => "accepted",
            3 => "fixture-error",
            _ => "pending",
        };
        return serde_json::json!({"result":result, "scope":"installed-app callback gate (Simulator), not a physical UIKit IME"});
    }
    #[cfg(not(all(target_os = "ios", target_abi = "sim", feature = "test-support")))]
    Value::Null
}
