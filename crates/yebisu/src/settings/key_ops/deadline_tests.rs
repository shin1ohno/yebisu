//! The device key's worker and the 15 s after which its outcome is unknown,
//! with only the event loop to notice either.
use super::*;
use crate::event_loop::tests::{SOON, ago, driven, elapse, until};
use gpui::TestAppContext;
use std::sync::Mutex;

const KEY: &str = "restrict ssh-ed25519 RkFLRV9QVUJMSUNfS0VZX1NFTlRJTkVM herdr-ipad-injected";

/// Reads the key once `held` lets it.
struct Held(Mutex<mpsc::Receiver<()>>);
impl Provider for Held {
    fn supported(&self) -> bool {
        true
    }
    fn read_or_initialize(&self) -> Result<String, Failure> {
        let held = self.0.lock().map_err(|_| Failure::Worker)?;
        held.recv().map_err(|_| Failure::Worker)?;
        Ok(KEY.into())
    }
    fn replace(&self) -> Result<String, Failure> {
        Err(Failure::Provider)
    }
}

#[gpui::test]
fn a_reply_and_a_lost_operation_are_noticed_without_a_poll(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(format!("yebisu-key-deadline-{}", std::process::id()));
    let view = driven(cx);
    let (release, held) = mpsc::channel();
    view.update(cx, |this, cx| {
        let mut host = crate::settings::SettingsHost::open(root.clone())
            .unwrap_or_else(|e| panic!("settings: {e}"));
        host.keys = Owner::new(Arc::new(Held(Mutex::new(held))));
        this.settings = Some(host);
        cx.notify();
    });
    // The stored settings arrive by the store's own wake.
    until(&view, cx, "the stored settings", |this| {
        this.settings.as_ref().is_some_and(|host| host.loaded())
    });
    let started = |time| {
        move |this: &mut crate::app::Smoke, cx: &mut gpui::Context<crate::app::Smoke>| {
            let Some(host) = &mut this.settings else {
                panic!("settings")
            };
            assert!(host.keys.read_or_initialize());
            if let Some(worker) = &mut host.keys.worker {
                worker.started = ago(time);
            }
            cx.notify();
        }
    };
    let state = |this: &crate::app::Smoke| this.settings.as_ref().map(|host| host.keys.state);
    view.update(cx, started(LOST_AFTER - SOON));
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |this, _| state(this)),
        Some(State::Reading)
    );
    elapse(cx, SOON * 2);
    assert_eq!(
        view.read_with(cx, |this, _| state(this)),
        Some(State::Unknown)
    );
    // Its late reply still arrives, by the worker's wake alone.
    assert!(release.send(()).is_ok());
    until(&view, cx, "the late reply", |this| {
        state(this) == Some(State::Ready)
    });
    assert_eq!(view.read_with(cx, |this, _| this.settings_deadline()), None);
    drop(view);
    let _ = std::fs::remove_dir_all(root);
}
