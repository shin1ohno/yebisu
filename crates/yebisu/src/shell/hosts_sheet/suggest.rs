//! The machines the Add host sheet suggests: Bonjour's, those of a pasted SSH
//! config, and those a saved computer knows. One list, each machine once, with
//! who named it. The rules are `yebisu_parity::machines`; this file keeps what
//! the sources said while the sheet is open and starts them. Nothing is read
//! from the clipboard or from a host without a tap.
use super::nearby::{
    Device,
    lookup::{self, Found, Run},
};
use crate::{
    app::Smoke,
    shell::{
        add_host::{Notice, SheetMode},
        style::{color, metric, text},
        text_size::TextPoints as _,
    },
};
use gpui::{AnyElement, Context, Task, div, prelude::*, px, rgb};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use yebisu_parity::machines::{
    Address, Candidate, Filled, MAX_CONFIG_BYTES, Source, Suggestion, Suggestions, fill,
    fill_through, suggest,
};

const PASTE: &str = "Paste SSH config";
const LOOK: &str = "Look on a saved host…";
/// What a look reads, before the tap that starts it.
const LOOK_DETAIL: &str =
    "Reads its SSH config, Tailscale devices and Herdr machines once. Nothing is saved.";

/// A look on a saved host in progress. Dropping it cancels the look.
struct Looking {
    name: String,
    stop: Arc<AtomicBool>,
    _task: Task<()>,
}

impl Drop for Looking {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// What the sources other than Bonjour said, while the sheet is open.
#[derive(Default)]
pub(super) struct Sources {
    pasted: Found,
    /// By saved host; a second look on a host replaces its first.
    looked: Vec<(String, Found)>,
    looking: Option<Looking>,
    reading: Option<Task<()>>,
    /// The saved hosts are listed to choose where to look.
    choosing: bool,
    /// How a look runs, when a test gives its own.
    pub(super) run: Option<Run>,
}

impl Sources {
    /// Every machine that is not saved yet, once.
    pub(super) fn suggestions(&self, nearby: &[Device], saved: &[String]) -> Suggestions {
        let bonjour = nearby.iter().filter_map(|device| {
            let address = Address::parse(&device.address).ok()?;
            Some(Candidate::new(Source::Bonjour, &device.name, address))
        });
        let looked = self.looked.iter().map(|(_, found)| found);
        let others = std::iter::once(&self.pasted).chain(looked);
        let others = others.flat_map(|found| found.candidates.iter().cloned());
        let all: Vec<Candidate> = bonjour.chain(others).collect();
        suggest(&all, saved)
    }

    /// Whether a source other than Bonjour named a machine.
    pub(super) fn named(&self) -> bool {
        let looked = self.looked.iter().any(|(_, f)| !f.candidates.is_empty());
        looked || !self.pasted.candidates.is_empty()
    }

    fn notes(&self) -> impl Iterator<Item = &String> {
        let looked = self.looked.iter().flat_map(|(_, found)| &found.notes);
        self.pasted.notes.iter().chain(looked)
    }
}

impl std::fmt::Debug for Sources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Names from other computers stay out of logs.
        f.debug_struct("Sources").finish_non_exhaustive()
    }
}

impl Smoke {
    /// Reads the clipboard once and parses it on a worker.
    fn paste_ssh_config(&mut self, cx: &mut Context<Self>) {
        if !self.nearby_editable() {
            return;
        }
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        let sources = &mut self.shell.hosts_sheet.sources;
        // The last paste wins over one that is still read.
        sources.reading = None;
        let text = match text {
            Some(text) if text.len() <= MAX_CONFIG_BYTES => text,
            Some(_) => {
                sources.pasted = lookup::failed("The clipboard's text is too long.".into());
                return cx.notify();
            }
            None => {
                sources.pasted = lookup::failed("The clipboard has no text.".into());
                return cx.notify();
            }
        };
        let read = cx
            .background_executor()
            .spawn(async move { lookup::pasted(&text) });
        // A task of a closed sheet is dropped with its `Sources`.
        sources.reading = Some(cx.spawn(async move |weak, cx| {
            let found = read.await;
            let _ = weak.update(cx, |this, cx| {
                this.shell.hosts_sheet.sources.pasted = found;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Asks the saved host `host` for the machines it knows, once.
    fn look_on(&mut self, host: &str, cx: &mut Context<Self>) {
        if !self.nearby_editable() || !self.setup.hosts.iter().any(|saved| saved == host) {
            return;
        }
        let name = self.setup.host_name(host).display().to_owned();
        let sources = &mut self.shell.hosts_sheet.sources;
        let run = sources.run.clone().unwrap_or_else(lookup::ssh);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let (asked, called) = (host.to_owned(), name.clone());
        let answer = cx.background_executor().spawn(async move {
            match run(&asked, &|| stopped.load(Ordering::Acquire)) {
                Ok(output) => lookup::answered(&asked, &called, &output),
                Err(error) => lookup::failed(format!("Could not look on {called}: {error}")),
            }
        });
        let host = host.to_owned();
        let task = cx.spawn(async move |weak, cx| {
            let found = answer.await;
            let _ = weak.update(cx, |this, cx| {
                let sources = &mut this.shell.hosts_sheet.sources;
                sources.looking = None;
                sources.looked.retain(|(looked, _)| *looked != host);
                sources.looked.push((host, found));
                cx.notify();
            });
        });
        sources.choosing = false;
        sources.looking = Some(Looking {
            name,
            stop,
            _task: task,
        });
        cx.notify();
    }

    /// The Host field as the person typed it: a row's account is that
    /// machine's and must not move to the next one.
    pub(super) fn typed_by_hand(&self) -> &str {
        let now = self.setup_input.text.as_str();
        match &self.shell.hosts_sheet.nearby.filled {
            Some((written, typed)) if written == now => typed,
            _ => now,
        }
    }

    /// The form a tap on `suggestion` writes, with the user typed so far.
    pub(super) fn filled(&self, suggestion: &Suggestion) -> Filled {
        fill(suggestion, self.typed_by_hand(), &self.setup.hosts)
    }

    /// The form that reaches the chosen machine through the computer that
    /// named it, when its direct scan failed.
    fn filled_through(&self) -> Option<(Suggestion, Filled)> {
        let session = self.shell.hosts_sheet.add.as_ref()?;
        if !matches!(session.notice, Some(Notice::ScanFailed(_))) || session.flow.scanning {
            return None;
        }
        let typed = self.setup_input.text.trim();
        let chosen = self.shell.hosts_sheet.nearby.current_choice(typed)?.clone();
        let filled = fill_through(&chosen, typed, &self.setup.hosts)?;
        (filled.ready() && filled.options != session.flow.options_text).then_some((chosen, filled))
    }

    /// Writes a suggestion's SSH options. Options typed by hand stay, so the
    /// answer says whether the field now holds the suggestion's.
    pub(super) fn write_options(&mut self, options: &str, cx: &mut Context<Self>) -> bool {
        let sheet = &mut self.shell.hosts_sheet;
        let Some(field) = sheet.options.clone() else {
            return options.is_empty();
        };
        let now = field.read(cx).text().to_owned();
        if now != options {
            let ours = now.is_empty() || sheet.nearby.wrote.as_deref() == Some(now.as_str());
            if !ours {
                return false;
            }
            field.update(cx, |field, _| field.set_text(options.to_owned()));
        }
        sheet.nearby.wrote = Some(options.to_owned());
        self.hosts_sync_options(cx);
        true
    }

    /// The way through the computer that named the machine, offered under a
    /// failed scan.
    pub(super) fn reach_through(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (chosen, _) = self.filled_through()?;
        let computer = chosen.seen_on.as_ref()?.text();
        let name = self.setup.host_name(&computer).display().to_owned();
        let label = format!("Reach it through {name}");
        Some(
            super::view::button("host-reach-through", label, !self.setup.busy, true)
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some((_, filled)) = this.filled_through()
                        && this.write_options(&filled.options, cx)
                    {
                        this.hosts_scan(cx);
                    }
                }))
                .into_any_element(),
        )
    }

    /// The two ways to find more machines, and what they found.
    pub(super) fn source_controls(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sheet = &self.shell.hosts_sheet;
        if sheet.add.as_ref()?.mode != SheetMode::Add {
            return None;
        }
        let sources = &sheet.sources;
        let idle = self.nearby_editable() && sources.looking.is_none();
        let button = super::view::button;
        let paste = button("suggest-paste", PASTE, idle, false)
            .on_click(cx.listener(|this, _, _, cx| this.paste_ssh_config(cx)));
        let look = (!self.setup.hosts.is_empty()).then(|| {
            button("suggest-look", LOOK, idle, false).on_click(cx.listener(|this, _, _, cx| {
                let sources = &mut this.shell.hosts_sheet.sources;
                sources.choosing = !sources.choosing && sources.looking.is_none();
                cx.notify();
            }))
        });
        let choices = (sources.choosing && idle).then(|| {
            let hosts = self.setup.hosts.iter().enumerate().map(|(index, host)| {
                let (name, host) = (self.setup.host_name(host).to_string(), host.clone());
                super::view::button(format!("suggest-look-{index}"), name, true, false)
                    .on_click(cx.listener(move |this, _, _, cx| this.look_on(&host, cx)))
            });
            let buttons = div().flex().flex_wrap().gap(px(metric::INLINE_GAP));
            div()
                .flex()
                .flex_col()
                .gap(px(metric::INLINE_GAP))
                .child(LOOK_DETAIL)
                .child(buttons.children(hosts))
        });
        let looking = sources.looking.as_ref();
        let looking = looking.map(|looking| div().child(format!("Looking on {}…", looking.name)));
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(metric::INLINE_GAP))
                .text_color(rgb(color::MUTED))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(metric::INLINE_GAP))
                        .child(paste)
                        .children(look),
                )
                .children(choices)
                .children(looking)
                .children(
                    sources
                        .notes()
                        .map(|note| div().text_points(text::SECONDARY).child(note.clone())),
                )
                .into_any_element(),
        )
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "suggest_tests.rs"]
mod tests;
