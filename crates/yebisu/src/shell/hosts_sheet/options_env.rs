//! The Edit host sheet's variables for new Herdr 2 terminals (herdr-app
//! #1309). Only the names already kept are shown: a value may be a secret,
//! and it goes from the field into the Keychain (`host_env.rs`). The read
//! and the write run off the UI thread.
use super::{
    options_field::{FieldKind, OptionsField},
    view::button,
};
use crate::{
    app::Smoke,
    host_env::{self, Variables},
    shell::{
        add_host::SheetMode,
        style::{color, metric},
    },
};
use gpui::{AnyElement, Context, Entity, div, prelude::*, px, rgb};

const HEADING: &str = "Variables";
const NOTE: &str = "Herdr 2 gives them to every terminal this iPad starts here. NAME= removes one. Values are kept in this iPad's Keychain and are not shown again.";
const SAVE: &str = "Save variables";

/// The variables part of the open Edit host sheet.
#[derive(Debug, Default)]
pub(crate) struct EnvEdit {
    /// The saved host the block edits; `None` hides the block.
    host: Option<String>,
    /// The block is one line until it is asked for.
    pub(crate) open: bool,
    /// What is kept, once read.
    pub(crate) saved: Option<Variables>,
    field: Option<Entity<OptionsField>>,
    pub(crate) failure: Option<String>,
    busy: bool,
    /// Bumped by each open and close, so a late reply is dropped.
    epoch: u64,
}

impl EnvEdit {
    /// The Keychain is being read or written.
    pub(super) fn busy(&self) -> bool {
        self.busy
    }

    pub(super) fn reset(&mut self) {
        *self = Self {
            epoch: self.epoch.wrapping_add(1),
            ..Self::default()
        };
    }
}

impl Smoke {
    /// Reads the variables of `host` for its Edit host sheet.
    pub(super) fn env_open(&mut self, mode: SheetMode, host: &str, cx: &mut Context<Self>) {
        self.shell.hosts_sheet.env.reset();
        if mode != SheetMode::Edit || !host_env::offered(host) {
            return;
        }
        self.shell.hosts_sheet.env.host = Some(host.to_owned());
        let host = host.to_owned();
        self.env_job(cx, move || host_env::load(&host));
    }

    /// Runs `job` in the background; its variables are the ones kept.
    fn env_job(
        &mut self,
        cx: &mut Context<Self>,
        job: impl FnOnce() -> crate::Result<Variables> + Send + 'static,
    ) {
        let env = &mut self.shell.hosts_sheet.env;
        env.busy = true;
        env.failure = None;
        let epoch = env.epoch;
        let work = cx.background_executor().spawn(async move { job() });
        cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                let env = &mut this.shell.hosts_sheet.env;
                if env.epoch != epoch {
                    return;
                }
                env.busy = false;
                match result {
                    Ok(kept) => {
                        env.saved = Some(kept);
                        if let Some(field) = &env.field {
                            field.update(cx, |field, _| field.set_text(String::new()));
                        }
                    }
                    Err(error) => env.failure = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Applies the typed line to what is kept; a line that is refused stays
    /// in the field with the reason. An entry that could not be read is
    /// replaced by what is typed.
    pub(crate) fn env_save(&mut self, cx: &mut Context<Self>) {
        let env = &mut self.shell.hosts_sheet.env;
        let Some(host) = env.host.clone().filter(|_| !env.busy) else {
            return;
        };
        let typed = env
            .field
            .as_ref()
            .map(|field| field.read(cx).text().to_owned());
        let kept = env.saved.clone().unwrap_or_default();
        match kept.edited(&typed.unwrap_or_default()) {
            Ok(next) => self.env_job(cx, move || {
                host_env::save(&host, &next)?;
                Ok(next)
            }),
            Err(reason) => {
                env.failure = Some(reason.to_owned());
                cx.notify();
            }
        }
    }

    /// The block under the transport; `None` unless a saved host is edited.
    pub(super) fn env_block(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.shell.hosts_sheet.env.host.as_ref()?;
        let idle = !self.shell.hosts_sheet.env.busy && !self.setup.busy;
        let env = &mut self.shell.hosts_sheet.env;
        let names = env.saved.as_ref().map(Variables::names).unwrap_or_default();
        if !env.open {
            let label = if names.is_empty() {
                format!("{HEADING}…")
            } else {
                format!("{HEADING}: {}…", names.join(", "))
            };
            let open = button("host-variables-open", label, true, false).on_click(cx.listener(
                |this, _, _, cx| {
                    this.shell.hosts_sheet.env.open = true;
                    cx.notify();
                },
            ));
            return Some(div().flex().child(open).into_any_element());
        }
        let field = env
            .field
            .get_or_insert_with(|| {
                cx.new(|cx| OptionsField::of(FieldKind::Variables, String::new(), cx))
            })
            .clone();
        let can_save = idle && !field.read(cx).text().trim().is_empty();
        field.update(cx, |field, _| field.set_enabled(idle));
        let muted = || div().text_color(rgb(color::MUTED));
        let save = button("host-variables-save", SAVE, can_save, true)
            .on_click(cx.listener(|this, _, _, cx| this.env_save(cx)));
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(metric::INLINE_GAP))
                .child(muted().child(HEADING))
                .children((!names.is_empty()).then(|| {
                    div()
                        .debug_selector(|| "host-variables-kept".into())
                        .child(names.join(", "))
                }))
                .child(field)
                .child(muted().child(NOTE))
                .children(
                    env.failure
                        .clone()
                        .map(|why| div().text_color(rgb(color::RED)).child(why)),
                )
                .child(div().flex().justify_end().child(save))
                .into_any_element(),
        )
    }

    /// Types `line` into the open sheet's field, for tests.
    #[cfg(test)]
    pub(crate) fn env_type(&mut self, line: &str, cx: &mut Context<Self>) {
        let field = self.shell.hosts_sheet.env.field.clone();
        let field = field.unwrap_or_else(|| panic!("the variables field is not drawn"));
        field.update(cx, |field, _| field.set_text(line.to_owned()));
    }
}
