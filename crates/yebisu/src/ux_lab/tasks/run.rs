//! One job: a design, a task, a device, a person and a seed, from the launch
//! of the app to the record of the run.
use super::{
    super::{
        choose,
        goal::Outcome,
        mind::{self, Habits, Person},
        screen::{Device, Screen},
        trace::{Film, Reel, Trace},
        world::World,
    },
    Place, Setup, practice,
    score::{Facts, Score, score},
};
use gpui::{ClipboardItem, Image, ImageFormat};
use serde_json::Value;
use std::{collections::BTreeMap, time::Duration};

/// Keys on the way still reach their agent, and the answer the screen.
const SETTLE: Duration = Duration::from_millis(500);

/// The part of the warm-up that is left for what the owner does before the
/// task, seconds.
const SETTLE_IN: f64 = 2.0;

/// Lets the fleet go on until its second `until`.
fn wait_until(screen: &mut Screen, until: f64) {
    let left = (until - screen.world.now()).max(0.0);
    screen.hands.wait(Duration::from_secs_f64(left));
}

/// One line of the job file.
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Job {
    /// Values of `shell::design::Design`; null is the commit's own app.
    pub(crate) design: Value,
    /// What the record calls the design; its values when empty.
    pub(crate) name: String,
    pub(crate) task: String,
    /// The name of a device, or one in full.
    pub(crate) device: Value,
    pub(crate) person: String,
    /// A file with the numbers of `person` (`Priors` as JSON), such as the
    /// owner's; the public ones when missing.
    pub(crate) person_file: Option<String>,
    pub(crate) seed: u64,
    /// The share of the questions that two agents or more ask in the same
    /// words (`tasks::make`); 0 when missing.
    pub(crate) repeats: f64,
    /// The app as a launch leaves it, and no practice with it: so it is on the
    /// comparison page, whose runs the fit of a person is about.
    pub(crate) fresh: bool,
    /// A file with the task instead (`Setup` as JSON); `task` only names it.
    pub(crate) setup: Option<String>,
    /// A folder for a picture of the first and the last screen.
    pub(crate) pictures: Option<String>,
    /// Adds the touches to the record, as the comparison page keeps them, and
    /// each step with its time.
    pub(crate) touches: bool,
    pub(crate) film: Option<Reel>,
    /// A folder for what the app itself writes down of the run when its owner
    /// measures (`crate::measure`), to hold it against the record.
    pub(crate) measure: Option<String>,
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct Record {
    design: Value,
    task: String,
    device: String,
    person: String,
    seed: u64,
    #[serde(skip_serializing_if = "is_none")]
    repeats: f64,
    #[serde(flatten)]
    score: Score,
    /// `trace.rs`; `[ms since the start, what, ms]` for each step.
    #[serde(skip_serializing_if = "Option::is_none")]
    touches: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    did: Option<Value>,
}

/// A record of a task without repeated questions does not speak of them.
fn is_none(repeats: &f64) -> bool {
    *repeats == 0.0
}

fn failed(what: String) -> crate::Error {
    std::io::Error::other(what).into()
}

/// The device of this name, or the one given in full.
pub(crate) fn device(device: &Value) -> crate::Result<Device> {
    match device {
        Value::Null => Ok(Device::default()),
        Value::String(name) => {
            Device::named(name).ok_or_else(|| failed(format!("no device {name}")))
        }
        device => {
            serde_json::from_value(device.clone()).map_err(|e| failed(format!("device: {e}")))
        }
    }
}

impl Job {
    fn label(&self) -> Value {
        match self.name.as_str() {
            "" => self.design.clone(),
            name => name.into(),
        }
    }

    fn setup(&self) -> crate::Result<Setup> {
        let Some(path) = &self.setup else {
            let setup = super::make(&self.task, self.seed, self.repeats);
            return setup.ok_or_else(|| failed(format!("no task {}", self.task)));
        };
        serde_json::from_slice(&std::fs::read(path)?).map_err(|e| failed(format!("setup: {e}")))
    }

    /// The record of a job that broke, so that its place is not empty.
    pub(crate) fn broken(&self, error: &str) -> Value {
        serde_json::json!({"design": self.label(), "task": self.task, "device": self.device,
            "person": self.person, "seed": self.seed, "error": error})
    }
}

/// The terminals of each space of a host's document, by the space's id.
fn spaces(document: &Value) -> BTreeMap<String, Vec<String>> {
    fn terminals(node: &Value, found: &mut Vec<String>) {
        if let Some(terminal) = node["content"]["terminal"].as_str() {
            found.push(terminal.to_owned());
        }
        let children = node["children"].as_array().into_iter().flatten();
        children.for_each(|child| terminals(child, found));
    }
    let mut spaces = BTreeMap::new();
    for space in document["spaces"].as_array().into_iter().flatten() {
        let mut found = Vec::new();
        for tab in space["tabs"].as_array().into_iter().flatten() {
            terminals(&tab["root"], &mut found);
        }
        spaces.insert(space["id"].as_str().unwrap_or_default().to_owned(), found);
    }
    spaces
}

/// Host by host, the ids of its spaces.
fn space_ids(world: &World, setup: &Setup) -> Vec<(String, BTreeMap<String, Vec<String>>)> {
    let hosts = setup.fleet.hosts.iter().map(|host| host.name.clone());
    hosts
        .map(|host| (host.clone(), spaces(&world.document(&host))))
        .collect()
}

fn new_spaces(
    before: &[(String, BTreeMap<String, Vec<String>>)],
    after: &[(String, BTreeMap<String, Vec<String>>)],
) -> Vec<Place> {
    let mut places = Vec::new();
    for ((host, old), (_, new)) in before.iter().zip(after) {
        for (_, terminals) in new.iter().filter(|(id, _)| !old.contains_key(*id)) {
            places.extend(
                terminals
                    .iter()
                    .map(|terminal| (host.clone(), terminal.clone())),
            );
        }
    }
    places
}

/// A small screenshot, as the owner copied it before the task.
fn screenshot() -> crate::Result<Image> {
    let picture = image::RgbaImage::from_fn(320, 200, |x, y| {
        let frame = x < 8 || y < 24;
        image::Rgba(if frame {
            [94, 129, 172, 255]
        } else {
            [236, 239, 244, 255]
        })
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut bytes, image::ImageFormat::Png)
        .map_err(|e| failed(format!("screenshot: {e}")))?;
    Ok(Image::from_bytes(ImageFormat::Png, bytes.into_inner()))
}

fn picture(screen: &mut Screen, job: &Job, name: &str) -> crate::Result<()> {
    let Some(folder) = &job.pictures else {
        return Ok(());
    };
    std::fs::create_dir_all(folder)?;
    let path = format!("{folder}/{}-{}-{name}.png", job.task, job.seed);
    let picture = screen.picture()?;
    picture
        .save(path)
        .map_err(|e| failed(format!("picture: {e}")))
}

/// Waits until the threads of the closed app are gone (a call in flight ends
/// with its timeout), so that the next run of this process has only its own.
pub(super) fn quiet() {
    let busy = || {
        let threads = std::fs::read_dir("/proc/self/task")
            .into_iter()
            .flatten()
            .flatten();
        let names = threads.filter_map(|t| std::fs::read_to_string(t.path().join("comm")).ok());
        let mut names =
            names.map(|name| name.starts_with("yebisu-") || name.starts_with("lab-host"));
        names.any(|ours| ours)
    };
    // Simulated time, so waiting costs nothing.
    for _ in 0..200 {
        if !busy() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Everything the score needs from the moment the owner is given the task.
pub(crate) struct Watch {
    start: f64,
    spaces: Vec<(String, BTreeMap<String, Vec<String>>)>,
}

impl Watch {
    /// Starts the task: from here on time counts.
    pub(crate) fn start(screen: &mut Screen, setup: &Setup) -> crate::Result<Self> {
        let clipboard = ClipboardItem::new_image(&screenshot()?);
        screen
            .hands
            .cx
            .update(|cx| cx.write_to_clipboard(clipboard));
        Ok(Self {
            spaces: space_ids(&screen.world, setup),
            start: screen.world.now(),
        })
    }

    /// Ends it: what came of it by the world's own account.
    pub(crate) fn end(self, screen: &mut Screen, setup: &Setup, outcome: &Outcome) -> Score {
        let world = screen.world.clone();
        let end = world.now();
        screen.hands.wait(SETTLE);
        let copied = screen.hands.cx.update(|cx| cx.read_from_clipboard());
        let facts = Facts {
            start: self.start,
            end,
            log: world.log(),
            shown: world.shown(),
            said: world.said(),
            unsent: world.unsent(),
            clipboard: copied.and_then(|item| item.text()).unwrap_or_default(),
            in_new_spaces: new_spaces(&self.spaces, &space_ids(&world, setup)),
        };
        if std::env::var_os("YEBISU_UX_STEPS").is_some() {
            // What reached the agents, for people who look into one run.
            let during = facts.log.iter().filter(|entry| entry.at >= self.start);
            for entry in during {
                let line = serde_json::to_string(entry).unwrap_or_default();
                println!("{:7.2} WORLD {line}", entry.at - self.start);
            }
            println!("TRUTH {:?}", setup.truth.states);
            println!("SAID {:?}", facts.said);
            println!("CLIPBOARD {:?}", facts.clipboard);
        }
        score(setup, &facts, outcome)
    }
}

/// The app writes down into `folder` what it is measured by, or ends to
/// (`crate::measure`), for a job that holds it against the record.
#[cfg(not(ux_lab_unmeasured))]
fn measure(screen: &mut Screen, folder: Option<&String>) -> crate::Result<()> {
    if let Some(folder) = folder {
        crate::measure::here().write_to(folder.into());
    }
    screen.app(|this, _, cx| this.measure(folder.is_some(), cx))
}

#[cfg(ux_lab_unmeasured)]
fn measure(_: &mut Screen, _: Option<&String>) -> crate::Result<()> {
    Err(failed("this commit cannot measure".into()))
}

/// Runs one job in a freshly launched app.
pub(crate) fn run(job: &Job) -> crate::Result<Record> {
    choose(&job.design).map_err(|e| failed(format!("design: {e}")))?;
    let setup = job.setup()?;
    let device = device(&job.device)?;
    let name = device.name.clone();
    let mut person = Person::named(&job.person, job.seed, job.person_file.as_deref())?;
    let habits = if person.is_new() || job.fresh {
        Habits::none()
    } else {
        practice::habits(&job.design, &device)?
    };
    let mut screen = Screen::boot(&setup.fleet, device)?;
    // The task begins at the same second of the fleet in every design,
    // whatever there was to settle before it.
    let warm_up = setup.warm_up_seconds;
    wait_until(&mut screen, warm_up - SETTLE_IN);
    let habits = mind::settle_in(&mut screen, &person, &setup.goal, habits)?;
    wait_until(&mut screen, warm_up);
    picture(&mut screen, job, "start")?;
    screen.world.begin();
    let watch = Watch::start(&mut screen, &setup)?;
    let start = watch.start;
    if job.touches {
        screen.hands.trace = Some(Trace::new(screen.world.clone()));
    }
    if let Some(reel) = &job.film {
        screen.hands.film = Some(Film::new(reel, screen.world.clone())?);
    }
    if let Some(folder) = &job.measure {
        measure(&mut screen, Some(folder))?;
    }
    let limit = setup.limit_seconds;
    let outcome = mind::pursue(&mut screen, &mut person, &setup.goal, limit, habits);
    let score = watch.end(&mut screen, &setup, &outcome);
    if job.measure.is_some() {
        measure(&mut screen, None)?;
    }
    screen.hands.film = None;
    let touches = screen.hands.trace.take().map(|trace| trace.told(start));
    let did = job.touches.then(|| {
        let ms = |seconds: f64| (seconds * 1000.0).round() as i64;
        let steps = outcome.steps.iter();
        steps
            .map(|step| serde_json::json!([ms(step.at), step.what, ms(step.seconds)]))
            .collect()
    });
    picture(&mut screen, job, "end")?;
    drop(screen);
    quiet();
    Ok(Record {
        design: job.label(),
        task: job.task.clone(),
        device: name,
        person: job.person.clone(),
        seed: job.seed,
        repeats: job.repeats,
        score,
        touches,
        did,
    })
}
