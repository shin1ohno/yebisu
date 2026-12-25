//! Opt-in actual UIKit selectors; this does not emulate OS queued input.
use crate::app::Smoke;
use gpui::{AsyncWindowContext, Context, WeakEntity, Window};
use herdr_uikit::retirement_probe::{capture, next_native_turn};
use std::time::{Duration, Instant};
use yebisu_input::Dest;

/// Longest wait for typed input to leave before an after-close barrier. Past
/// it the barrier goes out anyway, recorded `flushed: false`, which the
/// oracles reject by name.
const FLUSH: Duration = Duration::from_secs(5);

/// Sends after-close barrier `label` on the first native turn where the input
/// core holds nothing and the terminal is drawn at the size it was asked for,
/// or once `FLUSH` passed, then runs `then` on that same turn.
///
/// Close can resize the terminal, and what is typed until the frame of that
/// size comes waits in the core. A barrier request goes straight to the
/// ordered writer, so one sent earlier overtakes that input and breaks the
/// oracle's FIFO phases although the input itself is correct. Probe
/// scheduling only: each turn reads state. The read and the barrier share one
/// update, so nothing runs between them. The `p13-barrier` record carries
/// `flushed`; the oracles reject `false` by name and still check the wire
/// order on their own.
pub(super) fn barrier_after_flush(
    context: AsyncWindowContext,
    weak: WeakEntity<Smoke>,
    label: &'static str,
    then: impl FnOnce(AsyncWindowContext, WeakEntity<Smoke>) + 'static,
) {
    flush_turn(context, weak, label, Instant::now() + FLUSH, 1, then);
}
fn flush_turn(
    mut context: AsyncWindowContext,
    weak: WeakEntity<Smoke>,
    label: &'static str,
    deadline: Instant,
    turns: u32,
    then: impl FnOnce(AsyncWindowContext, WeakEntity<Smoke>) + 'static,
) {
    next_native_turn(move || {
        let sent = context
            .update(|_, cx| {
                weak.update(cx, |this, _| {
                    let core = &this.input_port.core;
                    let flushed = core.is_idle() && matches!(core.world().dest, Dest::Live(_));
                    if !flushed && Instant::now() < deadline {
                        return false;
                    }
                    this.observation.record(serde_json::json!({
                        "kind":"p13-barrier","label":label,"flushed":flushed,"turns":turns
                    }));
                    this.p13_native_barrier(label);
                    true
                })
                .unwrap_or(true)
            })
            .unwrap_or(true);
        if sent {
            then(context, weak);
        } else {
            flush_turn(
                context,
                weak,
                label,
                deadline,
                turns.saturating_add(1),
                then,
            );
        }
    });
}

impl Smoke {
    /// The one text view types into the search, and into the terminal from
    /// the moment the search is closed, without a tap.
    pub(crate) fn p13_native_close_probe(&mut self, window: &Window, cx: &Context<Self>) {
        let handle = window.window_handle();
        let mut context = window.to_async(cx);
        let weak = cx.entity().downgrade();
        next_native_turn(move || {
            let Some(client) = capture(handle) else {
                return;
            };
            let _ = context.update(|_, cx| {
                let _ = weak.update(cx, |this, cx| this.p13_select_all(cx));
            });
            client.mark("P13-fresh");
            client.insert("P13-fresh");
            let _ = context.update(|window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.p13_native_barrier("before-close");
                    this.close_find(window, cx);
                    this.observation.record(serde_json::json!({"kind":"p13-close","focused":this.terminal_has_keys(),"active":this.find.is_some()}));
                    cx.notify();
                });
            });
            // No GPUI KeyDown or terminal tap precedes these selectors.
            client.insert("P13-fresh");
            client.mark("P13-fresh");
            client.insert("P13-fresh");
            barrier_after_flush(context, weak, "after-close", move |mut context, weak| {
                let ready = client.text_readiness();
                let same = capture(handle).is_some_and(|now| now.identity() == client.identity());
                let _ = context.update(|_, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.observation.record(serde_json::json!({
                            "kind":"p13-native-close-probe","same_client":same,
                            "ready":[ready.0,ready.1,ready.2],
                            "physical_ime":"unverified","os_retarget_loss":"unverified"
                        }));
                        cx.notify();
                    });
                });
            });
        });
    }
    pub(super) fn p13_native_barrier(&self, label: &str) {
        if let (Some(handle), Some(snapshot)) =
            (&self.terminal.link.handle, &self.terminal.live.snapshot)
        {
            let _ = handle.request(
                &snapshot.boot_id,
                sheprd_client::Method::PaneScroll,
                serde_json::json!({"pane_id":"w1:p1","offset_from_bottom":0,"p13_barrier":label}),
            );
        }
    }
}
