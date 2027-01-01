//! What happened in the gesture that asks, while the app did it alone: key
//! reports that are switched, a large image that is pasted, sessions that are
//! opened one after the other.
use super::{Attempt, Files, Finding, Found, bad, open, rows};
use crate::event::{Event, KeyPhase, Received};

/// The attempt that runs, or why there is none to look at.
fn running<'a>(files: &Files<'a>) -> Result<Attempt<'a>, Finding> {
    let mut attempts = files.attempts();
    let at = attempts.iter().rposition(|a| a.gesture.id == files.gesture);
    match at {
        Some(at) => Ok(attempts.swap_remove(at)),
        None => open("the gesture is not in the record yet"),
    }
}

pub(super) fn is_host(of: &str) -> bool {
    rows::kind_of(of).is_some()
}

/// The program's key reports went on, off and on again, or the other way; the app
/// followed each time, and the key it then sent came with its press always and
/// with its release only while they were on.
pub(super) fn reports(files: &Files<'_>, wanted: &str) -> Finding {
    Finding::of(running(files).and_then(|running| follow(&running, wanted)))
}

fn follow(running: &Attempt<'_>, wanted: &str) -> Found {
    let turn = running.turn;
    let switched: Vec<(usize, bool)> = turn
        .iter()
        .enumerate()
        .filter_map(|(index, event)| match &event.event {
            Event::Host { host, did, .. } if host == wanted => match did.as_str() {
                "report_keys" => Some((index, true)),
                "report_keys off" => Some((index, false)),
                _ => None,
            },
            _ => None,
        })
        .collect();
    let (on, off) = (
        switched.iter().any(|(_, on)| *on),
        switched.iter().any(|(_, on)| !*on),
    );
    if !(on && off) {
        return open("the key reports were not switched both ways yet");
    }
    for (number, (index, on)) in switched.iter().enumerate() {
        let end = switched
            .get(number + 1)
            .map_or(turn.len(), |(next, _)| *next);
        let part = &turn[*index..end];
        let named = if *on { "on" } else { "off" };
        let last = part.iter().rev().find_map(|event| match &event.event {
            Event::Screen { key, value } if key == "mode.report_keys" => value.as_bool(),
            _ => None,
        });
        let before = running
            .before
            .iter()
            .chain(&turn[..*index])
            .rev()
            .find_map(|event| match &event.event {
                Event::Screen { key, value } if key == "mode.report_keys" => value.as_bool(),
                _ => None,
            });
        if last.or(before).unwrap_or(false) != *on {
            return open(format!(
                "the app did not follow {named} (switch {})",
                number + 1
            ));
        }
        let keys = |wanted: KeyPhase| {
            let keys = part.iter().filter(|event| {
                matches!(&event.event, Event::Received { what: Received::Key { phase, .. }, .. }
                    if *phase == wanted)
            });
            keys.count()
        };
        let (down, up) = (keys(KeyPhase::Down), keys(KeyPhase::Up));
        if down == 0 {
            return open(format!("no key arrived while the reports were {named}"));
        }
        if (up > 0) != *on || down > 1 {
            return bad(format!(
                "{down} presses and {up} releases while the reports were {named}"
            ));
        }
    }
    Ok(format!(
        "{} switches, each followed, and releases only while on",
        switched.len()
    ))
}

/// Limits of the steps about large images (docs/device-check.md, P8 5).
const LARGE: u64 = 16 * 1024 * 1024;
const LARGEST: u64 = 128 * 1024 * 1024;
const PIXELS: u64 = 64 * 1024 * 1024;

fn size(of: &str) -> Option<(u64, u64)> {
    let (width, height) = of.split_once('x')?;
    Some((width.parse().ok()?, height.parse().ok()?)).filter(|(w, h)| *w > 0 && *h > 0)
}

/// `2600x2600`: the picture that the session made.
pub(super) fn is_size(of: &str) -> bool {
    size(of).is_some()
}

/// What yebisu read from the pasteboard was the large picture.
pub(super) fn image_read(files: &Files<'_>, of: &str) -> Finding {
    Finding::of(running(files).and_then(|running| {
        let (width, height) = size(of).ok_or_else(|| Finding::Bad(format!("{of} is no size")))?;
        let read = running.turn.iter().find_map(|event| match &event.event {
            Event::PasteboardRead { got: Some(got), .. } => Some(got),
            _ => None,
        });
        let Some(read) = read else {
            return open("yebisu did not read the pasteboard yet");
        };
        let said = format!(
            "{} of {} bytes, {} pixels",
            read.kind,
            read.size,
            width * height
        );
        if read.kind != "image" || read.size <= LARGE || read.size >= LARGEST {
            return bad(said);
        }
        if width * height >= PIXELS {
            return bad(format!("{said}, which are too many"));
        }
        Ok(said)
    }))
}

/// What the host received is smaller than the picture, in bytes and in pixels.
pub(super) fn image_sent(files: &Files<'_>, of: &str) -> Finding {
    Finding::of(running(files).and_then(|running| {
        let (width, height) = size(of).ok_or_else(|| Finding::Bad(format!("{of} is no size")))?;
        let images: Vec<(u64, u64, u64)> = running
            .turn
            .iter()
            .filter_map(|event| match &event.event {
                Event::Received {
                    what:
                        Received::Image {
                            bytes,
                            width,
                            height,
                        },
                    ..
                } => Some((*bytes, u64::from(*width), u64::from(*height))),
                _ => None,
            })
            .collect();
        match images.as_slice() {
            [] => open("no image arrived yet"),
            [(bytes, wide, high)] => {
                let said = format!("{bytes} bytes, {wide} x {high} pixels");
                let fits = (1..=LARGE).contains(bytes) && wide * high > 0;
                if fits && wide * high < width * height {
                    Ok(said)
                } else {
                    bad(said)
                }
            }
            more => bad(format!("{} images arrived", more.len())),
        }
    }))
}

/// A warning of a session that refuses input.
const WARNINGS: [&str; 3] = ["tap terminal", "input paused", "typing is paused"];
/// A session is healthy this long after its terminal was painted.
const READY_MS: u64 = 2000;
/// It is looked at for at least this long then.
const LOOKED_MS: u64 = 1000;

/// `h1,h2,h1b`: the sessions in the order they are opened.
pub(super) fn are_hosts(of: &str) -> bool {
    !of.is_empty() && of.split(',').all(is_host)
}

/// No status of a session that was just opened asks for a tap.
pub(super) fn quiet(files: &Files<'_>, of: &str) -> Finding {
    Finding::of(running(files).and_then(|running| {
        let turn = running.turn;
        let refused = turn.iter().find(|event| match &event.event {
            Event::Mark { .. } | Event::Discard { .. } => true,
            Event::Commit { accepted, .. } => !accepted,
            _ => false,
        });
        if let Some(refused) = refused {
            return open(format!("something was composed or refused (event {})", refused.seq));
        }
        let mut from = 0;
        let hosts: Vec<&str> = of.split(',').collect();
        let mut begun = Vec::new();
        for host in &hosts {
            let shown = turn[from..].iter().position(|event| {
                matches!(&event.event, Event::Frame { host: at, kept: false, .. } if at == host)
            });
            let Some(shown) = shown else {
                return open(format!("{host} was not on the screen yet"));
            };
            from += shown;
            begun.push(from);
        }
        for (number, (host, at)) in hosts.iter().zip(&begun).enumerate() {
            let ready = turn[*at].ms + READY_MS;
            let next = begun.get(number + 1).copied();
            // What is painted while the next one opens is the next one's.
            let end = next.map_or(turn.len(), |next| {
                turn[..next].iter().rposition(|e| matches!(&e.event, Event::Screen { key, .. } if key == "dialed.practice")).unwrap_or(next)
            });
            let last = turn[..end].last().map_or(0, |event| event.ms);
            if last < ready + LOOKED_MS {
                return open(format!("{host} was not on the screen for long enough"));
            }
            for part in ["status_line", "status_detail", "status_selection"] {
                let told = running.before.iter().chain(&turn[..end]);
                let mut told = told.filter_map(|event| match &event.event {
                    Event::Drawn { part: named, text, .. } if named == part => {
                        Some((event.ms, text.as_deref().unwrap_or_default().to_lowercase()))
                    }
                    _ => None,
                }).peekable();
                // What stood there when it was ready, and all that came after.
                while let Some((_, text)) = told.next() {
                    let replaced = told.peek().is_some_and(|(next, _)| *next <= ready);
                    if !replaced && let Some(warning) = WARNINGS.iter().find(|w| text.contains(**w)) {
                        return bad(format!("{host}: the status says {warning:?}"));
                    }
                }
            }
        }
        Ok(format!("{} new sessions without a warning", hosts.len()))
    }))
}
