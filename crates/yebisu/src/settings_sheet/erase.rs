//! The Hosts and keys page's Erase keys and hosts: asks first, then forgets
//! every connection and erases on a worker (`settings/erase.rs`).
use super::view::button;
use crate::{
    app::Smoke,
    settings::erase::{self, Step},
    settings_pages::Page,
    setup::Reply,
    shell::style::{color, metric},
};
use gpui::{AnyElement, Context, div, prelude::*, px, rgb};

/// What goes, by name; open connections close with it.
fn question(hosts: &[String]) -> Vec<String> {
    let mut lines = vec![
        "Erase from this iPad?".to_owned(),
        "This iPad's SSH key.".to_owned(),
    ];
    lines.push(if hosts.is_empty() {
        "No host is saved.".to_owned()
    } else {
        format!(
            "Every saved host, with its trusted host key and saved tabs: {}. Open connections close.",
            hosts.join(", ")
        )
    });
    lines.push("This cannot be undone. The computers keep this iPad's old public key in ~/.ssh/authorized_keys: remove it there.".to_owned());
    lines
}

impl Smoke {
    fn erase_step(&mut self, step: Step, cx: &mut Context<Self>) {
        if let Some(host) = &mut self.settings {
            host.erase.step = step;
        }
        cx.notify();
    }

    /// Escape's part: whether it took back an open question.
    pub(super) fn cancel_erase(&mut self, cx: &mut Context<Self>) -> bool {
        let asking = self
            .settings
            .as_ref()
            .is_some_and(|host| matches!(host.erase.step, Step::Asking));
        if asking {
            self.erase_step(Step::Idle, cx);
        }
        asking
    }

    /// Whether the key is on its way out: a read now would show it, or make
    /// a new one for the erase to take.
    pub(crate) fn erasing(&self) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|host| matches!(host.erase.step, Step::Running))
    }

    fn erase_idle(&self) -> bool {
        !self.setup.busy
            && self
                .settings
                .as_ref()
                .is_some_and(|host| !host.keys.busy() && !matches!(host.erase.step, Step::Running))
    }

    fn confirm_erase(&mut self, cx: &mut Context<Self>) {
        let asked = self.settings_modal
            && self.settings_page == Page::DeviceKey
            && self
                .settings
                .as_ref()
                .is_some_and(|host| matches!(host.erase.step, Step::Asking));
        if !asked || !self.erase_idle() || !self.key_provider_preflight("erase") {
            return;
        }
        let Some(host) = &mut self.settings else {
            return;
        };
        let (store, layouts) = match host.erase.places() {
            Ok(places) => places,
            Err(error) => return self.erase_step(Step::Done(vec![error.to_string()]), cx),
        };
        let provider = host.keys.provider();
        host.keys.forget();
        host.erase.step = Step::Running;
        self.key_ticket = None;
        // Gone from the list first, or closing one host would open the next,
        // which is about to go too.
        let named = std::mem::take(&mut self.setup.hosts);
        let listed = named.clone();
        for saved in &named {
            self.forget_host_connections(saved, cx);
        }
        // Nothing else reads or writes the saved hosts meanwhile.
        self.setup.busy = true;
        self.setup.epoch = self.setup.epoch.wrapping_add(1);
        let work = cx.background_executor().spawn(async move {
            erase::erase_named(&store, &named, layouts.as_deref(), provider.as_ref())
        });
        cx.spawn(async move |weak, cx| {
            let result = work.await;
            // The view may be gone with its window; the files are done.
            let _ = weak.update(cx, |this, cx| {
                this.setup.busy = false;
                let lines = match result {
                    Ok((hosts, lines)) => {
                        this.apply_setup_result(Ok(Reply::Hosts(hosts, String::new())));
                        lines
                    }
                    Err(error) => {
                        this.setup.hosts = listed;
                        vec![format!("Nothing was erased: {error}")]
                    }
                };
                this.erase_step(Step::Done(lines), cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn settings_erase(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let step = &self.settings.as_ref()?.erase.step;
        let idle = self.erase_idle();
        let ask = || {
            button("settings-erase", "Erase keys and hosts…", idle).when(idle, |ask| {
                ask.on_click(cx.listener(|this, _, _, cx| this.erase_step(Step::Asking, cx)))
            })
        };
        let block = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(metric::INLINE_GAP));
        Some(
            match step {
                Step::Idle => block.child(ask()),
                Step::Asking => {
                    block
                        .children(question(&self.setup.hosts))
                        .child(button("settings-erase-cancel", "Cancel", true).on_click(
                            cx.listener(|this, _, _, cx| this.erase_step(Step::Idle, cx)),
                        ))
                        .child(
                            button("settings-erase-confirm", "Erase", idle)
                                .text_color(rgb(color::RED))
                                .on_click(cx.listener(|this, _, _, cx| this.confirm_erase(cx))),
                        )
                }
                Step::Running => block.child("Erasing…"),
                Step::Done(lines) => block.children(lines.clone()).child(ask()),
            }
            .into_any_element(),
        )
    }
}

#[cfg(test)]
#[path = "tests/erase.rs"]
mod tests;
