//! The machines the Add host sheet suggests: Bonjour's, those of a pasted SSH
//! config, and those a saved computer knows. One list, each machine once, with
//! who named it. A look on a saved computer reads its files, and when it is
//! connected its Herdr's machines too (`host_suggestions.rs`). The rules are `yebisu_parity::machines`; this file keeps what
//! the sources said while the sheet is open and starts them. Nothing is read
//! from the clipboard or from a host without a tap.
use super::{
    host_suggestions::{self, Known, Through, result_line},
    nearby::{
        Device,
        lookup::{self, Found, Run},
    },
};
use crate::{
    app::Smoke,
    core_paste_view::paste_error as words,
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
const CANCEL: &str = "Cancel";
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

/// What one saved host said.
#[derive(Default)]
struct Looked {
    host: String,
    /// Its first note is the host's result.
    found: Found,
    online: Vec<(String, String, bool)>,
    through: Vec<Through>,
}

/// Puts together what the files of `host`, called `name`, and its Herdr said.
fn looked(
    (host, name): (String, &str),
    saved: &[String],
    files: crate::Result<Vec<u8>>,
    known: Option<Known>,
) -> Looked {
    let silent = known.as_ref().is_some_and(|known| !known.answered);
    let known = known.unwrap_or_else(|| Known {
        running: true,
        ..Known::default()
    });
    let mut found = match files {
        Ok(output) => lookup::answered(&host, name, &output),
        Err(error) if known.answered => {
            lookup::failed(format!("SSH config not read: {}", words(error)))
        }
        Err(error) => lookup::failed(format!("Could not look on {name}: {error}")),
    };
    // A name in Herdr's list is the person's own; a tailnet name answers on
    // more networks than the address that Herdr's answer has.
    found.candidates.splice(0..0, known.herdr);
    found.candidates.extend(known.tailnet);
    if found.read || known.answered {
        let rows = suggest(&found.candidates, saved);
        let count = rows.rows.len() + rows.left_out + known.through.len();
        if found.read {
            found.notes.remove(0);
        }
        let line = result_line(name, known.running, count);
        found.notes.insert(0, line);
        if silent {
            found.notes.push(format!("Herdr on {name} did not answer."));
        }
    }
    Looked {
        host,
        found,
        online: known.online,
        through: known.through,
    }
}

/// What the sources other than Bonjour said, while the sheet is open.
#[derive(Default)]
pub(super) struct Sources {
    pasted: Found,
    /// By saved host; a second look on a host replaces its first.
    looked: Vec<Looked>,
    looking: Option<Looking>,
    reading: Option<Task<()>>,
    /// The saved hosts are listed to choose where to look.
    choosing: bool,
    /// How a look runs, when a test gives its own.
    pub(super) run: Option<Run>,
    #[cfg(test)]
    pub(super) runner: Option<host_suggestions::Runner>,
    /// How long a test's answer is on its way.
    #[cfg(test)]
    pub(super) delay: std::time::Duration,
}

impl Sources {
    /// Every machine that is not saved yet, once.
    pub(super) fn suggestions(&self, nearby: &[Device], saved: &[String]) -> Suggestions {
        let bonjour = nearby.iter().filter_map(|device| {
            let address = Address::parse(&device.address).ok()?;
            Some(Candidate::new(Source::Bonjour, &device.name, address))
        });
        let looked = self.looked.iter().map(|looked| &looked.found);
        let others = std::iter::once(&self.pasted).chain(looked);
        let others = others.flat_map(|found| found.candidates.iter().cloned());
        let all: Vec<Candidate> = bonjour.chain(others).collect();
        suggest(&all, saved)
    }

    /// Whether a source other than Bonjour named a machine.
    pub(super) fn named(&self) -> bool {
        let mut looked = self.looked.iter().map(|looked| &looked.found);
        looked.any(|found| !found.candidates.is_empty()) || !self.pasted.candidates.is_empty()
    }

    /// Whether a host is looked on now.
    #[cfg(test)]
    pub(super) fn looks(&self) -> bool {
        self.looking.is_some()
    }

    pub(super) fn notes(&self) -> impl Iterator<Item = &String> {
        let looked = self.looked.iter().flat_map(|looked| &looked.found.notes);
        self.pasted.notes.iter().chain(looked)
    }

    /// The machines that open through a host that was looked on.
    pub(super) fn through(&self) -> impl Iterator<Item = &Through> {
        self.looked.iter().flat_map(|looked| &looked.through)
    }

    /// `host` has another connection now than the one that listed them.
    pub(super) fn forget_through(&mut self, host: &str) {
        for looked in self.looked.iter_mut().filter(|looked| looked.host == host) {
            looked.through.clear();
        }
    }

    /// Whether the machine is online, by the hosts that said so.
    pub(super) fn state(&self, machine: &Suggestion) -> &'static str {
        let tailnet = machine.sources.contains(&Source::Tailscale);
        let mut said = self.looked.iter().flat_map(|looked| &looked.online);
        let state = said.find(|(host, name, _)| {
            host == machine.address.host() || (tailnet && *name == machine.name)
        });
        host_suggestions::state(state.map(|(.., online)| *online))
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
        let asker = self.connected_asker(host);
        let saved = self.setup.hosts.clone();
        let name = self.setup.host_name(host).display().to_owned();
        let sources = &mut self.shell.hosts_sheet.sources;
        let run = sources.run.clone().unwrap_or_else(lookup::ssh);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let (asked, called) = (host.to_owned(), name.clone());
        #[cfg(test)]
        let runner = sources.runner.clone();
        #[cfg(test)]
        let late = cx.background_executor().timer(sources.delay);
        let answer = cx.background_executor().spawn(async move {
            let files = run(&asked, &|| stopped.load(Ordering::Acquire));
            let known = asker.map(|asker| {
                host_suggestions::ask(
                    &asker,
                    &saved,
                    &stopped,
                    #[cfg(test)]
                    runner.as_ref(),
                )
            });
            #[cfg(test)]
            late.await;
            looked((asked, &called), &saved, files, known)
        });
        let task = cx.spawn(async move |weak, cx| {
            let found = answer.await;
            let _ = weak.update(cx, |this, cx| {
                let sources = &mut this.shell.hosts_sheet.sources;
                sources.looking = None;
                sources.looked.retain(|looked| looked.host != found.host);
                sources.looked.push(found);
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

    /// The two ways to find more machines, and what they found. While a host
    /// is looked on, its button ends that.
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
        let busy = sources.looking.is_some();
        let look = (!self.setup.hosts.is_empty() || busy).then(|| {
            let label = if busy { CANCEL } else { LOOK };
            button("suggest-look", label, idle || busy, false).on_click(cx.listener(
                |this, _, _, cx| {
                    let sources = &mut this.shell.hosts_sheet.sources;
                    if sources.looking.take().is_none() {
                        sources.choosing = !sources.choosing;
                    }
                    cx.notify();
                },
            ))
        });
        let choices = (sources.choosing && idle).then(|| {
            // One machine under two addresses knows the same machines.
            let folds = self.same_host_folds();
            let hosts = self.setup.hosts.iter().filter(|host| !folds.covers(host));
            let hosts = hosts.enumerate().map(|(index, host)| {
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
                .children(sources.notes().enumerate().map(|(index, note)| {
                    div()
                        .debug_selector(move || format!("host-suggestions-result-{index}"))
                        .text_points(text::SECONDARY)
                        .child(note.clone())
                }))
                .children(self.through_rows(cx))
                .into_any_element(),
        )
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "suggest_tests.rs"]
mod tests;
