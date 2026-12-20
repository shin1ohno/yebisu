//! E2b: the Edit host sheet's Herdr 2 transport, SSH or ET, and the ET
//! destination (docs/et-transport.md). SSH is the default and what every
//! host had before. Save transport writes the choice beside the hosts file
//! (`et/settings.rs`), and a change ends the host's running ET sessions.
//! The read and the write run off the UI thread. The block appears only in
//! a build with an ET client (`et::seam::offered`).
use super::{
    options_field::{FieldKind, OptionsField},
    view::button,
};
use crate::{
    app::Smoke,
    et::{
        destination::{Destination, DestinationError},
        seam, settings,
    },
    hosts::mutants::{Mutant, mutated},
    shell::{
        add_host::SheetMode,
        style::{color, metric},
    },
};
use gpui::{AnyElement, Context, Entity, div, prelude::*, px, rgb};
use std::path::PathBuf;

pub(crate) const HEADING: &str = "Herdr 2 transport";
pub(crate) const DESTINATION_LABEL: &str = "ET destination (tailnet name)";
pub(crate) const NOTE: &str = "ET is used only while this name resolves to a tailnet address (100.64.0.0/10); otherwise Herdr 2 uses SSH.";
pub(crate) const SAVE: &str = "Save transport";
pub(crate) const READ_FAILED: &str = "The ET setting could not be read.";
pub(crate) const SAVE_FAILED: &str = "The ET setting could not be saved.";

/// The transport of a saved host's Herdr 2 links.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Transport {
    #[default]
    Ssh,
    Et,
}

/// The transport shown for a host whose saved destination is `saved`: SSH
/// unless one is saved.
pub(crate) fn shown(saved: Option<&Destination>) -> Transport {
    if saved.is_some() || mutated(Mutant::EtByDefault) {
        Transport::Et
    } else {
        Transport::Ssh
    }
}

/// What Save transport writes: no destination for SSH, the typed one for ET.
pub(crate) fn wanted(
    chosen: Transport,
    typed: &str,
) -> Result<Option<Destination>, DestinationError> {
    match chosen {
        Transport::Ssh => Ok(None),
        Transport::Et => Destination::parse(typed).map(Some),
    }
}

/// The ET part of the open Edit host sheet.
#[derive(Debug, Default)]
pub(crate) struct EtEdit {
    /// The saved host the block edits; `None` hides the block.
    pub(crate) host: Option<String>,
    /// The host's saved destination, once read.
    pub(crate) saved: Option<Option<Destination>>,
    /// The transport chosen on screen.
    pub(crate) chosen: Transport,
    pub(super) field: Option<Entity<OptionsField>>,
    /// The last read or write that failed.
    pub(crate) failure: Option<&'static str>,
    /// A read or a write is in flight.
    pub(crate) busy: bool,
    /// Bumped by each open and close, so a late reply of an earlier sheet is
    /// dropped.
    epoch: u64,
    /// The container directory host tests use instead of the app's.
    pub(crate) root: Option<PathBuf>,
}

impl EtEdit {
    /// Empties the block for the next sheet; keeps a test's container.
    pub(crate) fn reset(&mut self) {
        *self = Self {
            epoch: self.epoch.wrapping_add(1),
            root: self.root.take(),
            ..Self::default()
        };
    }
}

/// The container directory the settings live in.
fn container(given: Option<PathBuf>) -> crate::Result<PathBuf> {
    match given {
        Some(root) => Ok(root),
        None => app_container(),
    }
}

#[cfg(target_os = "ios")]
fn app_container() -> crate::Result<PathBuf> {
    Ok(crate::setup::store()?.root)
}

#[cfg(not(target_os = "ios"))]
fn app_container() -> crate::Result<PathBuf> {
    Err(crate::Error::Settings(
        "host tests have no application container".into(),
    ))
}

impl Smoke {
    /// Opens the block for an Edit host sheet of `host`, in a build that
    /// offers ET, and reads the saved destination in the background.
    pub(super) fn et_open(&mut self, mode: SheetMode, host: &str, cx: &mut Context<Self>) {
        let et = &mut self.shell.hosts_sheet.et;
        et.reset();
        if mode != SheetMode::Edit || !seam::offered() {
            return;
        }
        et.host = Some(host.to_owned());
        et.busy = true;
        let epoch = et.epoch;
        let root = et.root.clone();
        let target = host.to_owned();
        let work = cx.background_executor().spawn(async move {
            let root = container(root)?;
            settings::load(&root).map(|settings| settings.destination(&target).cloned())
        });
        cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                let et = &mut this.shell.hosts_sheet.et;
                if et.epoch != epoch {
                    return;
                }
                et.busy = false;
                match result {
                    Ok(saved) => {
                        et.chosen = shown(saved.as_ref());
                        if let (Some(field), Some(destination)) = (&et.field, &saved) {
                            let text = destination.as_str().to_owned();
                            field.update(cx, |field, _| field.set_text(text));
                        }
                        et.saved = Some(saved);
                    }
                    Err(error) => {
                        tracing::warn!(%error, "ET setting not read");
                        et.failure = Some(READ_FAILED);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Chooses the transport on screen; Save transport writes it.
    pub(super) fn et_choose(&mut self, chosen: Transport, cx: &mut Context<Self>) {
        let et = &mut self.shell.hosts_sheet.et;
        if et.saved.is_none() || et.busy || self.setup.busy {
            return;
        }
        et.chosen = chosen;
        et.failure = None;
        cx.notify();
    }

    /// The destination field's text, empty before the field is drawn.
    fn et_typed(&self, cx: &Context<Self>) -> String {
        self.shell
            .hosts_sheet
            .et
            .field
            .as_ref()
            .map(|field| field.read(cx).text().to_owned())
            .unwrap_or_default()
    }

    /// Save transport has a valid change to write and nothing else runs.
    fn et_can_save(&self, wanted: &Result<Option<Destination>, DestinationError>) -> bool {
        let et = &self.shell.hosts_sheet.et;
        !et.busy
            && !self.setup.busy
            && matches!((&et.saved, wanted), (Some(saved), Ok(wanted)) if saved != wanted)
    }

    /// Writes the chosen transport in the background.
    pub(super) fn et_save(&mut self, cx: &mut Context<Self>) {
        let typed = self.et_typed(cx);
        let wanted = wanted(self.shell.hosts_sheet.et.chosen, &typed);
        if !self.et_can_save(&wanted) {
            return;
        }
        let et = &mut self.shell.hosts_sheet.et;
        let (Ok(wanted), Some(host)) = (wanted, et.host.clone()) else {
            return;
        };
        et.busy = true;
        et.failure = None;
        let epoch = et.epoch;
        let root = et.root.clone();
        let written = wanted.clone();
        let work = cx
            .background_executor()
            .spawn(async move { settings::change(&container(root)?, &host, written) });
        cx.spawn(async move |weak, cx| {
            let result = work.await;
            let _ = weak.update(cx, |this, cx| {
                let et = &mut this.shell.hosts_sheet.et;
                if et.epoch != epoch {
                    return;
                }
                et.busy = false;
                match result {
                    Ok(()) => et.saved = Some(wanted),
                    Err(error) => {
                        tracing::warn!(%error, "ET setting not saved");
                        et.failure = Some(SAVE_FAILED);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The block under SSH options: the transport, the destination for ET,
    /// and Save transport. `None` unless an Edit host sheet offers ET.
    pub(super) fn et_block(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.shell.hosts_sheet.et.host.as_ref()?;
        let typed = self.et_typed(cx);
        let et = &self.shell.hosts_sheet.et;
        let chosen = et.chosen;
        let idle = et.saved.is_some() && !et.busy && !self.setup.busy;
        let saved_text = et
            .saved
            .as_ref()
            .and_then(Option::as_ref)
            .map(|destination| destination.as_str().to_owned())
            .unwrap_or_default();
        let failure = et.failure;
        let wanted = wanted(chosen, &typed);
        let can_save = self.et_can_save(&wanted);
        let on = |transport: Transport| if chosen == transport { "on" } else { "off" };
        let ssh = button("host-et-ssh", "SSH", idle, chosen == Transport::Ssh)
            .aria_label(format!("SSH: {}", on(Transport::Ssh)))
            .relative()
            .on_click(cx.listener(|this, _, _, cx| this.et_choose(Transport::Ssh, cx)))
            .children(crate::qa_ax::mark(crate::qa_ax::ids::HOSTS_ET_SSH, "SSH"));
        let et_choice = button("host-et-et", "ET", idle, chosen == Transport::Et)
            .aria_label(format!("ET: {}", on(Transport::Et)))
            .relative()
            .on_click(cx.listener(|this, _, _, cx| this.et_choose(Transport::Et, cx)))
            .children(crate::qa_ax::mark(crate::qa_ax::ids::HOSTS_ET_ET, "ET"));
        let mut block = div()
            .flex()
            .flex_col()
            .gap(px(metric::INLINE_GAP))
            .child(div().text_color(rgb(color::MUTED)).child(HEADING))
            .child(
                div()
                    .flex()
                    .gap(px(metric::INLINE_GAP))
                    .child(ssh)
                    .child(et_choice),
            );
        if chosen == Transport::Et {
            let field = self
                .shell
                .hosts_sheet
                .et
                .field
                .get_or_insert_with(|| {
                    cx.new(|cx| OptionsField::of(FieldKind::EtDestination, saved_text, cx))
                })
                .clone();
            field.update(cx, |field, _| field.set_enabled(idle));
            block = block
                .child(div().text_color(rgb(color::MUTED)).child(DESTINATION_LABEL))
                .child(field)
                .child(div().text_color(rgb(color::MUTED)).child(NOTE));
            if let Err(error) = wanted
                && !typed.trim().is_empty()
            {
                block = block.child(div().text_color(rgb(color::RED)).child(error.text()));
            }
        }
        if let Some(failure) = failure {
            block = block.child(div().text_color(rgb(color::RED)).child(failure));
        }
        let save = button("host-et-save", SAVE, can_save, true)
            .relative()
            .on_click(cx.listener(|this, _, _, cx| this.et_save(cx)))
            .children(crate::qa_ax::mark(crate::qa_ax::ids::HOSTS_ET_SAVE, SAVE));
        Some(
            block
                .child(div().flex().justify_end().child(save))
                .into_any_element(),
        )
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "options_et_tests.rs"]
mod tests;
