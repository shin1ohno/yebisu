/// Records an event of the guided device session (`device_check`). Without the
/// `device-check` feature the event expression is not even compiled.
/// `check_tap!(@name(..))` calls `device_check::recorder::name`, for what the
/// recorder must first weigh: whose text it is, what became of a key.
/// For the app's own thread; a practice host records from its thread itself.
#[cfg(any(target_os = "ios", test))]
macro_rules! check_tap {
    (@$tap:ident($($argument:expr),* $(,)?)) => {{
        #[cfg(any(test, feature = "device-check"))]
        if crate::device_check::recorder::works(file!(), line!()) {
            crate::device_check::recorder::$tap($($argument),*);
        }
    }};
    ($event:expr) => {{
        #[cfg(any(test, feature = "device-check"))]
        if crate::device_check::tap::running().is_some() {
            crate::device_check::tap::record(|| $event);
        }
    }};
}
/// `check_guard!(stays_here())` asks a running session whether yebisu has to leave
/// something undone (`device_check::guard`). Without the session it is `false`.
#[cfg(any(target_os = "ios", test))]
macro_rules! check_guard {
    ($ask:ident($($argument:expr),* $(,)?)) => {{
        #[cfg(any(test, feature = "device-check"))]
        let held = crate::device_check::guard::$ask($($argument),*);
        #[cfg(not(any(test, feature = "device-check")))]
        let held = false;
        held
    }};
}
/// `.children(check_part!("edit_bar", own(label), None))` in an element tells a
/// running session where the element was painted and what it shows (`drawn` in
/// docs/device-session.md). The text says whose it is: `own`, `of`, `typed`,
/// `none` of `device_check::recorder::words`.
#[cfg(any(target_os = "ios", test))]
macro_rules! check_part {
    ($part:expr, $text:expr, $on:expr $(,)?) => {{
        #[cfg(any(test, feature = "device-check"))]
        let mark = {
            #[allow(unused_imports)]
            use crate::device_check::recorder::words::*;
            (crate::device_check::recorder::paints()
                && crate::device_check::recorder::works(file!(), line!()))
            .then(|| crate::device_check::recorder::part($part, $text, $on))
        };
        #[cfg(not(any(test, feature = "device-check")))]
        let mark = None::<gpui::Empty>;
        mark
    }};
}
#[cfg(any(test, all(target_os = "ios", feature = "device-check")))]
mod device_check;
#[cfg(any(target_os = "ios", test))]
mod diagnostics;
mod error;
#[cfg(any(target_os = "ios", test))]
mod hosts;
#[cfg(any(target_os = "ios", test))]
mod keys;
mod layout;
// Option E (#238) E-1 spike: mod regions drawn from yebisu-mod-renderer. The
// line to the runner is not built yet, so its sending half is unused there.
#[cfg(any(target_os = "ios", test))]
#[allow(dead_code)]
mod mod_view;
#[cfg(any(target_os = "ios", test))]
mod setup;
pub use error::{Error, Result};
#[cfg(any(target_os = "ios", test))]
mod app;
#[cfg(any(target_os = "ios", test))]
mod app_setup;
#[cfg(any(target_os = "ios", test))]
mod input;

fn main() {
    #[cfg(target_os = "ios")]
    app::run();
}

#[cfg(any(target_os = "ios", test))]
mod observation;

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
mod history_device;

#[cfg(any(target_os = "ios", test))]
mod link;
#[cfg(any(target_os = "ios", test))]
mod live;
#[cfg(any(target_os = "ios", test))]
mod notification_settings;
#[cfg(any(target_os = "ios", test))]
mod notification_view;
#[cfg(any(target_os = "ios", test))]
mod notifications;
#[cfg(any(target_os = "ios", test))]
#[allow(dead_code, unused_imports)]
mod upstream;
#[cfg(any(target_os = "ios", test))]
use upstream::{font_weight, osc52, terminal, terminal_painter};
#[cfg(any(target_os = "ios", test))]
mod theme;

#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
mod animation_qa;
#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
mod mock_peer;
#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
mod split_keyboard_qa;
#[cfg(any(target_os = "ios", test))]
mod terminal_links;
#[cfg(any(target_os = "ios", test))]
mod terminal_view;
#[cfg(any(target_os = "ios", test))]
mod text_gate;
#[cfg(any(target_os = "ios", test))]
mod text_scale;

#[cfg(any(target_os = "ios", test))]
mod held_press;
#[cfg(any(target_os = "ios", test))]
mod input_geometry;
#[cfg(any(target_os = "ios", test))]
mod input_indicator;
#[cfg(any(target_os = "ios", test))]
mod terminal_controls;
#[cfg(any(target_os = "ios", test))]
mod terminal_input;

#[cfg(any(target_os = "ios", test))]
mod background_grace;
#[cfg(any(target_os = "ios", test))]
mod grace;
#[cfg(any(target_os = "ios", test))]
mod liveness;
#[cfg(any(target_os = "ios", test))]
mod reason;
#[cfg(any(target_os = "ios", test))]
mod reconnect;
#[cfg(any(target_os = "ios", test))]
mod suspend;

#[cfg(any(target_os = "ios", test))]
mod launch_restore;

#[cfg(any(target_os = "ios", test))]
mod forwards;

#[cfg(any(target_os = "ios", test))]
mod keep_awake;

#[cfg(any(target_os = "ios", test))]
mod board;

#[cfg(any(target_os = "ios", test))]
mod action_view;
#[cfg(any(target_os = "ios", test))]
mod actions;

#[cfg(any(target_os = "ios", test))]
mod palette;

#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
mod mock_commands;

#[cfg(test)]
mod review_r5_tests;

#[cfg(any(target_os = "ios", test))]
mod core_paste_view;
#[cfg(any(target_os = "ios", test))]
mod handoff;
#[cfg(any(target_os = "ios", test))]
mod handoff_clipboard;
#[cfg(any(target_os = "ios", test))]
mod handoff_ticket;
#[cfg(any(target_os = "ios", test))]
mod handoff_view;

#[cfg(all(target_os = "ios", target_abi = "sim"))]
mod handoff_qa;

#[cfg(test)]
mod core_act_tests;

#[cfg(test)]
mod handoff_cjk_tests;

#[cfg(test)]
mod handoff_review_tests;

#[cfg(test)]
mod handoff_refusal_tests;

#[cfg(test)]
mod handoff_resume_tests;

#[cfg(test)]
mod handoff_switch_tests;

#[cfg(all(target_os = "ios", target_abi = "sim"))]
mod edit_menu_qa;
#[cfg(all(target_os = "ios", target_abi = "sim", not(feature = "test-support")))]
mod native_edit_qa;
#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
mod native_observer_qa;
#[cfg(all(target_os = "ios", target_abi = "sim"))]
mod sh1_156_qa;

#[cfg(any(target_os = "ios", test))]
mod core;
#[cfg(any(target_os = "ios", test))]
mod core_redial;
#[cfg(any(target_os = "ios", test))]
mod core_view;
#[cfg(any(target_os = "ios", test))]
mod et;

#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
mod core_mock;

#[cfg(any(target_os = "ios", test))]
mod settings;
#[cfg(any(target_os = "ios", test))]
mod settings_pages;
#[cfg(any(target_os = "ios", test))]
mod settings_sheet;
#[cfg(any(target_os = "ios", test))]
mod settings_view;

#[cfg(any(target_os = "ios", test))]
mod i18n;

#[cfg(any(target_os = "ios", test))]
mod settings_spike;

#[cfg(all(target_os = "ios", target_abi = "sim"))]
mod mock_notifications;

#[cfg(any(target_os = "ios", test))]
mod find;

#[cfg(any(target_os = "ios", test))]
mod find_view;

#[cfg(any(target_os = "ios", test))]
mod edit_menu;
#[cfg(any(target_os = "ios", test))]
mod edit_menu_gestures;
#[cfg(test)]
mod edit_menu_tests;
#[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
mod edit_menu_trace;
#[cfg(any(target_os = "ios", test))]
mod front_layer;
#[cfg(any(target_os = "ios", test))]
mod native_menus;
#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
mod p11_observer;
#[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
mod qa_stderr;
#[cfg(any(target_os = "ios", test))]
mod terminal_jump;
#[cfg(any(target_os = "ios", test))]
mod terminal_wheel;

#[cfg(all(target_os = "ios", target_abi = "sim"))]
mod edit_menu_qa_native;
#[cfg(all(target_os = "ios", target_abi = "sim"))]
mod edit_menu_qa_scenes;
#[cfg(all(target_os = "ios", target_abi = "sim"))]
mod edit_menu_qa_sh1_152;
#[cfg(any(target_os = "ios", test))]
mod host_settings;
#[cfg(all(target_os = "ios", target_abi = "sim"))]
mod native_menus_qa;
#[cfg(any(target_os = "ios", test))]
mod p15_settings_view;
#[cfg(any(target_os = "ios", test))]
mod qa_ax;
#[cfg(any(target_os = "ios", test))]
mod theme_picker;
#[cfg(any(target_os = "ios", test))]
mod tunnel_end;

#[cfg(test)]
mod discard_recovery_tests;

#[cfg(test)]
mod switch_restore_tests;

#[cfg(test)]
mod discard_connection_tests;

#[cfg(test)]
mod direct_text_recovery_tests;

#[cfg(test)]
mod navigation_order_tests;

#[cfg(any(target_os = "ios", test))]
mod input_retirement;
#[cfg(target_os = "ios")]
mod native_retirement;

#[cfg(test)]
mod sh1_156_tap_tests;

// SH1-157 layout skeleton (docs/layout-contracts.md). Wave 0 slots are
// declared before their streams call them; the integrator removes this
// allow at the end of Wave 3.
#[cfg(any(target_os = "ios", test))]
#[allow(dead_code)]
mod shell;

#[cfg(any(
    test,
    all(target_os = "ios", target_abi = "sim", feature = "test-support")
))]
mod offline_doc_qa;
