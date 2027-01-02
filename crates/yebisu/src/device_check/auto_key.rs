//! This installation's key: the line yebisu shows and copies, and the item in
//! the Keychain behind it. What goes into the record is a comparison, a length or
//! a digest that means nothing outside this session: no key, no comment (it
//! holds the iPad's name) or its length, and no team.
use super::{Finding, Label, files, judged, later, native, refuse};
use crate::{Error, Result, app::Smoke, settings::key_ops::Provider};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui::Context;
use sha2::{Digest as _, Sha256};
use std::{
    path::Path,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use yebisu_check::event::{Event, Stamped};

/// The tag of the key item (`key_ops::provider::IDENTITY`).
const TAG: &str = "herdr-ssh";
const KIND: &str = "ecdsa-sha2-nistp256";
/// The old app's public key, which the owner copies once.
const OLD_KEY: &str = "old-key.pub";
/// This installation's own, for the Mac.
const OWN_KEY: &str = "key.pub";
/// The session and the mark of the key when a gesture began that could replace it.
static BEFORE: Mutex<Option<(String, String)>> = Mutex::new(None);
/// The key owner has read the key and the sheet shows it within this time.
pub(super) const READ: Duration = Duration::from_secs(10);

/// The key item as the Keychain describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::device_check) struct KeyItem {
    /// It lives in the Secure Enclave.
    pub(in crate::device_check) enclave: bool,
    /// The system handed out the private half.
    pub(in crate::device_check) exportable: bool,
    /// The public half, as 65 bytes.
    pub(in crate::device_check) public: Vec<u8>,
    /// The access group behind the team's prefix.
    pub(in crate::device_check) group: String,
}

/// A line of `authorized_keys`, or a public key file.
#[derive(Debug, PartialEq, Eq)]
struct Parsed<'a> {
    restricted: bool,
    kind: &'a str,
    /// The point inside the blob.
    point: Vec<u8>,
    blob: Vec<u8>,
    comment: &'a str,
}

/// The fields of an SSH public key blob: each with its length before it.
fn strings(mut blob: &[u8]) -> Option<Vec<&[u8]>> {
    let mut found = Vec::new();
    while !blob.is_empty() {
        let (length, rest) = blob.split_first_chunk::<4>()?;
        let length = usize::try_from(u32::from_be_bytes(*length)).ok()?;
        let (one, rest) = rest.split_at_checked(length)?;
        found.push(one);
        blob = rest;
    }
    Some(found)
}

/// Reads one line with a P-256 key. The blob has to say the same kind as the
/// line, and its point has to lie on the curve.
fn parse(line: &str) -> Result<Parsed<'_>> {
    if line.trim_end_matches('\n').contains(['\n', '\r']) {
        return refuse("more than one line");
    }
    let line = line.trim_end_matches('\n');
    let (restricted, rest) = match line.strip_prefix("restrict ") {
        Some(rest) => (true, rest),
        None => (false, line),
    };
    let mut parts = rest.splitn(3, ' ');
    let (Some(kind), Some(encoded)) = (parts.next(), parts.next()) else {
        return refuse("no public key");
    };
    if kind != KIND {
        return refuse("the key is of another type");
    }
    let blob = STANDARD
        .decode(encoded)
        .map_err(|_| Error::DeviceCheck("the key is not base64".into()))?;
    let point = match strings(&blob).as_deref() {
        Some([named, curve, point]) if *named == KIND.as_bytes() && *curve == b"nistp256" => {
            point.to_vec()
        }
        _ => return refuse("the blob is of another type"),
    };
    if p256::PublicKey::from_sec1_bytes(&point).is_err() {
        return refuse("the blob has no point of P-256");
    }
    Ok(Parsed {
        restricted,
        kind,
        point,
        blob,
        comment: parts.next().unwrap_or_default(),
    })
}

/// What `ssh-keygen -lf` prints for the key.
fn fingerprint(blob: &[u8]) -> String {
    let digest = STANDARD.encode(Sha256::digest(blob));
    format!("SHA256:{}", digest.trim_end_matches('='))
}

/// Tells two readings of one session apart and says nothing anywhere else.
pub(super) fn mark(session: &str, blob: &[u8]) -> String {
    let digest = Sha256::new()
        .chain_update(session.as_bytes())
        .chain_update(blob)
        .finalize();
    digest
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// What a check about the key is told.
struct Reading {
    line: std::result::Result<String, String>,
    /// It came from a test's provider.
    injected: bool,
    item: Result<Option<KeyItem>>,
}

fn reading(provider: &dyn Provider) -> Reading {
    let line = provider
        .read_or_initialize()
        .map_err(|why| format!("{why:?}"))
        .and_then(|line| crate::keys::authorized_line(&line).map_err(|error| error.to_string()));
    Reading {
        line,
        injected: provider.injected(),
        item: native::key_item(TAG),
    }
}

pub(super) fn start(app: &mut Smoke, label: Label, cx: &mut Context<Smoke>) -> Result<()> {
    let provider = app.settings.as_ref().map(|host| host.keys.provider());
    let Some(provider) = provider else {
        label.record(Finding::Open("yebisu keeps no key here".into()));
        return Ok(());
    };
    match label.name.as_str() {
        "key_copied" => copied(label, provider, cx),
        "old_key" => old_key(label, provider, cx),
        "key_same" => again(label, provider, cx),
        _ => {
            let place = label.turn.place.clone();
            let name = label.name.clone();
            later(label, cx, move || {
                about(&name, &reading(&*provider), place.as_deref())
            });
        }
    }
    Ok(())
}

fn about(name: &str, reading: &Reading, place: Option<&files::Place>) -> Finding {
    let session = place.map(session_of).unwrap_or_default();
    let old = || {
        let place = place.ok_or("no session runs")?;
        std::fs::read_to_string(place.dir.join(OLD_KEY)).map_err(|_| "no old key was copied yet")
    };
    match name {
        "key_file" => file(reading, place),
        "key_line" => line(reading, &session),
        "key_comment" => comment(reading),
        "key_enclave" => enclave(reading),
        "key_group" => group(reading),
        "key_mark" => match marked(reading, &session) {
            Ok(now) => {
                *BEFORE.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some((session, now.clone()));
                Finding::Good(format!("mark {now}"))
            }
            Err(why) => why,
        },
        "key_kept" => {
            let before = BEFORE.lock().unwrap_or_else(PoisonError::into_inner);
            let before = before.as_ref().filter(|(of, _)| *of == session);
            kept(reading, &session, before.map(|(_, mark)| mark.as_str()))
        }
        "key_apart" => match old() {
            Ok(old) => apart(reading, &old),
            Err(why) => Finding::Open(why.into()),
        },
        name => Finding::Bad(format!("no check {name}")),
    }
}

/// Reads the key once more and looks for the first reading in the record.
fn again(label: Label, provider: Arc<dyn Provider>, cx: &mut Context<Smoke>) {
    let Some(place) = label.turn.place.clone() else {
        return label.record(Finding::Open("no session runs".into()));
    };
    let executor = cx.background_executor().clone();
    cx.background_executor()
        .spawn(async move {
            let found = match place.when_written(&executor).await {
                Ok(events) => same(&reading(&*provider), &session_of(&place), &events),
                Err(error) => Finding::Bad(error.to_string()),
            };
            label.record(found);
        })
        .detach();
}

fn session_of(place: &files::Place) -> String {
    let name = place.dir.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// The line and the key item of this installation, or why they say nothing.
fn own<'a>(reading: &'a Reading) -> std::result::Result<(Parsed<'a>, &'a KeyItem), Finding> {
    if reading.injected {
        return Err(Finding::Bad("the key comes from a test".into()));
    }
    let line = reading
        .line
        .as_ref()
        .map_err(|why| Finding::Bad(format!("the key could not be read: {why}")))?;
    let parsed = parse(line).map_err(|error| Finding::Bad(error.to_string()))?;
    match &reading.item {
        Ok(Some(item)) => Ok((parsed, item)),
        Ok(None) => Err(Finding::Bad("the Keychain has no such key".into())),
        Err(error) => Err(Finding::Bad(error.to_string())),
    }
}

/// The line goes into the session's folder, where the Mac compares it with the one
/// that the prepared host accepts. It is public, and it stays in `target/`.
fn file(reading: &Reading, place: Option<&files::Place>) -> Finding {
    let Some(place) = place else {
        return Finding::Open("no session runs".into());
    };
    // The host lets in whoever has the key of this line.
    let checked = line(reading, "");
    let (true, Ok(line)) = (checked.is_good(), &reading.line) else {
        return checked;
    };
    let text = format!("{}\n", line.trim_end());
    match std::fs::write(place.dir.join(OWN_KEY), text) {
        Ok(()) => Finding::Good(format!("written as {OWN_KEY}")),
        Err(error) => Finding::Bad(format!("the line was not written: {}", error.kind())),
    }
}

/// The line is a restricted P-256 key whose public half is the one in the
/// Keychain.
fn line(reading: &Reading, session: &str) -> Finding {
    match own(reading) {
        Err(why) => why,
        Ok((parsed, _)) if !parsed.restricted => Finding::Bad("the line is not restricted".into()),
        Ok((parsed, item)) if parsed.point != item.public => {
            Finding::Bad("the line is of another key than the Keychain's".into())
        }
        Ok((parsed, _)) => Finding::Good(format!(
            "restrict {}, {} bytes, mark {}",
            parsed.kind,
            parsed.blob.len(),
            mark(session, &parsed.blob)
        )),
    }
}

/// `yebisu`, or that with the device's name in letters that SSH takes.
fn comment(reading: &Reading) -> Finding {
    let (parsed, _) = match own(reading) {
        Ok(own) => own,
        Err(why) => return why,
    };
    let safe = |name: &str| {
        !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-._".contains(&byte))
    };
    match parsed.comment.strip_prefix("yebisu") {
        Some("") => Finding::Good("the comment is yebisu".into()),
        // How long the name is says something of it.
        Some(rest) if rest.strip_prefix('-').is_some_and(safe) => {
            Finding::Good("the comment is yebisu- and a name in letters that SSH takes".into())
        }
        _ => Finding::Bad("the comment is another one".into()),
    }
}

/// The private half is the Secure Enclave's, which gives it to nobody. In a
/// Simulator it is a software key, and this fails.
fn enclave(reading: &Reading) -> Finding {
    match own(reading) {
        Err(why) => why,
        Ok((_, item)) if !item.enclave => Finding::Bad("the key is a software key".into()),
        Ok((_, item)) if item.exportable => Finding::Bad("the private half was handed out".into()),
        Ok((parsed, item)) => judged(
            parsed.point == item.public,
            if parsed.point == item.public {
                "a Secure Enclave key, which is not handed out, behind the shown line"
            } else {
                "the line is of another key than the Keychain's"
            },
        ),
    }
}

/// The item lies in the one group that is the app's own.
fn group(reading: &Reading) -> Finding {
    match own(reading) {
        Err(why) => why,
        Ok((_, item)) => judged(
            item.group == super::BUNDLE_ID,
            if item.group == super::BUNDLE_ID {
                format!("the key is in the team's group {}", super::BUNDLE_ID)
            } else {
                "the key is in another group".to_owned()
            },
        ),
    }
}

/// yebisu's key is none of the old app's.
fn apart(reading: &Reading, old: &str) -> Finding {
    let old = match parse(old) {
        Ok(old) => old,
        Err(error) => return Finding::Bad(format!("the old key: {error}")),
    };
    match own(reading) {
        Err(why) => why,
        Ok((own, _)) => judged(
            own.blob != old.blob,
            if own.blob == old.blob {
                "both apps have the same key"
            } else {
                "two P-256 keys, and they differ"
            },
        ),
    }
}

/// The key is the one that was read first in this session, in a process before
/// this one.
fn same(reading: &Reading, session: &str, events: &[Stamped]) -> Finding {
    let now = match line(reading, session) {
        Finding::Good(now) => now,
        why => return why,
    };
    let first = events.iter().position(
        |event| matches!(&event.event, Event::Auto { name, ok: true, .. } if name == "key_line"),
    );
    let Some(first) = first else {
        return Finding::Open("the key was not read before".into());
    };
    let Event::Auto { detail, .. } = &events[first].event else {
        return Finding::Open("the key was not read before".into());
    };
    let again = events[first..]
        .iter()
        .any(|event| matches!(event.event, Event::Launch { .. }));
    if *detail != now {
        return Finding::Bad("the key is another one than at the beginning".into());
    }
    if !again {
        return Finding::Open("the app was not started again since the first reading".into());
    }
    Finding::Good("the same key before and after the app was started again".into())
}

/// The mark of the key behind the line that yebisu shows. Where that key lies is for
/// `key_line` to say.
fn marked(reading: &Reading, session: &str) -> std::result::Result<String, Finding> {
    let line = reading
        .line
        .as_ref()
        .map_err(|why| Finding::Bad(format!("the key could not be read: {why}")))?;
    let parsed = parse(line).map_err(|error| Finding::Bad(error.to_string()))?;
    Ok(mark(session, &parsed.blob))
}

/// The key is still the one that `key_mark` read in this process.
fn kept(reading: &Reading, session: &str, before: Option<&str>) -> Finding {
    match (marked(reading, session), before) {
        (_, None) => Finding::Open("the key was not read before".into()),
        (Err(why), _) => why,
        (Ok(now), Some(before)) => judged(
            now == before,
            if now == before {
                "the same key as before"
            } else {
                "the key is another one than before"
            },
        ),
    }
}

/// Copies the line as the button of the Add host sheet does, once the key owner
/// has read it, and reads yebisu's own pasteboard back.
fn copied(label: Label, provider: Arc<dyn Provider>, cx: &mut Context<Smoke>) {
    cx.spawn(async move |weak, cx| {
        let end = super::super::tap::now() + READ;
        let read = loop {
            // What is on the pasteboard then belongs to the next gesture.
            if label.turn.over() {
                return;
            }
            let read = weak.update(cx, |app, cx| {
                let line = app.settings.as_ref()?.keys.line()?.to_owned();
                app.copy_device_key(cx)
                    .then(|| (line, cx.read_from_clipboard().and_then(|item| item.text())))
            });
            match read {
                Err(_) => return,
                Ok(Some(read)) => break Some(read),
                Ok(None) if super::super::tap::now() >= end => break None,
                Ok(None) => {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                }
            }
        };
        let Some((line, back)) = read else {
            return label.record(Finding::Bad("yebisu copied no line".into()));
        };
        let found = cx
            .background_executor()
            .spawn(async move { round_trip(&reading(&*provider), &line, back.as_deref()) })
            .await;
        label.record(found);
    })
    .detach();
}

/// The pasteboard holds the whole line that yebisu has, not the one cut for the
/// screen, and it is this installation's restricted key.
fn round_trip(reading: &Reading, line: &str, back: Option<&str>) -> Finding {
    let Some(back) = back else {
        return Finding::Bad("the pasteboard has no text".into());
    };
    if back != line {
        // It may be the owner's: nothing is said of it.
        return Finding::Bad("the pasteboard has another text than the whole line".into());
    }
    let (own, item) = match own(reading) {
        Ok(own) => own,
        Err(why) => return why,
    };
    match parse(back) {
        Ok(parsed) if parsed == own && parsed.restricted && parsed.point == item.public => {
            Finding::Good(format!(
                "the whole line, restrict {KIND}, the key in the Keychain"
            ))
        }
        Ok(_) => Finding::Bad("the copied line is of another key".into()),
        Err(error) => Finding::Bad(error.to_string()),
    }
}

/// Takes the old app's public key from the pasteboard, where the owner put it.
/// iPadOS asks him whether yebisu may read that. The line goes into the
/// session's directory and nowhere else.
fn old_key(label: Label, provider: Arc<dyn Provider>, cx: &mut Context<Smoke>) {
    let Some(place) = label.turn.place.clone() else {
        return label.record(Finding::Open("no session runs".into()));
    };
    let text = cx.read_from_clipboard().and_then(|item| item.text());
    later(label, cx, move || {
        take_old_key(&reading(&*provider), text.as_deref(), &place.dir)
    });
}

fn take_old_key(reading: &Reading, text: Option<&str>, dir: &Path) -> Finding {
    let Some(text) = text else {
        return Finding::Open("the pasteboard has no text".into());
    };
    let old = match parse(text.trim()) {
        Ok(old) => old,
        Err(error) => return Finding::Open(format!("that is no key of the old app: {error}")),
    };
    let own = reading
        .line
        .as_deref()
        .ok()
        .and_then(|line| parse(line).ok());
    if own.is_some_and(|own| own.blob == old.blob) {
        return Finding::Open("that is yebisu's own key".into());
    }
    match std::fs::write(dir.join(OLD_KEY), format!("{}\n", text.trim())) {
        Ok(()) => Finding::Good(fingerprint(&old.blob)),
        Err(error) => Finding::Bad(error.to_string()),
    }
}

#[cfg(test)]
#[path = "auto_key_tests.rs"]
pub(in crate::device_check) mod tests;
