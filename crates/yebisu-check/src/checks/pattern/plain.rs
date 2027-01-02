//! Patterns that one event alone answers.
use super::{Pattern, touched::named};
use crate::{
    checks::Seen,
    event::{Event, KeyPhase, Origin, Outcome, Received, WITHHELD, base, chord},
};
use std::collections::BTreeMap;

/// A pattern about a key-up means the key, whatever modifiers are still held.
fn same_key(wanted: &str, phase: Option<KeyPhase>, found: &str) -> bool {
    let (wanted, found) = (chord(wanted), chord(found));
    if base(&wanted) == "*" {
        return wanted.strip_suffix('*') == found.strip_suffix(base(&found));
    }
    wanted == found || (phase == Some(KeyPhase::Up) && base(&wanted) == base(&found))
}

fn fits<T: PartialEq>(wanted: Option<&T>, found: &T) -> bool {
    wanted.is_none_or(|wanted| wanted == found)
}

/// The same for what an event need not know: then it does not fit.
fn known<T: PartialEq>(wanted: Option<&T>, found: Option<&T>) -> bool {
    wanted.is_none() || wanted == found
}

/// Whether the pasteboard's types, as UIKit names them, are those of an image alone.
fn is_an_image(types: &[String]) -> bool {
    let named = |parts: &[&str]| {
        types
            .iter()
            .any(|name| parts.iter().any(|part| name.contains(part)))
    };
    named(&["png", "jpeg", "heic", "tiff", "image"]) && !named(&["text", "rtf", "html", "url"])
}

/// Frames, compared with the link generation their host had when they were
/// painted.
pub(super) fn frames(seen: &Seen<'_>, pattern: &Pattern, current: Option<bool>) -> Vec<usize> {
    let mut links: BTreeMap<&str, u64> = BTreeMap::new();
    let mut found = Vec::new();
    let all = seen.before.iter().map(|event| (None, event));
    let gesture = seen.events.iter().enumerate();
    for (index, stamped) in all.chain(gesture.map(|(index, event)| (Some(index), event))) {
        match &stamped.event {
            Event::Link {
                host, generation, ..
            } => {
                links.insert(host, *generation);
            }
            Event::Frame {
                host, generation, ..
            } => {
                let now = links.get(host.as_str()).map(|now| now == generation);
                if let Some(index) = index
                    && known(current.as_ref(), now.as_ref())
                    && is(pattern, &stamped.event, seen.is_guessing())
                {
                    found.push(index);
                }
            }
            _ => {}
        }
    }
    found
}

/// Whether `event` is what `pattern` names. When `guessing`, a withheld text is
/// the one that is asked for.
pub(super) fn is(pattern: &Pattern, event: &Event, guessing: bool) -> bool {
    let hidden = |text: Option<&String>| guessing && text.is_some_and(|text| text == WITHHELD);
    match (pattern, event) {
        (Pattern::Start, Event::Gesture { .. })
        | (Pattern::AnyInput, Event::Received { .. })
        | (Pattern::AnyRequest, Event::Request { .. }) => true,
        (
            Pattern::Marked {
                field,
                contains,
                text: whole,
                refused_too,
                retired,
                at: offset,
            },
            Event::Mark {
                field: at,
                text,
                accepted,
                retired: old,
                at: begins,
                ..
            },
        ) => {
            !text.is_empty()
                && (*accepted || *refused_too)
                && fits(retired.as_ref(), old)
                && known(offset.as_ref(), begins.as_ref())
                && fits(field.as_ref(), at)
                && contains.as_ref().is_none_or(|part| text.contains(part))
                && fits(whole.as_ref(), text)
        }
        (
            Pattern::Committed {
                field,
                via,
                refused_too,
                retired,
            },
            Event::Commit {
                field: at,
                text,
                composing,
                accepted,
                via: by,
                retired: old,
                ..
            },
        ) => {
            !text.is_empty()
                && (*composing || retired.is_some())
                && (*accepted || *refused_too)
                && fits(field.as_ref(), at)
                && known(via.as_ref(), by.as_ref())
                && fits(retired.as_ref(), old)
        }
        (Pattern::Discarded { field }, Event::Discard { field: at, .. }) => {
            fits(field.as_ref(), at)
        }
        (
            Pattern::Key {
                chord,
                phase,
                origin,
                command,
                usage,
                characters,
            },
            Event::Key {
                phase: now,
                chord: pressed,
                origin: from,
                outcome,
                usage: code,
                characters: typed,
            },
        ) => {
            same_key(chord, *phase, pressed)
                && fits(phase.as_ref(), now)
                && fits(origin.as_ref(), from)
                && command
                    .as_ref()
                    .is_none_or(|name| matches!(outcome, Outcome::Command(ran) if ran == name))
                && known(usage.as_ref(), code.as_ref())
                && known(characters.as_ref(), typed.as_ref())
        }
        (
            Pattern::AnyKey { origin, phase },
            Event::Key {
                phase: now,
                origin: from,
                ..
            },
        ) => origin == from && phase.unwrap_or(KeyPhase::Down) == *now,
        (
            Pattern::Received {
                at,
                text,
                bytes,
                link,
            },
            Event::Received {
                at: place,
                what,
                bytes: raw,
                link: over,
            },
        ) => {
            at.as_ref().is_none_or(|at| *at == place.to_string())
                && text
                    .as_ref()
                    .is_none_or(|text| matches!(what, Received::Text(got) if got == text))
                && bytes.as_ref().is_none_or(|wanted| {
                    let found = raw.as_ref();
                    found.is_some_and(|found| found.eq_ignore_ascii_case(wanted))
                })
                && known(link.as_ref(), over.as_ref())
        }
        (
            Pattern::KeyReceived { chord, phase },
            Event::Received {
                what:
                    Received::Key {
                        chord: pressed,
                        phase: now,
                    },
                ..
            },
        ) => {
            chord
                .as_ref()
                .is_none_or(|chord| same_key(chord, *phase, pressed))
                && fits(phase.as_ref(), now)
        }
        (Pattern::Pasted { text }, Event::Received { what, .. }) => {
            matches!(what, Received::Paste(got) if fits(text.as_ref(), got))
        }
        (Pattern::ImagePasted, Event::Received { what, .. }) => {
            matches!(what, Received::Image { .. })
        }
        (
            Pattern::Request {
                method,
                target,
                host,
                args,
            },
            Event::Request {
                method: called,
                target: on,
                host: at,
                args: given,
            },
        ) => {
            method == called
                && known(target.as_ref(), on.as_ref())
                && fits(host.as_ref(), at)
                && args
                    .iter()
                    .all(|(name, value)| given.get(name) == Some(value))
        }
        (
            Pattern::Host { did, host },
            Event::Host {
                did: done,
                host: at,
                ..
            },
        ) => did == done && fits(host.as_ref(), at),
        (
            Pattern::Focus {
                field,
                takes_text,
                responder,
            },
            Event::Focus {
                field: now,
                takes_text: takes,
                responder: view,
                ..
            },
        ) => {
            field == now
                && fits(takes_text.as_ref(), takes)
                && known(responder.as_ref(), view.as_ref())
        }
        (
            Pattern::Screen { key, value },
            Event::Screen {
                key: at,
                value: now,
            },
        ) => key == at && (fits(value.as_ref(), now) || (guessing && now == WITHHELD)),
        (
            Pattern::Modifiers {
                ctrl,
                alt,
                shift,
                cmd,
            },
            Event::Modifiers {
                ctrl: c,
                alt: a,
                shift: s,
                cmd: m,
                origin,
            },
        ) => {
            *origin == Some(Origin::Hardware)
                && [(ctrl, c), (alt, a), (shift, s), (cmd, m)]
                    .iter()
                    .all(|(wanted, held)| fits(wanted.as_ref(), held))
        }
        (Pattern::Reopened, Event::Reopened) => true,
        (
            Pattern::Round { what, over, left },
            Event::Round {
                what: asked,
                over: done,
                left: ahead,
                ..
            },
        ) => (what == "*" || what == asked) && over == done && fits(left.as_ref(), ahead),
        (
            Pattern::Keyboard {
                placement,
                hardware,
                language,
                ..
            },
            Event::Keyboard {
                placement: now,
                hardware: attached,
                language: speaks,
                ..
            },
        ) => {
            fits(placement.as_ref(), now)
                && fits(hardware.as_ref(), attached)
                && known(language.as_ref(), speaks.as_ref())
        }
        (Pattern::Lifecycle { phase }, Event::Lifecycle { phase: now, .. }) => phase == now,
        (
            Pattern::Link { state, host },
            Event::Link {
                state: now,
                host: at,
                ..
            },
        ) => state == now && fits(host.as_ref(), at),
        (Pattern::Selected, Event::Selection { text, range }) => text.is_some() && *range,
        (Pattern::Deselected, Event::Selection { text, .. }) => text.is_none(),
        (
            Pattern::Copied {
                text,
                own,
                image_only,
            },
            Event::Clipboard {
                text: now,
                own: wrote,
                types,
                ..
            },
        ) => {
            known(text.as_ref(), now.as_ref())
                && known(own.as_ref(), wrote.as_ref())
                && (!image_only || is_an_image(types))
        }
        (
            Pattern::Menu {
                name,
                picked,
                ended,
            },
            Event::Menu {
                name: opened,
                items,
                picked: entry,
                ended: why,
                ..
            },
        ) => {
            let there = match (picked, ended) {
                (_, Some(_)) => items.is_empty(),
                // A bar stays open behind a pick.
                (Some(_), None) => true,
                (None, None) => !items.is_empty() && entry.is_none(),
            };
            name == opened
                && there
                && known(picked.as_ref(), entry.as_ref())
                && known(ended.as_ref(), why.as_ref())
        }
        (Pattern::Answered { question }, Event::Answer { question: to, .. }) => question == to,
        (
            Pattern::Drawn {
                part,
                field,
                text,
                contains,
                on,
                gone,
            },
            Event::Drawn {
                part: name,
                field: at,
                text: now,
                on: lit,
                ..
            },
        ) => {
            named(part, name)
                && event.visible().is_none() == *gone
                && known(field.as_ref(), at.as_ref())
                && (hidden(now.as_ref())
                    || (known(text.as_ref(), now.as_ref())
                        && contains.as_ref().is_none_or(|part| {
                            let now = now.as_ref();
                            now.is_some_and(|now| now.contains(part))
                        })))
                && known(on.as_ref(), lit.as_ref())
        }
        (
            Pattern::Frame {
                host, kept, mark, ..
            },
            Event::Frame {
                host: at,
                kept: old,
                marks,
                ..
            },
        ) => {
            fits(host.as_ref(), at)
                && fits(kept.as_ref(), old)
                && mark.as_ref().is_none_or(|mark| marks.contains(mark))
        }
        (Pattern::Scrolled { by, host }, Event::Scrolled { by: who, at, .. }) => {
            fits(by.as_ref(), who) && fits(host.as_ref(), &at.host)
        }
        (
            Pattern::Opened {
                to,
                address,
                accepted,
            },
            Event::Opened {
                to: went,
                address: named,
                accepted: took,
            },
        ) => {
            fits(to.as_ref(), went)
                && (hidden(named.as_ref()) || known(address.as_ref(), named.as_ref()))
                && known(accepted.as_ref(), took.as_ref())
        }
        (Pattern::PasteboardRead { by, own }, Event::PasteboardRead { by: who, got }) => {
            let ours = got.as_ref().map(|got| got.own);
            fits(by.as_ref(), who) && known(own.as_ref(), ours.as_ref())
        }
        (Pattern::Log { code }, Event::Log { code: wrote, .. }) => named(code, wrote),
        (Pattern::Picture { by, part }, Event::Picture { by: who, parts, .. }) => {
            fits(by.as_ref(), who) && part.as_ref().is_none_or(|part| parts.contains(part))
        }
        _ => false,
    }
}
