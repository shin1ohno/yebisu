//! Counts the keyboard dismissals a window was asked for.
use gpui::{AnyWindowHandle, App, Global, VisualTestContext, Window};

#[derive(Default)]
struct Dismissals(std::cell::RefCell<Vec<AnyWindowHandle>>);

impl Global for Dismissals {}

// GPUI's test platform keeps its dismissal counter private to the crate.
pub(super) fn observe_dismissal(dismiss: fn(&Window), cx: &App) -> impl FnOnce(&Window) + '_ {
    move |window| {
        dismiss(window);
        if let Some(dismissals) = cx.try_global::<Dismissals>() {
            dismissals.0.borrow_mut().push(window.window_handle());
        }
    }
}

pub(super) fn record_dismissals(cx: &mut VisualTestContext) -> AnyWindowHandle {
    cx.update(|window, app| {
        app.set_global(Dismissals::default());
        window.window_handle()
    })
}

pub(super) fn assert_dismissals(cx: &mut VisualTestContext, expected: &[AnyWindowHandle]) {
    cx.update(|_, app| assert_eq!(app.global::<Dismissals>().0.borrow().as_slice(), expected));
}
