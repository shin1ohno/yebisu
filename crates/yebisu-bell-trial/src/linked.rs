//! The second host of a schedule: a program of its own that has joined the hub,
//! reached over a way that can be broken, and the devices that others vouch for.

use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::time::{Instant, sleep, timeout};

use crate::blocking::blocking;
use crate::client::Call;
use crate::device::Device;
use crate::evidence::{Finding, LinkedFacts, Micros, Span};
use crate::program::{Launcher, Program, Sandbox};
use crate::schedule::{Break, Endorse, Stop};
use crate::way::{Passage, Way};
use crate::wire::frame::{Frame, b64, hex};
use crate::wire::keys::Key;
use crate::world::World;
use crate::{Error, Result};

pub const NAME: &str = "mini";
/// A satellite looks for its hub at least every few seconds, and a hub that
/// falls silent is given up after 12 s.
const BACK: Duration = Duration::from_secs(25);
/// For one command.
const PATIENCE: Duration = Duration::from_secs(10);

pub struct Linked {
    pub launcher: Launcher,
    pub program: tokio::sync::Mutex<Program>,
    pub way: Way,
    // Last, so that the directory outlives everything that writes into it.
    pub sandbox: Arc<Sandbox>,
}

/// What `status --json` says of a program that has started.
pub fn is_running(status: &str) -> bool {
    let status: Value = serde_json::from_str(status).unwrap_or_default();
    status["running"] == true
}

/// Runs a command that prints one JSON document.
async fn ask(launcher: &Launcher, words: &[&str]) -> Option<Value> {
    let words: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
    let mut command = launcher.command(&words);
    command.stdin(Stdio::null()).stderr(Stdio::null());
    let output = timeout(PATIENCE, command.output()).await.ok()?.ok()?;
    serde_json::from_slice(&output.stdout).ok()
}

impl Linked {
    /// Joins the hub with both commands, as a person does it, and starts.
    pub async fn join(world: &World, program: &Path, lifetime_ms: u64) -> Result<Self> {
        let (parent, keep) = world.sandbox.like();
        let sandbox = Arc::new(blocking(move || Sandbox::new(&parent, keep)).await?);
        let launcher = Launcher::new(program, &sandbox, &world.profile);
        let way = Way::to(world.program.lock().await.address()).await?;
        let made = {
            let (launcher, sandbox) = (launcher.clone(), sandbox.clone());
            let (profile, dial) = (world.profile.clone(), way.address);
            move || Program::linked(launcher, &sandbox, &profile, NAME, lifetime_ms, dial)
        };
        let linked = Self {
            program: tokio::sync::Mutex::new(blocking(made).await?),
            launcher,
            way,
            sandbox,
        };
        let words = ["link", "new", "--json"].map(str::to_owned);
        let mut offer = world
            .launcher
            .command(&words)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|source| Error::Start {
                what: "the link command",
                source,
            })?;
        let mut lines = BufReader::new(offer.stdout.take().ok_or(Error::Task)?).lines();
        let first = timeout(PATIENCE, lines.next_line()).await;
        let first = first
            .ok()
            .and_then(Result::ok)
            .flatten()
            .unwrap_or_default();
        let shown: Value = serde_json::from_str(&first).unwrap_or_default();
        let code = shown["code"]
            .as_str()
            .ok_or(Error::Shape("`link new --json`"))?;
        let joined = ask(&linked.launcher, &["join", code, "--json"]).await;
        let trusted = joined.and_then(|joined| joined["devices"].as_array().cloned());
        let _ = timeout(PATIENCE, offer.wait()).await;
        if trusted.is_none() {
            return Err(Error::Shape("`join CODE --json`"));
        }
        Ok(linked)
    }

    async fn says(&self, words: &[&str]) -> Option<Value> {
        ask(&self.launcher, words).await
    }
}

impl World {
    /// The second host joins, and its devices are those of the hub.
    pub async fn link(&self, program: &Path, lifetime_ms: u64) -> Result<()> {
        let from = self.book.now();
        let linked = Linked::join(self, program, lifetime_ms).await?;
        if self.linked.set(linked).is_err() {
            return Err(Error::Task);
        }
        self.book.with(|evidence| {
            evidence.linked = Some(LinkedFacts {
                name: NAME.to_owned(),
                ..LinkedFacts::default()
            });
        });
        self.disturbed(from);
        self.start_at(true).await?;
        let status = match self.linked.get() {
            Some(linked) => linked.says(&["status", "--json"]).await,
            None => None,
        };
        let id = status.and_then(|status| status["host"].as_str().map(str::to_owned));
        let id = id.ok_or(Error::Shape("`status --json` of the linked host"))?;
        let to = self.book.now();
        self.book.with(|evidence| {
            if let Some(linked) = &mut evidence.linked {
                linked.id = id;
            }
            for device in evidence.devices.iter_mut().filter(|one| !one.id.is_empty()) {
                device.there = Some(Span { from, to });
            }
        });
        self.reconnected().await;
        Ok(())
    }

    /// From now on the link cannot be relied on.
    pub fn disturbed(&self, from: Micros) {
        self.book.with(|evidence| {
            if let Some(linked) = &mut evidence.linked {
                linked.breaks.push(Span { from, to: u64::MAX });
            }
        });
    }

    /// Waits until both hosts call the link good, unless the way is broken.
    pub async fn reconnected(&self) {
        let Some(linked) = self.linked.get().filter(|linked| linked.way.is_open()) else {
            return;
        };
        let deadline = Instant::now() + BACK;
        let mut good = 0;
        while good < 2 {
            if Instant::now() > deadline {
                let text = "the two hosts did not find each other again";
                return self.book.find(Finding::fault("never_linked", None, text));
            }
            let status = linked.says(&["status", "--json"]).await.unwrap_or_default();
            let links = ask(&self.launcher, &["links", "--json"]).await;
            let links = links.unwrap_or_default();
            let is_up = status["hub"]["state"] == "connected" && links[0]["connected"] == true;
            // A link that was frozen can stand for a moment before what it held
            // back ends it.
            good = if is_up { good + 1 } else { 0 };
            sleep(Duration::from_millis(if is_up { 150 } else { 20 })).await;
        }
        let now = self.book.now();
        self.book.with(|evidence| {
            let Some(linked) = &mut evidence.linked else {
                return;
            };
            for broken in linked.breaks.iter_mut().filter(|span| span.to == u64::MAX) {
                broken.to = now;
            }
        });
        self.admit().await;
    }

    pub async fn break_link(&self, how: Break, after_ms: u64) {
        sleep(Duration::from_millis(after_ms)).await;
        let Some(linked) = self.linked.get() else {
            return;
        };
        match how {
            Break::Cut | Break::Freeze => {
                self.disturbed(self.book.now());
                linked.way.set(if how == Break::Cut {
                    Passage::Cut
                } else {
                    Passage::Frozen
                });
            }
            Break::Mend => {
                linked.way.set(Passage::Open);
                self.reconnected().await;
            }
        }
    }

    /// `by` vouches for `device`, or somebody pretends that it did.
    pub async fn endorse(&self, device: &str, by: &str, how: Endorse) -> Result<()> {
        let (new, known) = (self.device(device)?, self.device(by)?);
        if !self.is_paired(device) || !self.is_paired(by) {
            return Ok(());
        }
        let from = self.book.now();
        let bearer = known.bearer().await?;
        let client = known.client()?;
        if how == Endorse::Honest && known.presence.is_some() {
            self.shown(&new, &known, &bearer).await?;
        }
        let Some(signature) = signature(&new, &known, how)? else {
            return Ok(());
        };
        let body = json!({ "device": hex(&new.id()), "signature": b64(&signature) });
        let body = serde_json::to_vec(&body)?;
        let call = Call::post("/v1/endorse", body).bearer(Some(&bearer));
        let accepted = client.call(call).await?.is_success();
        let is_right = how == Endorse::Honest;
        if accepted && !is_right {
            let text = format!("the hub took a signature for {device} that was {how:?}");
            self.book.find(Finding::wrong("forged_voucher", None, text));
        }
        if !accepted && is_right {
            let text = format!("the hub refused the word of {by} for {device}");
            self.book
                .find(Finding::fault("voucher_refused", None, text));
        }
        if accepted && is_right {
            let span = Span { from, to: u64::MAX };
            self.book.with(|evidence| {
                if let Some(linked) = &mut evidence.linked {
                    linked
                        .vouched
                        .push((by.to_owned(), device.to_owned(), span));
                }
            });
            self.admit().await;
        }
        Ok(())
    }

    /// What the app shows before it asks for Face ID: exactly these keys.
    async fn shown(&self, new: &Device, known: &Device, bearer: &str) -> Result<()> {
        let call = Call::get("/v1/endorsements").bearer(Some(bearer));
        let listed = known.client()?.call(call).await?.json().unwrap_or_default();
        let (id, own) = (hex(&new.id()), hex(&known.id()));
        let devices = listed["devices"].as_array().cloned().unwrap_or_default();
        if devices.iter().any(|one| one["device"] == own.as_str()) {
            let text = "a device was told that it waits for itself";
            self.book.find(Finding::fault("voucher_list", None, text));
        }
        // One that nobody waits for may be missing.
        let presence = new.presence.as_ref().map(|key| b64(&key.public()));
        let is_right = |one: &Value| {
            one["keys"]["everyday"] == b64(&new.everyday.public()).as_str()
                && one["keys"].get("presence").and_then(Value::as_str) == presence.as_deref()
                && one["seal"] == b64(&new.seal.public()).as_str()
                && one["kind"] == new.plan.kind.word()
        };
        if devices
            .iter()
            .any(|one| one["device"] == id.as_str() && !is_right(one))
        {
            let text = "the hub shows other keys than the device has";
            self.book.find(Finding::wrong("voucher_keys", None, text));
        }
        Ok(())
    }

    /// Works out who counts on the linked host now, and waits until it says the
    /// same. Nothing happens while it cannot hear of anything.
    async fn admit(&self) {
        let Some(linked) = self.linked.get().filter(|linked| linked.way.is_open()) else {
            return;
        };
        let new = self.book.with(|evidence| {
            let Some(facts) = evidence.linked.clone() else {
                return Vec::new();
            };
            if facts.breaks.iter().any(|span| span.to == u64::MAX) {
                return Vec::new();
            }
            let mut new = Vec::new();
            // Whoever comes in may bring others.
            while let Some((device, voucher, from)) =
                facts.vouched.iter().find_map(|(by, device, span)| {
                    let of = |name: &str| evidence.devices.iter().find(|one| one.name == name);
                    let counts = |name: &str| {
                        of(name).is_some_and(|one| one.there.is_some() && one.revoked.is_none())
                    };
                    let is_new = of(device).is_some_and(|one| one.there.is_none());
                    let id = of(by).map(|one| one.id.clone());
                    (counts(by) && is_new).then(|| (device.clone(), id, span.from))
                })
            {
                for one in evidence.devices.iter_mut().filter(|one| one.name == device) {
                    one.there = Some(Span { from, to: u64::MAX });
                    one.vouched_by.clone_from(&voucher);
                    new.push(one.id.clone());
                }
            }
            new
        });
        let deadline = Instant::now() + Duration::from_millis(self.profile.settle_ms);
        for id in new {
            while !self.accepts(linked, &id).await && Instant::now() < deadline {
                sleep(Duration::from_millis(20)).await;
            }
            let now = self.book.now();
            self.book.with(|evidence| {
                for one in evidence.devices.iter_mut().filter(|one| one.id == id) {
                    one.there = one.there.map(|span| Span { to: now, ..span });
                }
            });
        }
    }

    async fn accepts(&self, linked: &Linked, id: &str) -> bool {
        let devices = linked
            .says(&["devices", "--json"])
            .await
            .unwrap_or_default();
        let mut devices = devices.as_array().into_iter().flatten();
        devices.any(|one| one["device"] == id && one["accepted"] == true)
    }

    /// Whose answers the linked host counts by its own word, at the end.
    pub async fn compare_devices(&self) {
        let Some(linked) = self.linked.get().filter(|linked| linked.way.is_open()) else {
            return;
        };
        let devices = linked
            .says(&["devices", "--json"])
            .await
            .unwrap_or_default();
        let known = self.book.with(|evidence| evidence.devices.clone());
        for one in devices.as_array().into_iter().flatten() {
            let facts = known
                .iter()
                .find(|facts| one["device"] == facts.id.as_str());
            let should = facts.is_some_and(|facts| facts.there.is_some());
            let name = facts.map_or("a device nobody paired", |facts| &facts.name);
            let finding = match (one["accepted"] == true, should) {
                (true, false) => {
                    let text = format!("the linked host accepts {name}, for whom nobody vouched");
                    Finding::wrong("accepted_unvouched", None, text)
                }
                (false, true) => {
                    let text = format!("the linked host does not accept {name}");
                    Finding::fault("voucher_ignored", None, text)
                }
                _ => continue,
            };
            self.book.find(finding);
        }
    }

    pub async fn stop_linked(&self, how: Stop) -> Result<()> {
        if self.linked.get().is_some() {
            self.stop_at(true, how).await?;
        }
        Ok(())
    }
}

/// `None` when this device has no key to make it with.
fn signature(new: &Device, known: &Device, how: Endorse) -> Result<Option<Vec<u8>>> {
    let point = |key: Option<&Key>| key.map(Key::public).unwrap_or_default();
    let hub = match how {
        Endorse::OtherHub => [7; 32],
        _ => known.hub(),
    };
    let keys = if how == Endorse::OtherKeys {
        known
    } else {
        new
    };
    let bytes = Frame::new("yebisu-bell-endorse-v1")
        .bytes(&hub)
        .bytes(&new.id())
        .bytes(&keys.everyday.public())
        .bytes(&point(keys.presence.as_ref()))
        .bytes(&keys.seal.public())
        .done();
    Ok(match how {
        Endorse::Everyday => Some(known.everyday.sign(&bytes)),
        Endorse::Stranger => Some(Key::new()?.sign(&bytes)),
        _ => known.presence.as_ref().map(|key| key.sign(&bytes)),
    })
}
