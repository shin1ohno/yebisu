//! Runs schedules, several at a time, each with its own program and directory.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::evidence::{Evidence, Finding, Severity};
use crate::oracle::{Judgement, judge};
use crate::profile::Profile;
use crate::schedule::Schedule;
use crate::world::World;
use crate::{Error, Result, steps};

#[derive(Clone)]
pub struct Bench {
    /// The program under test.
    pub program: PathBuf,
    pub profile: Arc<Profile>,
    /// Parent of the runs' directories; keep it short.
    pub parent: PathBuf,
    pub keep: bool,
    pub jobs: usize,
}

pub struct Run {
    pub name: String,
    pub outcome: Result<(Judgement, Evidence)>,
}

impl Bench {
    pub fn new(program: &Path, profile: Profile) -> Self {
        Self {
            program: program.to_owned(),
            profile: Arc::new(profile),
            parent: std::env::temp_dir(),
            keep: false,
            jobs: 2,
        }
    }

    pub async fn run(&self, schedule: &Schedule) -> Result<(Judgement, Evidence)> {
        schedule.check()?;
        let world = World::open(
            &self.program,
            schedule,
            self.profile.clone(),
            &self.parent,
            self.keep,
        )
        .await?;
        let book = world.book.clone();
        let stopped = steps::run(&world, schedule).await.err();
        let (evidence, error) = match world.close(stopped.is_none()).await {
            Ok(evidence) => (evidence, stopped),
            Err(error) => (book.take(), stopped.or(Some(error))),
        };
        let mut judgement = judge(&evidence);
        match error {
            None => Ok((judgement, evidence)),
            // A wrong answer stays wrong, whatever happened afterwards. All
            // else that such a run seems to lack proves nothing.
            Some(error) if judgement.worst() == Some(Severity::Wrong) => {
                judgement
                    .findings
                    .retain(|finding| finding.severity == Severity::Wrong);
                judgement.findings.push(Finding::fault(
                    "could_not_go_on",
                    None,
                    format!("the schedule ended early: {error}"),
                ));
                Ok((judgement, evidence))
            }
            Some(error) => Err(error),
        }
    }

    /// Results come back in the order of the schedules.
    pub async fn run_all(&self, schedules: &[Schedule]) -> Result<Vec<Run>> {
        let places = Arc::new(Semaphore::new(self.jobs.max(1)));
        let mut running = JoinSet::new();
        for (index, schedule) in schedules.iter().enumerate() {
            let (bench, schedule, places) = (self.clone(), schedule.clone(), places.clone());
            running.spawn(async move {
                // The semaphore is never closed.
                let _place = places.acquire_owned().await;
                let outcome = bench.run(&schedule).await;
                (index, schedule.name, outcome)
            });
        }
        let mut runs = Vec::new();
        while let Some(done) = running.join_next().await {
            runs.push(done.map_err(|_| Error::Task)?);
        }
        runs.sort_by_key(|(index, ..)| *index);
        Ok(runs
            .into_iter()
            .map(|(_, name, outcome)| Run { name, outcome })
            .collect())
    }
}
