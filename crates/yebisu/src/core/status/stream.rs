//! A session's terminals kept up to date by herdr-core's own events.
//!
//! The core tells each change when it happens, so the list is asked once and
//! then only to check it (`RESYNC`), after the core dropped events, when
//! somebody needs a newer one (`StatusMailbox::want_list`), and every period
//! while no event stream is open or it has terminals of another machine.
use super::{STALE_AFTER, STOP_CHECK, StatusMailbox, own_names};
use crate::core::other_machine;
use sheprd_core_client::{
    CoreBackend, Subscription,
    event::{Event, Notice, TerminalChange},
    wire::Terminal,
};
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

/// How often the list is asked while the events come.
const RESYNC: Duration = Duration::from_secs(60);
/// Most terminals kept from events alone; the next list has the rest.
const MOST: usize = 4096;
/// How long a core that refused a stream is not asked for one again.
const RETRY: Duration = Duration::from_secs(30);

/// Keeps `mailbox` current until `stopped`; `changed` runs after each change.
pub(super) fn follow(
    backend: &CoreBackend,
    mailbox: &StatusMailbox,
    period: Duration,
    stopped: &dyn Fn() -> bool,
    changed: &dyn Fn(),
) {
    let own = own_names(backend);
    let own = (own.0.as_str(), own.1.as_str());
    let mut events: Option<Subscription> = None;
    let mut refused: Option<Instant> = None;
    let mut records = Vec::new();
    let mut listed: Option<Instant> = None;
    // The last list was asked for then; what an event says of one terminal
    // makes the list no newer for the others.
    let mut asked = Instant::now();
    // Titles that changed are looked at together: a spinner turns often.
    let mut titled = false;
    let mut noted = asked;
    // Events were lost since the last list: the core says so, or one came of a
    // terminal that is not listed. A core that loses them all the time is
    // still asked once every period only.
    let mut unsure = false;
    let mut failures = 0;
    while !stopped() {
        let wanted = unsure || mailbox.wanted.load(Ordering::Acquire);
        // Nothing says that a core tells all that happens on another machine.
        let far = |record: &Terminal| other_machine(&record.address).is_some();
        let every = if events.is_some() && !wanted && !records.iter().any(far) {
            RESYNC
        } else {
            period
        };
        if listed.is_none_or(|at| at.elapsed() >= every) {
            if events.is_none() && refused.is_none_or(|at| at.elapsed() >= RETRY) {
                // Before the list, so that no change falls between the two.
                // An event the list has already seen is only applied again.
                events = backend.core().subscribe().ok();
                refused = events.is_none().then(Instant::now);
            }
            mailbox.wanted.store(false, Ordering::Release);
            asked = Instant::now();
            let list = backend.core().list(false).ok();
            listed = Some(Instant::now());
            (titled, noted) = (false, asked);
            unsure = false;
            let update = match list {
                Some(list) => {
                    failures = 0;
                    records = list.terminals;
                    !stopped() && mailbox.publish(mailbox.note(asked, &records, own))
                }
                // The worker's own reads end the connection when the link is
                // gone; until then the events cannot be checked either.
                None => {
                    events = None;
                    failures += 1;
                    failures >= STALE_AFTER && !stopped() && mailbox.clear()
                }
            };
            if update {
                changed();
            }
        }
        let Some(stream) = events.as_mut() else {
            std::thread::sleep(STOP_CHECK.min(period));
            continue;
        };
        match stream.next(STOP_CHECK) {
            Ok(notices) => {
                let mut update = false;
                for notice in notices {
                    match notice {
                        Notice::Missed { .. } => unsure = true,
                        Notice::Event(event) => {
                            unsure |= is_unlisted(&records, &event);
                            titled |= matches!(event.change, TerminalChange::Title(_));
                            update |= apply(&mut records, event.terminal, event.change);
                        }
                        Notice::Doc { .. } | Notice::Heartbeat { .. } => {}
                    }
                }
                update |= titled && noted.elapsed() >= period;
                if update {
                    (titled, noted) = (false, Instant::now());
                }
                if update && !stopped() && mailbox.publish(mailbox.note(asked, &records, own)) {
                    changed();
                }
            }
            Err(_) => events = None,
        }
    }
}

/// Whether `event` says something of a terminal that should be listed, and
/// is not. The next list tells, at most one each period.
fn is_unlisted(records: &[Terminal], event: &Event) -> bool {
    matches!(
        event.change,
        TerminalChange::Status { .. }
            | TerminalChange::Foreground(_)
            | TerminalChange::Labels { record: None, .. }
    ) && !records
        .iter()
        .any(|record| record.address == event.terminal)
}

/// Applies one event as herdr-core's API documents it; false when it changes
/// nothing that `StatusMailbox::note` reads, or a title alone.
fn apply(records: &mut Vec<Terminal>, address: String, change: TerminalChange) -> bool {
    let at = records.iter().position(|record| record.address == address);
    let put = |records: &mut Vec<Terminal>, record: Terminal| match at {
        Some(at) => records[at] = record,
        None if records.len() < MOST => records.push(record),
        None => {}
    };
    match change {
        TerminalChange::Created(record) | TerminalChange::Restarted(record) => {
            put(records, *record);
            return true;
        }
        TerminalChange::Labels {
            record: Some(record),
            ..
        } => {
            put(records, *record);
            return true;
        }
        _ => {}
    }
    let Some(record) = at.and_then(|at| records.get_mut(at)) else {
        return false;
    };
    match change {
        // An ended terminal leaves the list.
        TerminalChange::Finished(_) | TerminalChange::Removed => {
            records.retain(|record| record.address != address);
        }
        TerminalChange::Foreground(foreground) => record.foreground = foreground,
        TerminalChange::Labels { labels, .. } => record.labels = labels,
        TerminalChange::Lost(_) => {
            record.pid = None;
            record.foreground = None;
        }
        TerminalChange::Size { cols, rows } => (record.cols, record.rows) = (cols, rows),
        TerminalChange::Status { status, .. } => record.status = status,
        TerminalChange::Title(title) => {
            record.title = title;
            return false;
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
#[path = "stream_tests.rs"]
mod tests;
