//! How fresh the copy on this iPad is, in words. What is missing is said
//! before what is there. No GPUI in here.
use super::words::{self, Zone};
use crate::recordings::{
    Night, State,
    play::{Hole, HoleWhy, Stage},
    state::{Control, HostNight, HostState, Shelf, Step, Sync, Why},
};
use yebisu_recall::{
    model::{Moment, Origin},
    report::Report,
    sync::{Action, Health, Refusal},
};

/// A recorder silent for longer than this may have stopped.
const SILENT_MS: u64 = 5 * 60_000;
/// A report this much older than the period asked for is said to be old.
const OLD_MS: u64 = 5 * 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Tone {
    /// Something is not here, or not recorded.
    Bad,
    /// On its way.
    Busy,
    Good,
}

/// One host in the list of copies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Freshness {
    pub(crate) tone: Tone,
    /// How old what is shown is, and what goes on.
    pub(crate) line: String,
    /// What is not here, or not recorded.
    pub(crate) lacks: Vec<String>,
    /// A press on "Try again" helps.
    pub(crate) retry: bool,
}

/// What the report lacks, for the top of the screen: only what a reader must
/// know before believing the numbers.
pub(crate) fn warnings(
    state: &State,
    night: Option<&Night>,
    (from, to): (Moment, Moment),
    now: Moment,
    zone: Zone,
) -> Vec<String> {
    let mut out: Vec<String> = shelf(state.shelf).map(Into::into).into_iter().collect();
    for host in &state.hosts {
        let shown = night.and_then(|night| of(night, &host.target));
        match shown.and_then(|shown| shown.report.as_deref()) {
            None if host.sync == Sync::NotInstalled => {
                out.push(format!("{}: no recorder on this host", host.name));
            }
            None => out.push(format!("{}: no report yet, {}", host.name, sync(host, now))),
            Some(report) if behind(report, to) => out.push(format!(
                "{}: nothing after {} is in this report, {}",
                host.name,
                zone.near(report.to, now),
                sync(host, now)
            )),
            Some(report) if report.from.since(from) > OLD_MS => out.push(format!(
                "{}: nothing before {} is in these numbers, {}",
                host.name,
                zone.near(report.from, now),
                sync(host, now)
            )),
            Some(_) => {}
        }
        if let Some(health) = &host.health
            && let Some(ill) = recorder(health, host.last_synced, zone, now)
        {
            out.push(format!("{}: {ill}", host.name));
        }
    }
    out
}

fn of<'a>(night: &'a Night, target: &str) -> Option<&'a HostNight> {
    night.hosts.iter().find(|host| host.target == target)
}

fn behind(report: &Report, to: Moment) -> bool {
    to.since(report.to) > OLD_MS
}

/// The recorder's own state, when it is not at work.
fn recorder(health: &Health, heard: Option<Moment>, zone: Zone, now: Moment) -> Option<String> {
    let silent = health
        .alive_at
        .zip(heard)
        .filter(|(alive, heard)| heard.since(*alive) > SILENT_MS)
        .map(|(alive, _)| alive);
    match (health.recording, silent) {
        (false, Some(alive)) => Some(format!(
            "the recorder is not running since {}, nothing new is recorded",
            zone.near(alive, now)
        )),
        (false, None) => Some("the recorder is not running, nothing new is recorded".into()),
        (true, Some(alive)) => Some(format!(
            "no sign of life from the recorder since {}",
            zone.near(alive, now)
        )),
        (true, None) => None,
    }
}

pub(crate) fn freshness(
    host: &HostState,
    night: Option<&Night>,
    now: Moment,
    zone: Zone,
) -> Freshness {
    let mut lacks = Vec::new();
    let received = night
        .and_then(|night| of(night, &host.target))
        .and_then(|shown| shown.received_at);
    let report = received.map_or_else(
        || "no report yet".to_owned(),
        |at| {
            format!(
                "report from {} ({})",
                zone.near(at, now),
                words::ago(now.since(at))
            )
        },
    );
    if let Some(health) = &host.health {
        lacks.extend(recorder(health, host.last_synced, zone, now));
        if health.paused > 0 {
            lacks.push(format!(
                "{} paused by you",
                words::many(health.paused, "terminal")
            ));
        }
    }
    let only_there = host.terminals.iter().fold(0_u64, |sum, one| {
        sum.saturating_add(one.offered_bytes.saturating_sub(one.stored_bytes))
    });
    if only_there > 0 {
        lacks.push(format!(
            "{} of replay is only on the host",
            words::bytes(only_there)
        ));
    }
    let tone = match &host.sync {
        Sync::UpToDate if lacks.is_empty() => Tone::Good,
        Sync::Connecting | Sync::Syncing { .. } => Tone::Busy,
        // Everything is indexed here; some replays wait on the host.
        Sync::UpToDate if host.health.as_ref().is_some_and(|health| health.recording) => Tone::Good,
        _ => Tone::Bad,
    };
    Freshness {
        tone,
        line: words::sentence(&format!("{report}; {}", sync(host, now))),
        lacks,
        retry: matches!(host.sync, Sync::Waiting { .. } | Sync::NotInstalled),
    }
}

/// What goes on with a host, as part of a sentence.
fn sync(host: &HostState, now: Moment) -> String {
    match &host.sync {
        Sync::Off => match host.last_synced {
            Some(at) => format!("last synced {}", words::ago(now.since(at))),
            None => "never synced".into(),
        },
        Sync::NotInstalled => "no recorder on this host".into(),
        Sync::Connecting => "connecting".into(),
        Sync::Syncing { done, total } => format!(
            "fetching, {} of {}",
            words::bytes(*done),
            words::bytes((*total).max(*done))
        ),
        Sync::UpToDate => "up to date".into(),
        Sync::Waiting { why, until } => {
            let again = match until {
                Some(until) if *until > now => {
                    format!(", next try in {}", words::length(until.since(now)))
                }
                _ => String::new(),
            };
            format!("{}{again}", why_waiting(why))
        }
        Sync::Locked => "waits until the iPad is unlocked".into(),
    }
}

fn why_waiting(why: &Why) -> String {
    match why {
        Why::Unreachable => "cannot be reached".into(),
        Why::Auth => "it refused this iPad's key".into(),
        Why::Untrusted => "its host key is not trusted".into(),
        Why::Version => "its recorder is newer than this app".into(),
        Why::Damaged => "what it sent did not read".into(),
        Why::Newer => "some of its files need a newer version of this app".into(),
        Why::Full => "the space for recordings on this iPad is full".into(),
        Why::Disk => "this iPad's disk refused".into(),
        Why::SameAs(target) => format!("the same machine as {}", words::clean(target)),
    }
}

/// What of a host's text cannot be searched here; `None` when all that it has
/// recorded can.
pub(crate) fn text_lack(host: &HostState, now: Moment, zone: Zone) -> Option<String> {
    let absent = host.absent;
    let lack = match (&host.sync, host.last_synced) {
        // The other name says it.
        (
            Sync::Waiting {
                why: Why::SameAs(_),
                ..
            },
            _,
        ) => return None,
        (Sync::NotInstalled, _) => "no recorder on this host".to_owned(),
        (_, None) => "no text of it is here yet".into(),
        _ if absent.bytes > 0 => format!("{} of its text is not here", words::bytes(absent.bytes)),
        _ if absent.newer > 0 => "some of its text needs a newer version of this app".into(),
        _ if absent.unread > 0 => "some of its text does not read".into(),
        (sync, Some(at)) if !sync.is_live() && now.since(at) > OLD_MS => {
            format!("text up to {} is here", zone.near(at, now))
        }
        _ => return None,
    };
    Some(format!("{}: {lack}", words::clean(&host.name)))
}

/// Why nothing can be read here; `None` while the copies are open.
pub(crate) fn shelf(shelf: Shelf) -> Option<&'static str> {
    match shelf {
        Shelf::Opening | Shelf::Open => None,
        Shelf::Locked => Some("The copies on this iPad are locked until you unlock it"),
        Shelf::KeyLost => {
            Some("The key of the copies on this iPad is lost; they must be fetched again")
        }
        Shelf::Failed => Some("The copies on this iPad cannot be read"),
    }
}

/// What the player shows instead of a screen.
pub(crate) fn stage(stage: Stage) -> Option<String> {
    Some(match stage {
        Stage::Opening => "Opening the recording…".into(),
        Stage::Fetching { done, total } => format!(
            "Fetching the recording, {} of {}",
            words::bytes(done),
            words::bytes(total.max(done))
        ),
        Stage::Ready => return None,
        Stage::Unreachable => {
            "This recording is only on its host, which cannot be reached now".into()
        }
        Stage::Text(origin) => format!("{} has no screens; opening its text…", imported(origin)),
        Stage::Gone => "This recording was forgotten or is no longer kept".into(),
        Stage::Locked => "This recording is locked until you unlock the iPad".into(),
    })
}

/// Where words that no terminal showed are from.
pub(crate) fn imported(origin: Origin) -> &'static str {
    match origin {
        Origin::ClaudeRecord => "A Claude Code session record",
        Origin::CodexRecord => "A Codex session record",
        _ => "This recording",
    }
}

/// What stands for the name of a recording that has none here.
pub(crate) fn unnamed(origin: Origin) -> &'static str {
    match origin {
        Origin::ClaudeRecord => "Claude Code session",
        Origin::CodexRecord => "Codex session",
        _ => "Terminal",
    }
}

pub(crate) fn hole(hole: &Hole, zone: Zone) -> String {
    let when = format!("{} to {}", zone.seconds(hole.from), zone.seconds(hole.to));
    match hole.why {
        HoleWhy::Fetching => {
            format!("Fetching {when} from the host; this is the last screen before")
        }
        HoleWhy::Missing => format!("{when} is no longer kept; this is the last screen before"),
        HoleWhy::Unreadable => format!("{when} is damaged; this is the last screen before"),
    }
}

/// How the owner's last wish for a terminal went.
pub(crate) fn control(control: &Control) -> String {
    let (doing, done) = match control.action {
        Action::Pause => ("Pausing the recording", "Recording paused"),
        Action::Resume => ("Resuming the recording", "Recording again"),
        Action::Forget => ("Forgetting the recording", "Forgotten on the host and here"),
    };
    match control.step {
        Step::Asking => format!("{doing}: waits for the host"),
        Step::Done => done.into(),
        Step::Refused(why) => format!("{doing} was refused: {}", refusal(why)),
    }
}

fn refusal(why: Refusal) -> &'static str {
    match why {
        Refusal::Version => "its recorder does not know this",
        Refusal::NotFound => "the host does not have this terminal any more",
        Refusal::Unavailable => "the recorder cannot do it now",
        Refusal::Limits | Refusal::Malformed => "the host did not understand",
    }
}

#[cfg(test)]
#[path = "status_tests.rs"]
mod tests;
