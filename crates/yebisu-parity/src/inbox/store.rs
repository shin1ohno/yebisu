//! The Inbox over all hosts: lists go in, rows and effects come out.
use super::{
    AgentKey, Banner, Batch, Effect, Group, Herdr, MAX_EPOCH, MAX_NAME, ReadMarks, Report, Row,
    agent::{Agent, Stamp},
    seen::{self, Answer},
    text::one_line,
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

/// Most agents read from one list.
pub const MAX_REPORTS: usize = 1024;
/// Most agents over all hosts.
pub const MAX_AGENTS: usize = 4096;
/// Most lists: one per host and Herdr.
pub const MAX_HOSTS: usize = 256;

/// Every agent, what is unread, and what this iPad read.
#[derive(Clone, Debug, Default)]
pub struct Inbox {
    hosts: BTreeMap<Herdr, BTreeMap<String, Host>>,
    agents: BTreeMap<AgentKey, Agent>,
    marks: ReadMarks,
    /// The turn each agent on screen was looked at for: a screen that stays
    /// on does not undo a "mark unread".
    looked: BTreeMap<AgentKey, Stamp>,
}

#[derive(Clone, Debug, Default)]
struct Host {
    epoch: String,
    /// Connected; the rows of another host are not shown.
    live: bool,
    /// Its whole list was here, so what is new after that is news.
    settled: bool,
}

impl Inbox {
    /// Takes one list; `viewed` is every agent drawn in front of the person.
    // On all hosts, with the window active and nothing over the terminal.
    pub fn observe(&mut self, batch: Batch, viewed: &BTreeSet<AgentKey>) -> Vec<Effect> {
        let Batch {
            host,
            herdr,
            epoch,
            now_ms,
            complete,
            reports,
        } = batch;
        if !named(&host) {
            return Vec::new();
        }
        let epoch = Some(epoch).filter(|epoch| epoch.len() <= MAX_EPOCH);
        let epoch = epoch.unwrap_or_default();
        let ours = |key: &AgentKey| key.herdr == herdr && key.host == host;
        let mut save = false;
        let known = self.host(&host, herdr).map(|known| known.epoch == epoch);
        if known.is_none() && !self.has_room_for_a_host() {
            return Vec::new();
        }
        if known != Some(true) {
            // Another daemon: its agents are others, whatever their names.
            self.agents.retain(|key, _| !ours(key));
            self.looked.retain(|key, _| !ours(key));
            save |= self
                .marks
                .retain(|mark| !ours(&mark.key) || mark.epoch == epoch);
        }
        let settled = known == Some(true) && self.host(&host, herdr).is_some_and(|h| h.settled);
        // Before its agents, so that making room does not drop them.
        self.hosts.entry(herdr).or_default().insert(
            host.clone(),
            Host {
                epoch: epoch.clone(),
                live: true,
                settled,
            },
        );
        let mut effects = Vec::new();
        let mut listed = BTreeSet::new();
        for report in reports.into_iter().take(MAX_REPORTS) {
            if !ours(&report.key) || !named(&report.key.pane) || listed.contains(&report.key) {
                continue;
            }
            listed.insert(report.key.clone());
            if self.has_room_for(&report.key) {
                let looking = viewed.contains(&report.key);
                let (banner, changed) = self.take(clean(report), &epoch, settled, looking, now_ms);
                effects.extend(banner.map(Effect::Banner));
                save |= changed;
            }
        }
        if complete {
            self.agents
                .retain(|key, _| !ours(key) || listed.contains(key));
        }
        // An empty list right after a start proves nothing about the rest.
        if complete && !listed.is_empty() {
            save |= self
                .marks
                .retain(|mark| !ours(&mark.key) || listed.contains(&mark.key));
            let hosts = self.hosts.get_mut(&herdr);
            if let Some(known) = hosts.and_then(|hosts| hosts.get_mut(&host)) {
                known.settled = true;
            }
        }
        save |= self.look(viewed, &mut effects);
        done(effects, save)
    }

    /// Notes every agent drawn in front of the person; call it at every poll.
    // Also with nothing: looking away and back is a new look.
    pub fn viewed(&mut self, keys: &BTreeSet<AgentKey>) -> Vec<Effect> {
        let mut effects = Vec::new();
        let save = self.look(keys, &mut effects);
        done(effects, save)
    }

    /// Marks a shown agent read.
    pub fn mark_read(&mut self, key: &AgentKey) -> Vec<Effect> {
        let answer = self.shown(key).and_then(|(agent, host)| {
            seen::read(&agent.report, self.marks.get(key), &host.epoch, false)
        });
        self.answer(key, answer)
    }

    /// Marks a shown agent unread, until someone looks at it again.
    pub fn mark_unread(&mut self, key: &AgentKey) -> Vec<Effect> {
        let answer = self.unread_answer(key);
        self.answer(key, answer)
    }

    /// Whether [`Inbox::mark_unread`] does something, for its menu item.
    pub fn can_mark_unread(&self, key: &AgentKey) -> bool {
        self.unread_answer(key).is_some()
    }

    /// The host's connection closed: its rows go until it is listed again.
    // What is known stays, to compare with when it comes back.
    pub fn disconnect(&mut self, host: &str, herdr: Herdr) {
        let hosts = self.hosts.get_mut(&herdr);
        if let Some(known) = hosts.and_then(|hosts| hosts.get_mut(host)) {
            known.live = false;
        }
    }

    /// The same daemon is listed under `to` from now on: another address of
    /// one machine. What is known of its agents, and what was read, moves
    /// over, so nothing is news or unread twice. A list `to` that is connected
    /// knows its agents already, and takes only the marks it lacks: one of the
    /// two may be from the last run. Call it before the next list from `to`.
    pub fn hand_over(&mut self, from: &str, to: &str, herdr: Herdr, epoch: &str) -> Vec<Effect> {
        if from == to || epoch.is_empty() || !named(to) {
            return Vec::new();
        }
        let ours = |key: &AgentKey, epoch_of: &str| {
            key.herdr == herdr && key.host == from && epoch_of == epoch
        };
        let known = self.host(from, herdr).is_some_and(|h| h.epoch == epoch);
        if !known && !self.marks.iter().any(|mark| ours(&mark.key, &mark.epoch)) {
            return Vec::new();
        }
        let there = self.host(to, herdr).is_some_and(|host| host.live);
        let hosts = self.hosts.entry(herdr).or_default();
        let host = if known { hosts.remove(from) } else { None };
        let mut moved = BTreeMap::new();
        if known {
            let others = |key: &AgentKey| key.herdr != herdr || key.host != from;
            let (agents, rest) = std::mem::take(&mut self.agents)
                .into_iter()
                .partition(|(key, _)| !others(key));
            moved = agents;
            self.agents = rest;
            self.looked.retain(|key, _| others(key));
        }
        let mut save = false;
        if let Some(host) = host.filter(|_| !there) {
            hosts.insert(
                to.to_owned(),
                Host {
                    live: false,
                    ..host
                },
            );
            let there = |key: &AgentKey| key.herdr == herdr && key.host == to;
            self.agents.retain(|key, _| !there(key));
            save |= self
                .marks
                .retain(|mark| !there(&mark.key) || mark.epoch == epoch);
            for (key, mut agent) in moved {
                let key = AgentKey {
                    host: to.to_owned(),
                    ..key
                };
                agent.report.key = key.clone();
                self.agents.insert(key, agent);
            }
        }
        save |= self.marks.rename(from, to, herdr, epoch, known && !there);
        done(Vec::new(), save)
    }

    /// The host was deleted: nothing of it stays.
    pub fn forget(&mut self, host: &str, herdr: Herdr) -> Vec<Effect> {
        let others = |key: &AgentKey| key.herdr != herdr || key.host != host;
        if let Some(hosts) = self.hosts.get_mut(&herdr) {
            hosts.remove(host);
        }
        self.agents.retain(|key, _| others(key));
        self.looked.retain(|key, _| others(key));
        let save = self.marks.retain(|mark| others(&mark.key));
        done(Vec::new(), save)
    }

    /// The groups that have rows, each with its rows in display order.
    // Pinned rows by `pin` (their place among the pins), then the newest
    // change, then `host_rank`, host and title.
    pub fn sections(
        &self,
        pin: &dyn Fn(&AgentKey) -> Option<usize>,
        host_rank: &dyn Fn(&AgentKey) -> usize,
    ) -> Vec<(Group, Vec<Row>)> {
        let mut rows: Vec<_> = self
            .agents
            .keys()
            .filter_map(|key| {
                let (agent, host) = self.shown(key)?;
                let pin = pin(key);
                let row = self.draw(agent, host, pin.is_some());
                let place = pin.unwrap_or(usize::MAX);
                let order = (row.group, !row.pinned, place, Reverse(row.since_ms));
                Some(((order, host_rank(key)), row))
            })
            .collect();
        rows.sort_by(|(a, x), (b, y)| {
            a.cmp(b)
                .then_with(|| x.key.host.cmp(&y.key.host))
                .then_with(|| x.title.cmp(&y.title))
                .then_with(|| x.key.cmp(&y.key))
        });
        let mut sections: Vec<(Group, Vec<Row>)> = Vec::new();
        for (_, row) in rows {
            match sections.last_mut() {
                Some((group, rows)) if *group == row.group => rows.push(row),
                _ => sections.push((row.group, vec![row])),
            }
        }
        sections
    }

    /// One shown agent's row, for its menu and for rows in other lists.
    // Before an action, compare its epoch with that of the row on screen.
    pub fn row(&self, key: &AgentKey, pinned: bool) -> Option<Row> {
        let (agent, host) = self.shown(key)?;
        Some(self.draw(agent, host, pinned))
    }

    /// How many shown agents are unread.
    pub fn unread(&self) -> usize {
        self.agents
            .keys()
            .filter_map(|key| self.shown(key))
            .filter(|(agent, _)| self.is_unread(agent))
            .count()
    }

    /// The marks to write after [`Effect::Save`].
    pub fn marks(&self) -> &ReadMarks {
        &self.marks
    }

    /// Takes the marks of the last run; call it before the first list.
    // A mark of an agent that is listed already is older than what happened
    // here, so it is dropped.
    pub fn restore(&mut self, file: ReadMarks) {
        let Self {
            hosts,
            agents,
            marks,
            ..
        } = self;
        marks.add(file, |mark| {
            let hosts = hosts.get(&mark.key.herdr);
            let host = hosts.and_then(|hosts| hosts.get(&mark.key.host));
            host.is_none_or(|host| host.epoch == mark.epoch) && !agents.contains_key(&mark.key)
        });
    }

    /// Takes one cleaned report; true when its mark changed.
    fn take(
        &mut self,
        report: Report,
        epoch: &str,
        settled: bool,
        looking: bool,
        now_ms: u64,
    ) -> (Option<Banner>, bool) {
        let key = report.key.clone();
        // A turn that went back: another terminal has this address now.
        let prev = self
            .agents
            .get(&key)
            .filter(|prev| match (prev.report.turn, report.turn) {
                (Some(before), Some(turn)) => before <= turn,
                _ => true,
            });
        let same = prev.is_some() || !self.agents.contains_key(&key);
        let mark = self.marks.get(&key).filter(|_| same).cloned();
        let mark = seen::carry(prev.map(|prev| &prev.report), mark, &report, epoch, looking);
        let unread = seen::unread(&report, mark.as_ref());
        let (next, news) = Agent::step(prev, report, unread, settled, looking, now_ms);
        let banner = news.map(|news| Banner {
            key: key.clone(),
            news,
            turn: next.turn(),
            title: next.report.title.clone(),
            place: next.report.place.clone(),
            detail: next.detail(),
        });
        let changed = self.marks.set(&key, mark);
        self.agents.insert(key, next);
        (banner, changed)
    }

    /// Reads what is on screen, once per turn; true when a mark changed.
    fn look(&mut self, viewed: &BTreeSet<AgentKey>, effects: &mut Vec<Effect>) -> bool {
        self.looked.retain(|key, _| viewed.contains(key));
        let mut save = false;
        for key in viewed {
            let Some((agent, host)) = self.shown(key) else {
                continue;
            };
            let stamp = agent.stamp();
            if self.looked.get(key) == Some(&stamp) {
                continue;
            }
            let answer = seen::read(&agent.report, self.marks.get(key), &host.epoch, true);
            self.looked.insert(key.clone(), stamp);
            if let Some(Answer { mark, write }) = answer {
                save |= self.marks.set(key, mark);
                effects.extend(write_seen(key, write));
            }
        }
        save
    }

    fn unread_answer(&self, key: &AgentKey) -> Option<Answer> {
        let (agent, host) = self.shown(key)?;
        seen::mark_unread(&agent.report, self.marks.get(key), &host.epoch)
    }

    fn answer(&mut self, key: &AgentKey, answer: Option<Answer>) -> Vec<Effect> {
        let Some(Answer { mark, write }) = answer else {
            return Vec::new();
        };
        let save = self.marks.set(key, mark);
        done(write_seen(key, write).into_iter().collect(), save)
    }

    fn draw(&self, agent: &Agent, host: &Host, pinned: bool) -> Row {
        let report = &agent.report;
        let unread = self.is_unread(agent);
        let group = agent.group(unread);
        Row {
            key: report.key.clone(),
            epoch: host.epoch.clone(),
            group,
            unread,
            pinned,
            title: report.title.clone(),
            place: report.place.clone(),
            detail: agent.detail(),
            progress: report.progress.filter(|_| group == Group::Working),
            since_ms: agent.since_ms,
        }
    }

    fn is_unread(&self, agent: &Agent) -> bool {
        seen::unread(&agent.report, self.marks.get(&agent.report.key))
    }

    fn host(&self, host: &str, herdr: Herdr) -> Option<&Host> {
        self.hosts.get(&herdr)?.get(host)
    }

    /// An agent of a connected host.
    fn shown(&self, key: &AgentKey) -> Option<(&Agent, &Host)> {
        let agent = self.agents.get(key)?;
        let host = self.host(&key.host, key.herdr)?;
        host.live.then_some((agent, host))
    }

    fn has_room_for_a_host(&mut self) -> bool {
        let full = |hosts: &BTreeMap<_, BTreeMap<_, _>>| {
            hosts.values().map(BTreeMap::len).sum::<usize>() >= MAX_HOSTS
        };
        if full(&self.hosts) {
            self.drop_away();
        }
        !full(&self.hosts)
    }

    fn has_room_for(&mut self, key: &AgentKey) -> bool {
        if self.agents.len() >= MAX_AGENTS && !self.agents.contains_key(key) {
            self.drop_away();
        }
        self.agents.len() < MAX_AGENTS || self.agents.contains_key(key)
    }

    /// Hosts that are away give their room to those that are here.
    fn drop_away(&mut self) {
        for hosts in self.hosts.values_mut() {
            hosts.retain(|_, host| host.live);
        }
        let Self { hosts, agents, .. } = self;
        agents.retain(|key, _| {
            hosts
                .get(&key.herdr)
                .is_some_and(|hosts| hosts.contains_key(&key.host))
        });
    }
}

fn named(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME
}

/// Bounds the texts and drops the numbers the other Herdr has.
fn clean(report: Report) -> Report {
    let one = report.key.herdr == Herdr::One;
    let message = report.message.as_deref().map(one_line);
    Report {
        seq: if one { report.seq } else { 0 },
        turn: report.turn.filter(|_| !one),
        seen_turn: report.seen_turn.filter(|_| !one),
        title: one_line(&report.title),
        place: one_line(&report.place),
        message: message.filter(|text| !text.is_empty()),
        progress: report.progress.map(|percent| percent.min(100)),
        ..report
    }
}

fn write_seen(key: &AgentKey, turn: Option<u64>) -> Option<Effect> {
    let key = key.clone();
    turn.map(|turn| Effect::WriteSeen { key, turn })
}

/// `effects`, and one Save at the end when a mark changed.
fn done(mut effects: Vec<Effect>, save: bool) -> Vec<Effect> {
    if save {
        effects.push(Effect::Save);
    }
    effects
}
