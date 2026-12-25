//! Refuses schedules that name something they did not introduce, so a typing
//! mistake cannot pass as a test that found nothing.

use std::collections::BTreeSet;

use super::{Alter, Ask, Schedule, Step};
use crate::{Error, Result};

impl Schedule {
    pub fn parse(text: &str, origin: &str) -> Result<Self> {
        let schedule: Self = serde_json::from_str(text).map_err(|error| Error::Schedule {
            name: origin.to_owned(),
            problem: error.to_string(),
        })?;
        schedule.check()?;
        Ok(schedule)
    }

    pub fn check(&self) -> Result<()> {
        let fail = |problem: String| Error::Schedule {
            name: self.name.clone(),
            problem,
        };
        if self.v != 1 {
            return Err(fail("only v 1 is known".into()));
        }
        let devices: BTreeSet<&str> = self.devices.iter().map(|d| d.name.as_str()).collect();
        if devices.len() != self.devices.len() {
            return Err(fail("two devices share a name".into()));
        }
        let mut names = Names {
            devices,
            questions: BTreeSet::new(),
            presses: BTreeSet::new(),
        };
        for step in &self.steps {
            names.check(step).map_err(fail)?;
        }
        Ok(())
    }
}

struct Names<'a> {
    devices: BTreeSet<&'a str>,
    questions: BTreeSet<&'a str>,
    presses: BTreeSet<&'a str>,
}

impl<'a> Names<'a> {
    fn check(&mut self, step: &'a Step) -> Result<(), String> {
        match step {
            Step::Ask(ask) => self.ask(ask),
            Step::Burst { asks } => asks.iter().try_for_each(|ask| self.ask(ask)),
            Step::Press(press) => {
                self.device(&press.device)?;
                self.question(&press.question)?;
                for other in press.digest_of.iter() {
                    self.question(other)?;
                }
                for other in press.session_of.iter() {
                    self.device(other)?;
                }
                for other in press.request_of.iter() {
                    self.press(other)?;
                }
                match &press.alter {
                    Some(Alter::Question(other)) => self.question(other)?,
                    Some(Alter::Device(other)) => self.device(other)?,
                    _ => {}
                }
                if !self.presses.insert(&press.press) {
                    return Err(format!("press {} appears twice", press.press));
                }
                Ok(())
            }
            Step::Send { press, .. } | Step::Cut { press, .. } => self.press(press),
            Step::Together { steps } => steps.iter().try_for_each(|step| match step {
                Step::Send { .. }
                | Step::Terminal { .. }
                | Step::Revoke { .. }
                | Step::Restart { .. }
                | Step::Ask(_)
                | Step::Pause { .. } => self.check(step),
                _ => Err("this step cannot run inside together".into()),
            }),
            Step::Terminal { question, .. }
            | Step::Report { question }
            | Step::Expire { question } => self.question(question),
            Step::Malformed {
                device, question, ..
            }
            | Step::ForgedPush {
                device, question, ..
            }
            | Step::Arrive { device, question }
            | Step::Read { device, question } => {
                self.device(device)?;
                self.question(question)
            }
            Step::Revoke { device, .. }
            | Step::Pair { device, .. }
            | Step::Hold { device }
            | Step::Release { device, .. }
            | Step::Apple { device, .. }
            | Step::Token { device }
            | Step::Clock { device, .. }
            | Step::Receipts { device, .. }
            | Step::Probe { device, .. } => self.device(device),
            Step::Restart { .. } | Step::Guess { .. } | Step::Pause { .. } => Ok(()),
        }
    }

    fn ask(&mut self, ask: &'a Ask) -> Result<(), String> {
        if self.questions.insert(&ask.question) {
            Ok(())
        } else {
            Err(format!("question {} appears twice", ask.question))
        }
    }

    fn device(&self, name: &str) -> Result<(), String> {
        known(&self.devices, "device", name)
    }

    fn question(&self, name: &str) -> Result<(), String> {
        known(&self.questions, "question", name)
    }

    fn press(&self, name: &str) -> Result<(), String> {
        known(&self.presses, "press", name)
    }
}

fn known(names: &BTreeSet<&str>, what: &str, name: &str) -> Result<(), String> {
    if names.contains(name) {
        Ok(())
    } else {
        Err(format!("unknown {what} {name}"))
    }
}
