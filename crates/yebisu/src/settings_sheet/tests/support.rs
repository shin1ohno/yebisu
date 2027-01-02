//! A settings sheet on the Display page over a real settings worker.
use crate::{app::Smoke, settings::SettingsHost};
use gpui::{Bounds, Entity, Pixels, Size, TestAppContext, VisualTestContext};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

pub(in crate::settings_sheet::view) struct Sheet {
    pub(in crate::settings_sheet::view) view: Entity<Smoke>,
    root: PathBuf,
}

pub(in crate::settings_sheet::view) fn open<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
    window_size: Size<Pixels>,
    prepare: impl FnOnce(&mut Smoke),
) -> (Sheet, &'a mut VisualTestContext) {
    // Tests of one name run side by side, so each has a directory of its own.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../target/display-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let host = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(window_size);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.settings = Some(host);
            prepare(this);
            this.begin_settings_modal(window, cx);
        })
    });
    let sheet = Sheet { view, root };
    sheet.saved(cx);
    (sheet, cx)
}

impl Sheet {
    /// Waits until the worker wrote the last change.
    pub(in crate::settings_sheet::view) fn saved(&self, cx: &mut VisualTestContext) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !self.view.update(cx, |this, cx| {
            this.poll_settings(cx);
            this.settings.as_ref().is_some_and(SettingsHost::ready)
        }) {
            assert!(Instant::now() < deadline, "settings did not settle");
            std::thread::sleep(Duration::from_millis(2));
        }
        cx.run_until_parked();
    }

    /// The settings file after the last change.
    pub(in crate::settings_sheet::view) fn file(
        &self,
        cx: &mut VisualTestContext,
    ) -> serde_json::Value {
        self.saved(cx);
        let bytes = std::fs::read(self.root.join("yebisu-settings.json"));
        serde_json::from_slice(&bytes.unwrap_or_else(|e| panic!("{e}")))
            .unwrap_or_else(|e| panic!("{e}"))
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub(in crate::settings_sheet::view) fn bounds(
    cx: &mut VisualTestContext,
    selector: &'static str,
) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"))
}

pub(in crate::settings_sheet::view) fn press(cx: &mut VisualTestContext, selector: &'static str) {
    let center = bounds(cx, selector).center();
    cx.simulate_click(center, Default::default());
    cx.run_until_parked();
}
