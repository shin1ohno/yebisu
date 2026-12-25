//! Plays a script against a real program on a real herdr-core and writes
//! down what the server sent and when.

use crate::{
    Error, Result,
    net::{Link, Profile},
    recording::{Entry, Header, Note, Recording, Tty, VERSION},
    sandbox::{Kick, Sandbox},
    script::{Action, Script, Step},
    session::{Reader, SHORTEST_SECRET},
    tty,
};
use regex::RegexBuilder;
use sha2::{Digest, Sha256};
use sheprd_backend::{ClientPaneInputEvent, Size};
use sheprd_core_client::{
    Attachment, Core,
    event::{Notice, TerminalChange},
    wire::{Attach, Foreground, Run, TerminalState},
};
use std::{
    collections::{BTreeMap, VecDeque},
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::mpsc::{Receiver, Sender, channel},
    time::{Duration, Instant},
};

/// How often the terminal's flags and the server's events are looked at.
const LOOK: u64 = 5_000;
/// The end: this long without output, but no longer than the second.
const QUIET: u64 = 600_000;
const RESTLESS: u64 = 5_000_000;

#[derive(Clone, Debug)]
pub struct Options {
    /// The herdr-core binary.
    pub hc: PathBuf,
    /// Holds `<program>/run.sh` and `mock_llm.py`.
    pub programs: PathBuf,
    /// Holds `<id>_keystrokes.txt`.
    pub typists: PathBuf,
    /// The network whose jitter, loss and stalls hold back the keys.
    pub uplink: Option<Profile>,
}

/// Something the server reported beside the output.
enum Told {
    Foreground(String),
    Size(u16, u16),
}

struct Recorder<'a> {
    sandbox: &'a Sandbox,
    address: String,
    attachment: Attachment,
    kick: Kick,
    start: Instant,
    pid: i32,
    size: (u16, u16),
    /// Every size this client asked for: the server's reports come later.
    sizes: Vec<(u16, u16)>,
    timeout_ms: u64,
    reader: Reader,
    entries: Vec<Entry>,
    tty: Option<Tty>,
    looked: u64,
    last_output: u64,
    ended: bool,
    told: Receiver<(Instant, Told)>,
    /// Keys on their way up, and when they get there.
    queue: VecDeque<(u64, ClientPaneInputEvent, Note)>,
    uplink: Option<Link>,
    /// When the human pressed the last key.
    last_press: u64,
    /// What steps marked secret typed, and how often it was on the screen
    /// before.
    secrets: Vec<(usize, String, usize)>,
    /// `hc send` commands under way.
    hosts: Vec<Child>,
}

pub fn record(script: &Script, options: &Options) -> Result<Recording> {
    let (actions, typist) = script.plan(&options.typists)?;
    let mut sandbox = Sandbox::start(&options.hc)?;
    let own_program = !script.argv.is_empty();
    let argv = if own_program {
        script.argv.clone()
    } else {
        let run = options.programs.join(&script.program).join("run.sh");
        let run = std::fs::canonicalize(&run).map_err(Error::at(run))?;
        vec![run.to_string_lossy().into_owned()]
    };
    let mock = match std::env::var("LAB_MOCK_URL") {
        Ok(url) => url,
        Err(_) if own_program && script.mock.is_empty() => String::new(),
        Err(_) => sandbox.start_mock(&options.programs.join("mock_llm.py"), &script.mock)?,
    };
    let env = environment(script, &sandbox, mock);

    let (core, kick) = sandbox.connect()?;
    // The program waits for this file: it must start at the script's size,
    // which only an attached client sets.
    let go = sandbox.dir.join("go");
    let mut waiting: Vec<String> = [
        "/bin/sh",
        "-c",
        "while [ ! -e \"$0\" ]; do sleep 0.02; done; exec \"$@\"",
    ]
    .map(str::to_owned)
    .to_vec();
    waiting.push(go.to_string_lossy().into_owned());
    waiting.extend(argv.iter().cloned());
    let work = sandbox.run_dir().to_string_lossy().into_owned();
    let terminal = core.run(&Run {
        argv: &waiting,
        cwd: Some(&work),
        env: env
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect(),
        ..Run::default()
    })?;
    let (watcher, _) = sandbox.connect()?;
    let attachment = core.attach(&Attach {
        cols: script.cols,
        rows: script.rows,
        terminal: &terminal.address,
        ..Attach::default()
    })?;
    let (send, told) = channel();
    watch(&watcher, terminal.address.clone(), send)?;
    let mut recorder = Recorder {
        sandbox: &sandbox,
        address: terminal.address.clone(),
        attachment,
        kick,
        start: Instant::now(),
        pid: terminal
            .pid
            .ok_or_else(|| Error::Ended("the terminal has no process".to_owned()))?,
        size: (script.cols, script.rows),
        sizes: vec![(script.cols, script.rows)],
        timeout_ms: script.timeout_ms,
        reader: Reader::new(Size::new(script.cols, script.rows)?),
        entries: Vec::new(),
        tty: None,
        looked: 0,
        last_output: 0,
        ended: false,
        told,
        queue: VecDeque::new(),
        uplink: options
            .uplink
            .as_ref()
            .map(|profile| Link::uplink_extra(profile, &script.name)),
        last_press: 0,
        secrets: Vec::new(),
        hosts: Vec::new(),
    };
    std::fs::write(&go, "").map_err(Error::at(go))?;

    recorder.wait_screen(&script.ready, script.timeout_ms)?;
    recorder.last_press = recorder.now();
    for (index, (action, step)) in actions.iter().zip(&script.steps).enumerate() {
        recorder
            .act(action, step, index)
            .and_then(|()| recorder.check_secrets())
            .map_err(|error| match error {
                Error::Timeout(what) => Error::Timeout(format!("step {index}: {what}")),
                Error::Ended(what) => Error::Ended(format!("step {index}: {what}")),
                other => other,
            })?;
    }
    recorder.drain()?;
    let checked = recorder.last_screen().and_then(|screen| {
        recorder.check_secrets()?;
        Ok(screen)
    });
    let screen = checked?;
    // Ask while attached: the size is this client's only until it leaves.
    let now = core.get(&terminal.address)?;
    if now.state == TerminalState::Live && (now.cols, now.rows) != recorder.size {
        return Err(resized(now.cols, now.rows));
    }
    let mut entries = std::mem::take(&mut recorder.entries);
    entries.push(screen);
    drop(recorder);
    if !sandbox.mock_lives() {
        return Err(Error::Ended("mock_llm.py died while recording".to_owned()));
    }
    entries.sort_by_key(Entry::time);
    Ok(Recording {
        header: Header {
            v: VERSION,
            name: script.name.clone(),
            program: script.program.clone(),
            version: script.version.clone(),
            variant: script.variant.clone(),
            argv: if own_program { argv } else { Vec::new() },
            cols: script.cols,
            rows: script.rows,
            lang: script.lang.clone(),
            typist,
            server: format!("herdr-core {}", core.hello().version),
            uplink: options.uplink.as_ref().map(|profile| profile.name.clone()),
            busy_ms: None,
        },
        entries,
    })
}

fn environment(script: &Script, sandbox: &Sandbox, mock: String) -> BTreeMap<String, String> {
    let work = sandbox.run_dir().to_string_lossy().into_owned();
    let mut env = BTreeMap::from([
        ("LAB_RUN_DIR".to_owned(), work.clone()),
        ("LAB_MOCK_URL".to_owned(), mock),
        ("LAB_VARIANT".to_owned(), script.variant.clone()),
        ("LAB_VERSION".to_owned(), script.version.clone()),
    ]);
    for name in ["LAB_PROGS", "PATH"] {
        if let Ok(value) = std::env::var(name) {
            env.insert(name.to_owned(), value);
        }
    }
    for (name, value) in &script.env {
        env.insert(name.clone(), value.replace("{RUN_DIR}", &work));
    }
    env
}

/// Follows the server's events about one terminal until the connection ends.
fn watch(core: &Core, address: String, told: Sender<(Instant, Told)>) -> Result<()> {
    let mut events = core.subscribe()?;
    let name = |foreground: &Option<Foreground>| foreground.as_ref().map(|now| now.name.clone());
    if let Some(name) = events
        .terminals
        .iter()
        .find(|terminal| terminal.address == address)
        .and_then(|terminal| name(&terminal.foreground))
    {
        let _ = told.send((Instant::now(), Told::Foreground(name)));
    }
    std::thread::Builder::new()
        .name("lab-events".to_owned())
        .spawn(move || {
            while let Ok(notices) = events.next(Duration::from_millis(200)) {
                let now = Instant::now();
                for notice in notices {
                    let Notice::Event(event) = notice else {
                        continue;
                    };
                    if event.terminal != address {
                        continue;
                    }
                    let news = match event.change {
                        TerminalChange::Foreground(Some(now)) => Told::Foreground(now.name),
                        TerminalChange::Size { cols, rows } => Told::Size(cols, rows),
                        _ => continue,
                    };
                    if told.send((now, news)).is_err() {
                        return;
                    }
                }
            }
        })?;
    Ok(())
}

fn resized(cols: u16, rows: u16) -> Error {
    Error::Script(format!(
        "another client changed the terminal to {cols} x {rows}"
    ))
}

impl Recorder<'_> {
    fn now(&self) -> u64 {
        self.since(Instant::now())
    }

    fn since(&self, at: Instant) -> u64 {
        u64::try_from(at.saturating_duration_since(self.start).as_micros()).unwrap_or(u64::MAX)
    }

    fn act(&mut self, action: &Action, step: &Step, index: usize) -> Result<()> {
        let timeout_ms = step.timeout_ms.unwrap_or(self.timeout_ms);
        match action {
            Action::Press(presses) => {
                let typed: String = presses
                    .iter()
                    .filter_map(|(_, event)| match event {
                        ClientPaneInputEvent::TextCommit(text) => Some(text.as_str()),
                        _ => None,
                    })
                    .collect();
                if step.secret && typed.trim().chars().count() >= SHORTEST_SECRET {
                    let secret = typed.trim().to_owned();
                    let before = self.text().matches(secret.as_str()).count();
                    self.secrets.push((index, secret, before));
                }
                for (gap, event) in presses {
                    // A person goes on from the last key, or from now after
                    // a wait.
                    let at = (self.last_press + gap).max(self.now());
                    self.run_until(at)?;
                    self.press(
                        event.clone(),
                        Note {
                            press: at,
                            input: step.is_input(event),
                            secret: step.secret,
                            step: u32::try_from(index).unwrap_or(u32::MAX),
                        },
                    )?;
                }
                Ok(())
            }
            Action::WaitScreen(pattern) => {
                self.drain()?;
                self.wait_screen(pattern, timeout_ms)
            }
            Action::WaitQuiet(ms) => {
                self.drain()?;
                let from = self.now();
                let limit = from + timeout_ms * 1000;
                while self.quiet_since(from) < ms * 1000 {
                    if self.now() > limit {
                        return Err(Error::Timeout(format!(
                            "never quiet for {ms} ms\n{}",
                            self.text()
                        )));
                    }
                    self.turn(self.now() + LOOK)?;
                }
                Ok(())
            }
            Action::Pause(ms) => {
                self.last_press = self.last_press.max(self.now()) + ms * 1000;
                self.run_until(self.last_press)
            }
            Action::Resize(cols, rows) => {
                self.drain()?;
                self.read(Duration::ZERO)?;
                let size = Size::new(*cols, *rows)?;
                self.size = (*cols, *rows);
                self.sizes.push(self.size);
                self.attachment.resize(*cols, *rows)?;
                self.kick.wake();
                self.reader.emulator.resize(size);
                self.entries.push(Entry::Size {
                    t: self.now(),
                    cols: *cols,
                    rows: *rows,
                });
                Ok(())
            }
            Action::HostSend(text) => {
                let host = self
                    .sandbox
                    .hc()
                    .args(["send", &self.address, text])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()?;
                self.hosts.push(host);
                Ok(())
            }
        }
    }

    /// A program that shows what a step marked secret types was not asking
    /// for a secret: the script is wrong, and scoring it would be too.
    fn check_secrets(&self) -> Result<()> {
        if self.secrets.is_empty() {
            return Ok(());
        }
        let text = self.text();
        for (step, secret, before) in &self.secrets {
            if text.matches(secret.as_str()).count() > *before {
                return Err(Error::Script(format!(
                    "step {step} is marked secret, but the terminal shows what it types"
                )));
            }
        }
        Ok(())
    }

    fn quiet_since(&self, from: u64) -> u64 {
        self.now().saturating_sub(self.last_output.max(from))
    }

    fn press(&mut self, event: ClientPaneInputEvent, note: Note) -> Result<()> {
        if self.ended {
            return Err(Error::Ended(self.text()));
        }
        self.last_press = note.press;
        let arrives = match &mut self.uplink {
            Some(link) => link.deliver(note.press),
            None => note.press,
        };
        self.queue.push_back((arrives, event, note));
        self.send_due()
    }

    fn run_until(&mut self, until: u64) -> Result<()> {
        while self.now() < until {
            self.turn(until)?;
        }
        Ok(())
    }

    /// Waits until every key has been written.
    fn drain(&mut self) -> Result<()> {
        while let Some((due, ..)) = self.queue.front() {
            self.turn(*due)?;
        }
        Ok(())
    }

    /// One wait for output, at most until `until`, and what is due by then.
    fn turn(&mut self, until: u64) -> Result<()> {
        self.send_due()?;
        let due = self.queue.front().map_or(u64::MAX, |(due, ..)| *due);
        if self.now() >= self.looked + LOOK {
            self.look()?;
        }
        let wake = until
            .min(due)
            .min(self.looked + LOOK)
            .min(self.reader.sync_deadline().unwrap_or(u64::MAX));
        self.read(Duration::from_micros(wake.saturating_sub(self.now())))
    }

    fn read(&mut self, timeout: Duration) -> Result<()> {
        if self.ended {
            std::thread::sleep(timeout.min(Duration::from_millis(5)));
            return Ok(());
        }
        let chunk = self.attachment.read(timeout)?;
        let t = self.now();
        self.reader.release(t);
        if !chunk.bytes.is_empty() {
            self.last_output = t;
            self.reader.feed(t, &chunk.bytes);
            self.entries.push(Entry::Output {
                t,
                bytes: chunk.bytes,
            });
        }
        self.ended |= chunk.end.is_some();
        Ok(())
    }

    /// Writes the keys whose time has come, encoded as `CoreTerminal::input`
    /// does: by this emulator's modes.
    fn send_due(&mut self) -> Result<()> {
        while self
            .queue
            .front()
            .is_some_and(|(due, ..)| *due <= self.now())
        {
            // What already arrived came before this key.
            self.read(Duration::ZERO)?;
            self.look()?;
            let Some((_, event, note)) = self.queue.pop_front() else {
                break;
            };
            let bytes = self.reader.emulator.encode(&event);
            let t = self.now();
            self.attachment.write(&bytes)?;
            self.kick.wake();
            self.entries.push(Entry::Input { t, event, note });
        }
        Ok(())
    }

    /// Reads the terminal's flags and what the server reported.
    fn look(&mut self) -> Result<()> {
        self.looked = self.now();
        let flags = tty::flags(self.pid);
        if let Some(tty) = flags.filter(|_| flags != self.tty) {
            self.tty = flags;
            self.entries.push(Entry::Tty {
                t: self.looked,
                tty,
            });
        }
        while let Ok((at, told)) = self.told.try_recv() {
            match told {
                Told::Foreground(name) => {
                    let t = self.since(at);
                    self.entries.push(Entry::Foreground { t, name });
                }
                Told::Size(cols, rows) if self.sizes.contains(&(cols, rows)) => {}
                Told::Size(cols, rows) => return Err(resized(cols, rows)),
            }
        }
        Ok(())
    }

    /// The emulator's screen, for patterns and messages.
    fn text(&self) -> String {
        let frame = self.reader.emulator.frame();
        let rows: Vec<String> = frame
            .cells
            .chunks(usize::from(frame.width).max(1))
            .map(|cells| {
                let row: String = cells.iter().map(|cell| cell.symbol.as_str()).collect();
                row.trim_end().to_owned()
            })
            .collect();
        rows.join("\n").trim_end().to_owned()
    }

    fn wait_screen(&mut self, pattern: &str, timeout_ms: u64) -> Result<()> {
        let pattern = RegexBuilder::new(pattern).multi_line(true).build()?;
        let limit = self.now() + timeout_ms * 1000;
        let mut seen = None;
        loop {
            if seen != Some(self.last_output) {
                seen = Some(self.last_output);
                if pattern.is_match(&self.text()) {
                    return Ok(());
                }
            }
            if self.ended {
                return Err(Error::Ended(self.text()));
            }
            if self.now() > limit {
                return Err(Error::Timeout(format!(
                    "no {pattern} on the screen\n{}",
                    self.text()
                )));
            }
            self.turn(self.now() + LOOK)?;
        }
    }

    /// Lets the program finish drawing and asks the server for its screen.
    fn last_screen(&mut self) -> Result<Entry> {
        let from = self.now();
        let limit = from + RESTLESS;
        loop {
            while !self.ended && self.quiet_since(from) < QUIET && self.now() < limit {
                self.turn(self.now() + LOOK)?;
            }
            let output = self
                .sandbox
                .hc()
                .args(["read", &self.address, "--json"])
                .stdin(Stdio::null())
                .output()?;
            let answer: serde_json::Value = serde_json::from_slice(&output.stdout)?;
            // Output that came while the server answered is on one of the two
            // screens only: ask again.
            let before = self.last_output;
            self.read(Duration::from_millis(20))?;
            if self.last_output != before && self.now() < limit {
                continue;
            }
            let mut rows: Vec<String> = answer["text"]
                .as_str()
                .unwrap_or_default()
                .split('\n')
                .map(|row| row.trim_end().to_owned())
                .collect();
            while rows.last().is_some_and(String::is_empty) {
                rows.pop();
            }
            let hash = Sha256::digest(rows.join("\n").as_bytes());
            self.look()?;
            return Ok(Entry::Screen {
                t: self.now(),
                sha256: hash.iter().map(|byte| format!("{byte:02x}")).collect(),
                rows,
            });
        }
    }
}

impl Drop for Recorder<'_> {
    fn drop(&mut self) {
        for host in &mut self.hosts {
            let _ = host.kill();
            let _ = host.wait();
        }
    }
}

/// Records and writes `out`, and says what came of it.
pub fn record_to(script: &Path, out: &Path, options: &Options) -> Result<String> {
    let script = Script::read(script)?;
    let mut recording = record(&script, options)?;
    recording.header.busy_ms = recording.lateness();
    recording.write(out)?;
    let count = |wanted: fn(&Entry) -> bool| {
        recording
            .entries
            .iter()
            .filter(|entry| wanted(entry))
            .count()
    };
    let warning = recording
        .header
        .busy_ms
        .map(|late| format!(" BUSY HOST: keys were sent {late} ms late"))
        .unwrap_or_default();
    Ok(format!(
        "{}: {} keys, {} outputs, {:.0} s{warning}",
        script.name,
        count(|entry| matches!(entry, Entry::Input { .. })),
        count(|entry| matches!(entry, Entry::Output { .. })),
        recording
            .entries
            .last()
            .map_or(0.0, |last| last.time() as f64 / 1e6),
    ))
}
