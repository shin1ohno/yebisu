//! The sessions of `catalog/index.json`: one for each device, and one for the
//! prepared host. Each is a [`Catalog`] of its own with the stages it names, so
//! nobody has to skip a stage that is for another device, and a check without a
//! hand settles on each device only what is asked about that device.
use super::{Catalog, Gesture, Stage};
use crate::{Error, Result, result::Environment};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Every stage's file, by the stage's id.
const STAGES: &[(&str, &str)] = &[
    // keep-sorted start
    ("alone", include_str!("../../catalog/alone.json")),
    ("clip", include_str!("../../catalog/clip.json")),
    ("end", include_str!("../../catalog/end.json")),
    ("ime", include_str!("../../catalog/ime.json")),
    ("keys", include_str!("../../catalog/keys.json")),
    ("start", include_str!("../../catalog/start.json")),
    // keep-sorted end
];

/// The iPad mini from the fifth to the A17 Pro. What is not in the list is told by
/// its screen.
const MINI: [&str; 6] = [
    "iPad11,1", "iPad11,2", "iPad14,1", "iPad14,2", "iPad16,1", "iPad16,2",
];
/// No other iPad that runs yebisu has a side as short as this, in points: the
/// iPad mini has 744.
const MINI_SIDE: f32 = 760.0;

/// What a session runs on.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Device {
    #[default]
    Ipad,
    IpadMini,
    Mac,
}

impl Device {
    /// `side` is the shorter side of the screen in points, where it is known.
    pub fn of(environment: Environment, model: &str, side: Option<f32>) -> Self {
        if environment == Environment::Mac {
            Self::Mac
        } else if MINI.contains(&model)
            || model.starts_with("iPad") && side.is_some_and(|side| side < MINI_SIDE)
        {
            Self::IpadMini
        } else {
            Self::Ipad
        }
    }
}

/// A session as the start page offers it.
#[derive(Clone, Debug, PartialEq)]
pub struct Planned {
    /// Its name on the page.
    pub title: String,
    pub device: Device,
    /// Its id is the session's, which `results.json` names.
    pub catalog: Catalog,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub sessions: Vec<Planned>,
    /// Every stage once with the claims about every device, for tests: no session asks
    /// for all of it.
    pub everything: Catalog,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    sessions: Vec<Listed>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Listed {
    id: String,
    title: String,
    #[serde(rename = "for")]
    device: Device,
    /// In the order of the session. Without one nobody is offered it yet.
    stages: Vec<String>,
}

/// A stage with its gestures, which do not repeat its name.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    stage: Stage,
    gestures: Vec<Gesture>,
}

fn refuse<T>(why: String) -> Result<T> {
    Err(Error::Catalog(why))
}

impl Program {
    /// The sessions of `catalog/index.json`.
    pub fn shipped() -> Result<Self> {
        let program = Self::assemble(include_str!("../../catalog/index.json"), STAGES)?;
        for session in &program.sessions {
            session.catalog.notices_silence()?;
        }
        Ok(program)
    }

    /// One session, which every device is offered.
    pub fn only(catalog: Catalog) -> Self {
        let session = |device| Planned {
            title: "確認".to_owned(),
            device,
            catalog: catalog.clone(),
        };
        Self {
            sessions: [Device::Ipad, Device::IpadMini, Device::Mac]
                .map(session)
                .into(),
            everything: catalog.clone(),
        }
    }

    /// Puts the files of `stages` (id, text) into the sessions of `index`. A file
    /// that no session names would be a stage nobody is asked for.
    pub fn assemble(index: &str, stages: &[(&str, &str)]) -> Result<Self> {
        let index: Index = serde_json::from_str(index)?;
        let mut files = BTreeMap::new();
        for (id, text) in stages {
            let file: File = serde_json::from_str(text)?;
            if file.stage.id != *id {
                return refuse(format!("the file of stage {id} is about {}", file.stage.id));
            }
            files.insert(*id, file.with_names()?);
        }
        let mut program = Self {
            sessions: Vec::new(),
            everything: Catalog {
                id: "everything".to_owned(),
                stages: Vec::new(),
                gestures: Vec::new(),
                elsewhere: BTreeSet::new(),
            },
        };
        let mut left = files.clone();
        for id in index.sessions.iter().flat_map(|session| &session.stages) {
            if let Some(file) = left.remove(id.as_str()) {
                program.everything.stages.push(file.stage);
                program.everything.gestures.extend(file.gestures);
            }
        }
        for listed in &index.sessions {
            if program.session(&listed.id).is_some() {
                return refuse(format!("session {} appears twice", listed.id));
            }
            let catalog = listed.assemble(&files)?;
            program.sessions.push(Planned {
                title: listed.title.clone(),
                device: listed.device,
                catalog,
            });
        }
        let named = |id: &str| {
            index
                .sessions
                .iter()
                .any(|one| one.stages.iter().any(|s| s == id))
        };
        if let Some((id, _)) = stages.iter().find(|(id, _)| !named(id)) {
            return refuse(format!("the index leaves out stage {id}"));
        }
        program.say_what_is_elsewhere();
        Ok(program)
    }

    pub fn session(&self, id: &str) -> Option<&Planned> {
        self.sessions.iter().find(|one| one.catalog.id == id)
    }

    /// The sessions for `device` that have something to do.
    pub fn offered(&self, device: Device) -> impl Iterator<Item = &Planned> {
        let sessions = self.sessions.iter();
        sessions.filter(move |one| one.device == device && !one.catalog.gestures.is_empty())
    }

    /// Each session knows the items that only another one asks about.
    fn say_what_is_elsewhere(&mut self) {
        let asked: Vec<BTreeSet<String>> = self
            .sessions
            .iter()
            .map(|one| one.catalog.items().into_iter().map(str::to_owned).collect())
            .collect();
        for (index, session) in self.sessions.iter_mut().enumerate() {
            let others = asked
                .iter()
                .enumerate()
                .filter(|(other, _)| *other != index);
            session.catalog.elsewhere = others
                .flat_map(|(_, items)| items)
                .filter(|item| !asked.get(index).is_some_and(|own| own.contains(*item)))
                .cloned()
                .collect();
        }
    }
}

impl File {
    fn with_names(mut self) -> Result<Self> {
        for gesture in &mut self.gestures {
            if gesture.stage.is_empty() {
                gesture.stage.clone_from(&self.stage.id);
            }
            if gesture.stage != self.stage.id {
                return refuse(format!(
                    "{} is in the file of stage {} and names {}",
                    gesture.id, self.stage.id, gesture.stage
                ));
            }
        }
        Ok(self)
    }
}

impl Listed {
    fn assemble(&self, files: &BTreeMap<&str, File>) -> Result<Catalog> {
        let mut catalog = Catalog {
            id: self.id.clone(),
            stages: Vec::new(),
            gestures: Vec::new(),
            elsewhere: BTreeSet::new(),
        };
        for wanted in &self.stages {
            let Some(file) = files.get(wanted.as_str()) else {
                return refuse(format!("no file for stage {wanted}"));
            };
            let gestures = file.gestures.iter();
            catalog
                .gestures
                .extend(gestures.filter_map(|gesture| gesture.on(self.device)));
            catalog.stages.push(file.stage.clone());
        }
        catalog.validate()?;
        // A stage that has nothing for this device is none of the session's.
        let gestures = std::mem::take(&mut catalog.gestures);
        let asked = |stage: &Stage| gestures.iter().any(|one| one.stage == stage.id);
        catalog.stages.retain(asked);
        catalog.gestures = gestures;
        Ok(catalog)
    }
}

impl Gesture {
    /// What of it is about `device`: `None` when that is nothing.
    fn on(&self, device: Device) -> Option<Self> {
        let mut gesture = self.clone();
        gesture.claims.retain(|claim| claim.is_for(device));
        let reads = |id: &str| {
            let mut checks = gesture.claims.iter().flat_map(super::Claim::every_check);
            checks.any(|check| check.question().is_some_and(|(read, _)| read == id))
        };
        let questions = gesture.questions.iter();
        gesture.questions = questions.filter(|one| reads(&one.id)).cloned().collect();
        (!gesture.claims.is_empty()).then_some(gesture)
    }
}

impl Catalog {
    /// The session of the large iPad.
    pub fn shipped() -> Result<Self> {
        let hour = Program::shipped()?.sessions.into_iter().next();
        hour.map(|hour| hour.catalog)
            .ok_or_else(|| Error::Catalog("the index names no session".to_owned()))
    }
}
