//! Which hosts took part, and what they said of themselves.
use super::{Files, Finding, bad, of_one_process, open, rows};
use crate::event::{Event, Kind, Stamped, chord};

/// Only the four practice hosts have a name in the record.
pub(super) fn is_name(of: &str) -> bool {
    rows::kind_of(of).is_some()
}

/// `h1=ctrl-a`: this host, started with this prefix.
pub(super) fn is_prefix(of: &str) -> bool {
    of.split_once('=')
        .is_some_and(|(host, prefix)| is_name(host) && !prefix.is_empty())
}

struct Greeting<'a> {
    kind: Kind,
    version: &'a str,
    generation: u32,
    codecs: &'a [String],
    methods: &'a [String],
}

fn greeting<'a>(files: &Files<'a>, wanted: &str) -> Result<Greeting<'a>, Finding> {
    let found = files
        .events
        .iter()
        .rev()
        .find_map(|event| match &event.event {
            Event::Hello {
                host,
                kind,
                version,
                generation,
                codecs,
                methods,
            } if host == wanted => Some(Greeting {
                kind: *kind,
                version,
                generation: *generation,
                codecs,
                methods,
            }),
            _ => None,
        });
    let Some(found) = found else {
        return open(format!("{wanted} was never connected"));
    };
    if rows::kind_of(wanted) != Some(found.kind) {
        return bad(format!("{wanted} says it is {}", rows::named(found.kind)));
    }
    Ok(found)
}

/// The version and the protocol the connected practice host named, and for
/// Herdr 1 the codecs.
pub(super) fn hello(files: &Files<'_>, host: &str) -> Finding {
    Finding::of(greeting(files, host).and_then(|found| {
        if found.version.is_empty() {
            return bad(format!("{host} named no version"));
        }
        let kind = rows::named(found.kind);
        let (version, generation) = (found.version, found.generation);
        let said = format!("practice host {host}: {kind} {version}, protocol {generation}");
        if found.kind == Kind::Herdr2 {
            return Ok(said);
        }
        if found.codecs.is_empty() {
            return bad(format!("{host} named no codec"));
        }
        Ok(format!("{said}, codecs {}", found.codecs.join(", ")))
    }))
}

/// Whether the host offers the search that Find needs.
pub(super) fn search(files: &Files<'_>, host: &str) -> Finding {
    Finding::of(greeting(files, host).and_then(|found| {
        let offered = found
            .methods
            .iter()
            .any(|method| method == "pane.copy_search");
        let said = format!(
            "{host} offers pane.copy_search: {}",
            if offered { "yes" } else { "no" }
        );
        if offered { Ok(said) } else { bad(said) }
    }))
}

/// The prefix yebisu applied for the host is the one in the host's own
/// configuration. Where it was last shown says so.
pub(super) fn prefix(files: &Files<'_>, of: &str) -> Finding {
    let Some((host, wanted)) = of.split_once('=') else {
        return Finding::Bad(format!("no prefix in {of}"));
    };
    let running = files.attempts();
    let header = running
        .iter()
        .rev()
        .filter(|attempt| attempt.gesture.id == files.gesture)
        .filter_map(|attempt| attempt.header)
        .find(|header| header.host == host);
    Finding::of(match header {
        None => open(format!("{host} was not on the screen")),
        Some(header) => match (header.prefix.as_deref(), header.prefix_from.as_deref()) {
            (Some(found), Some("host")) if chord(found) == chord(wanted) => {
                Ok(format!("{host}: {found}, from the host's configuration"))
            }
            (found, from) => bad(format!(
                "{host}: {} ({}), not {wanted} of the host",
                found.unwrap_or("unknown"),
                from.unwrap_or("?")
            )),
        },
    })
}

/// Every address dialed while the gestures about these items ran was one of a
/// practice host.
pub(super) fn only_practice(files: &Files<'_>, of: &str) -> Finding {
    dialed(files, of, |others| {
        bad(format!("{others} dials of another host"))
    })
}

/// The same where the prepared host may take part too. A record from before the app
/// knew it from any other leaves another dial open.
pub(super) fn only_prepared(files: &Files<'_>, of: &str) -> Finding {
    if count(files.events, "dialed.prepared").is_some() {
        return only_practice(files, of);
    }
    dialed(files, of, |others| {
        open(format!(
            "{others} dials of a host that is no practice host: only the prepared host may be that"
        ))
    })
}

fn count(events: &[Stamped], key: &str) -> Option<u64> {
    let counts = events.iter().rev();
    counts
        .filter_map(|event| match &event.event {
            Event::Screen { key: named, value } if named == key => value.as_u64(),
            _ => None,
        })
        .next()
}

fn dialed(files: &Files<'_>, of: &str, others: fn(u64) -> Result<String, Finding>) -> Finding {
    Finding::of(files.about(of).and_then(|attempts| {
        let mut strangers = 0;
        for attempt in &attempts {
            let first = attempt.before.len() + attempt.turn.len() - attempt.all.len();
            let (before, all) = (&files.events[..first], attempt.all);
            let so_far = &files.events[..first + all.len()];
            let Some(practice) = count(so_far, "dialed.practice") else {
                return open("no dial was counted");
            };
            if practice == 0 {
                return open("no practice host was dialed");
            }
            // A new process counts from the beginning.
            let mut known = count(of_one_process(before), "dialed.other").unwrap_or(0);
            for event in all {
                match &event.event {
                    Event::Launch { .. } => known = 0,
                    Event::Screen { key, value } if key == "dialed.other" => {
                        let now = value.as_u64().unwrap_or(0);
                        strangers += now.saturating_sub(known);
                        known = now;
                    }
                    _ => {}
                }
            }
            let shown = all.iter().find_map(|event| match &event.event {
                Event::Frame { host, .. } if rows::kind_of(host).is_none() => Some(event.seq),
                _ => None,
            });
            if let Some(seq) = shown {
                return bad(format!(
                    "{}: another host was on the screen (event {seq})",
                    attempt.name()
                ));
            }
        }
        if strangers > 0 {
            return others(strangers);
        }
        Ok(format!(
            "{} attempts, no address but those of practice hosts",
            attempts.len()
        ))
    }))
}
