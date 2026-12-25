//! Edit host: whether this iPad may start Herdr 2 on the host, or only
//! connect to one that runs (`core/running_only.rs`, herdr-app#2076). The
//! file is read and written off the UI thread; a tap saves at once.
use super::{options_et::container, view::button};
use crate::{
    app::Smoke,
    core::running_only::{self, Choice, LABEL},
    shell::{
        add_host::SheetMode,
        style::{color, metric},
    },
};
use gpui::{AnyElement, Context, div, prelude::*, px, rgb};

const NOTE: &str = "This iPad then never starts Herdr 2 on this host.";
const DAMAGED: &str = "The saved list of these hosts is damaged, so every host counts as on. Tap to turn this host off; the others stay on.";
const FAILED: &str = "This choice could not be saved.";

#[derive(Debug, Default)]
pub(super) struct RunningOnly {
    /// The saved host the row is for; `None` hides it.
    host: Option<String>,
    /// The saved choice, once read.
    choice: Option<Choice>,
    busy: bool,
    failed: bool,
    /// Bumped with each sheet, so a late reply of an earlier one is dropped.
    epoch: u64,
}

impl RunningOnly {
    pub(super) fn reset(&mut self) {
        *self = Self {
            epoch: self.epoch.wrapping_add(1),
            ..Self::default()
        };
    }
}

impl Smoke {
    pub(super) fn running_only_open(
        &mut self,
        mode: SheetMode,
        host: &str,
        cx: &mut Context<Self>,
    ) {
        self.shell.hosts_sheet.running_only.reset();
        if mode == SheetMode::Edit {
            self.shell.hosts_sheet.running_only.host = Some(host.to_owned());
            self.running_only_job(None, cx);
        }
    }

    /// Reads the choice, or first writes `wanted`.
    fn running_only_job(&mut self, wanted: Option<bool>, cx: &mut Context<Self>) {
        let root = self.shell.hosts_sheet.et.root.clone();
        let row = &mut self.shell.hosts_sheet.running_only;
        let Some(host) = row.host.clone().filter(|_| !row.busy) else {
            return;
        };
        row.busy = true;
        row.failed = false;
        let epoch = row.epoch;
        let work = cx.background_executor().spawn(async move {
            let root = container(root)?;
            if let Some(on) = wanted {
                running_only::choose(&root, &host, on)?;
            }
            Ok::<_, crate::Error>(running_only::choice(&root, &host))
        });
        cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                let row = &mut this.shell.hosts_sheet.running_only;
                if row.epoch != epoch {
                    return;
                }
                row.busy = false;
                match result {
                    Ok(choice) => row.choice = Some(choice),
                    Err(error) => {
                        tracing::warn!(%error, "the running-only choice was not read or saved");
                        row.failed = wanted.is_some();
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn running_only_block(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let row = &self.shell.hosts_sheet.running_only;
        row.host.as_ref()?;
        let Choice { on, damaged } = row.choice?;
        let idle = !row.busy && !self.setup.busy;
        // On is drawn as a primary button; its accessible value says which.
        let toggle = button("host-running-only", LABEL, idle, on)
            .aria_label(format!("{LABEL}: {}", if on { "on" } else { "off" }))
            .justify_start()
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.setup.busy {
                    this.running_only_job(Some(!on), cx);
                }
            }));
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(metric::INLINE_GAP))
                .child(toggle)
                .child(div().text_color(rgb(color::MUTED)).child(NOTE))
                .when(damaged, |block| {
                    block.child(
                        div()
                            .debug_selector(|| "host-running-only-damaged".into())
                            .child(DAMAGED),
                    )
                })
                .when(row.failed, |block| {
                    block.child(div().text_color(rgb(color::RED)).child(FAILED))
                })
                .into_any_element(),
        )
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "running_only_tests.rs"]
mod tests;
