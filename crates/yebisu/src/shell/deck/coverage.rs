//! What the deck cannot see (docs/answer-deck.md, "What has no card"): it
//! never says that nothing waits while any of this is true.
use super::{links::Reach, words};
use crate::{app::Smoke, core::other_machine, shell::HerdrKind, terminal_view::TerminalView};
use sheprd_core_client::wire::StatusState;
use std::collections::BTreeSet;

/// Agents that ended their turn listed at the end.
const ENDED: usize = 12;

impl Smoke {
    /// One line for each thing that is out of sight.
    pub(super) fn deck_gaps(&self) -> Vec<String> {
        let mut gaps = Vec::new();
        for host in &self.setup.hosts {
            let name = self.setup.host_name(host).display().to_owned();
            let core = self.terminal_for(host, HerdrKind::Herdr2);
            let connected = core.is_some_and(|view| view.live.connected);
            let reach = match self.shell.deck.links.reach(host, connected) {
                Reach::Read => None,
                Reach::Loading => Some("answer-deck-loading"),
                Reach::NoSession => Some("answer-deck-host-none"),
                Reach::Failed => Some("answer-deck-host-failed"),
                Reach::Offline => Some(self.offline_words(host, core)),
            };
            gaps.extend(reach.map(|id| words::with(id, "host", &name)));
            let (deck, now) = (&self.shell.deck, super::clock::now());
            for (count, id) in [
                (deck.deck.unshown(host, now), "answer-deck-host-spaces"),
                (deck.deck.untaken(host, now), "answer-deck-host-untaken"),
                (
                    deck.links.unconfirmed(host) + deck.deck.earlier(host),
                    "answer-deck-host-unconfirmed",
                ),
                (deck.deck.unsent(host), "answer-deck-host-unsent"),
                (deck.deck.put_away(host), "answer-deck-host-put-away"),
                (
                    deck.unread.get(host).copied().unwrap_or_default(),
                    "answer-deck-host-unread",
                ),
            ] {
                if count > 0 {
                    let args = [("host", name.as_str().into()), ("count", count.into())];
                    gaps.push(crate::i18n::text_with(id, &args));
                }
            }
            if let Some(view) = core.filter(|_| connected) {
                self.agent_gaps(host, &name, view, &mut gaps);
            }
        }
        gaps
    }

    fn offline_words(&self, host: &str, core: Option<&TerminalView>) -> &'static str {
        let herdr1 = self.terminal_for(host, HerdrKind::Herdr1);
        if herdr1.is_some_and(|view| view.live.connected) {
            "answer-deck-host-herdr1"
        } else if core.or(herdr1).is_some() {
            "answer-deck-host-reconnect"
        } else {
            "answer-deck-host-offline"
        }
    }

    /// What the last discovery of a connected host says is missing.
    fn agent_gaps(&self, host: &str, name: &str, view: &TerminalView, gaps: &mut Vec<String>) {
        let Some(core) = &view.core else {
            return;
        };
        let agents = core.agents();
        let unknown = core.discovery_failed() || agents.is_none();
        let watch = self.shell.deck.watch.is_down(host, super::clock::now());
        let agents = agents.unwrap_or_default();
        let told = [
            (unknown, "answer-deck-host-unchecked"),
            (!unknown && !agents.helper, "answer-deck-host-helper"),
            (!unknown && watch && agents.codex, "answer-deck-host-watch"),
        ];
        let told = told.into_iter().filter(|(true_now, _)| *true_now);
        gaps.extend(told.map(|(_, id)| words::with(id, "host", name)));
        for (count, id) in [
            (agents.silent.len(), "answer-deck-host-silent"),
            (agents.more, "answer-deck-host-more"),
        ] {
            if count > 0 {
                gaps.push(crate::i18n::text_with(
                    id,
                    &[("host", name.into()), ("count", count.into())],
                ));
            }
        }
        let statuses = core.statuses().unwrap_or_default();
        let machines = statuses
            .iter()
            .filter_map(|status| other_machine(&status.address))
            .map(|(machine, _)| machine.to_owned())
            .collect::<BTreeSet<_>>();
        gaps.extend(machines.into_iter().map(|machine| {
            crate::i18n::text_with(
                "answer-deck-host-machine",
                &[
                    ("host", name.into()),
                    ("machine", crate::ask::text::line(&machine, 40).text.into()),
                ],
            )
        }));
    }

    /// Agents that report the end of their turn: a question asked in plain
    /// words looks like that.
    pub(super) fn deck_ended_turns(&self) -> Vec<String> {
        let mut ended = Vec::new();
        for view in self.board.terminals(&self.terminal) {
            let Some(core) = view.core.as_ref().filter(|_| view.live.connected) else {
                continue;
            };
            let host = self.setup.host_name(&view.reconnect.target);
            let views = core.views();
            for status in core.statuses().unwrap_or_default().iter() {
                let Some(own) = &status.status else {
                    continue;
                };
                if own.state == StatusState::Done && !views.contains_key(&status.address) {
                    let line = |text: &str| crate::ask::text::line(text, 80).text;
                    let parts = [host.display().to_owned(), line(&own.app), line(&own.title)];
                    let parts = parts.into_iter().filter(|part| !part.is_empty());
                    ended.push(parts.collect::<Vec<_>>().join(" · "));
                }
            }
        }
        ended.truncate(ENDED);
        ended
    }
}
