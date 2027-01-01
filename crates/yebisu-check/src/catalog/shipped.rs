//! The catalog this build carries: an index with the order of the stages, and a
//! file for each of them.
use super::{Catalog, Gesture, Stage};
use crate::{Error, Result};
use serde::Deserialize;

/// Every stage's file, by the stage's id.
const STAGES: &[(&str, &str)] = &[
    // keep-sorted start
    ("alone", include_str!("../../catalog/alone.json")),
    ("end", include_str!("../../catalog/end.json")),
    ("ime", include_str!("../../catalog/ime.json")),
    ("keys", include_str!("../../catalog/keys.json")),
    ("start", include_str!("../../catalog/start.json")),
    // keep-sorted end
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    id: String,
    /// The stages in the order of the session.
    stages: Vec<String>,
}

/// A stage with its gestures, which do not repeat its name.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    stage: Stage,
    gestures: Vec<Gesture>,
}

impl Catalog {
    /// The stages of `catalog/`, in the order of `catalog/index.json`.
    pub fn shipped() -> Result<Self> {
        let catalog = Self::assemble(include_str!("../../catalog/index.json"), STAGES)?;
        catalog.notices_silence()?;
        Ok(catalog)
    }

    /// Puts the files of `stages` (id, text) in the order of `index`. A file
    /// that the index leaves out would be a stage nobody is asked for.
    pub fn assemble(index: &str, stages: &[(&str, &str)]) -> Result<Self> {
        let refuse = |why: String| Err(Error::Catalog(why));
        let index: Index = serde_json::from_str(index)?;
        let mut catalog = Self {
            id: index.id,
            stages: Vec::new(),
            gestures: Vec::new(),
        };
        for wanted in &index.stages {
            let Some((_, text)) = stages.iter().find(|(id, _)| id == wanted) else {
                return refuse(format!("no file for stage {wanted}"));
            };
            let File { stage, gestures } = serde_json::from_str(text)?;
            if stage.id != *wanted {
                return refuse(format!("the file of stage {wanted} is about {}", stage.id));
            }
            for mut gesture in gestures {
                if gesture.stage.is_empty() {
                    gesture.stage.clone_from(&stage.id);
                }
                if gesture.stage != stage.id {
                    return refuse(format!(
                        "{} is in the file of stage {wanted} and names {}",
                        gesture.id, gesture.stage
                    ));
                }
                catalog.gestures.push(gesture);
            }
            catalog.stages.push(stage);
        }
        if let Some((id, _)) = stages
            .iter()
            .find(|(id, _)| !index.stages.iter().any(|s| s == id))
        {
            return refuse(format!("the index leaves out stage {id}"));
        }
        catalog.validate()?;
        Ok(catalog)
    }
}
