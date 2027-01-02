//! Random schedules with a second host, ends of turns, and a device that a known
//! one has to vouch for. Each is one of [`super::schedule`] with more in it, so
//! the schedules behind older commitments stay as they were.

use std::collections::BTreeMap;

use crate::rng::Rng;
use crate::schedule::{Ask, Break, Endorse, Prompt, Schedule, Step, Stop, Terminal};

/// Milliseconds: from a hiccup to more than an answer may be old.
const FROZEN: [u64; 6] = [50, 200, 600, 1_500, 5_500, 7_500];

struct Wide {
    rng: Rng,
    /// Whether each agent runs on the linked host.
    agents: BTreeMap<String, bool>,
    /// Ends of turns that nobody has answered yet.
    resting: Vec<String>,
    turns: usize,
    is_broken: bool,
    /// The device that is paired after the host had joined.
    late: Option<String>,
    steps: Vec<Step>,
}

pub fn schedule(seed: &str, number: u64, slow: bool) -> Schedule {
    let mut schedule = super::schedule(seed, number, slow);
    schedule.name = format!("wide-{number}");
    schedule.linked = true;
    let mut wide = Wide {
        rng: Rng::new(&format!("{seed}/wide"), number),
        agents: BTreeMap::new(),
        resting: Vec::new(),
        turns: 0,
        is_broken: false,
        late: None,
        steps: Vec::new(),
    };
    // The first device stays: somebody has to know the host.
    if let Some(device) = schedule.devices.get_mut(1)
        && wide.rng.chance(60)
    {
        device.late = true;
        wide.late = Some(device.name.clone());
        wide.steps.push(Step::Pair {
            device: device.name.clone(),
            confirm: true,
        });
    }
    for step in std::mem::take(&mut schedule.steps) {
        wide.step(step);
    }
    wide.mend();
    schedule.steps = wide.steps;
    schedule
}

impl Wide {
    fn step(&mut self, mut step: Step) {
        match &mut step {
            Step::Ask(ask) => self.place(ask),
            Step::Burst { asks } => asks.iter_mut().for_each(|ask| self.place(ask)),
            Step::Together { steps } => {
                for step in steps {
                    if let Step::Ask(ask) = step {
                        self.place(ask);
                    }
                }
            }
            _ => {}
        }
        // An answer in the very moment in which the link breaks.
        if matches!(step, Step::Send { .. }) && !self.is_broken && self.rng.chance(12) {
            let how = self.how();
            let link = Step::Link { how, after_ms: 0 };
            self.steps.push(Step::Together {
                steps: vec![step, link],
            });
            self.is_broken = true;
            self.mend();
            return;
        }
        // What was sent into a silent link arrives much later.
        if matches!(step, Step::Send { .. }) && !self.is_broken && self.rng.chance(8) {
            let at = self.rng.below(FROZEN.len());
            let (freeze, mend) = (Break::Freeze, Break::Mend);
            self.steps.push(Step::Link {
                how: freeze,
                after_ms: 0,
            });
            let link = Step::Link {
                how: mend,
                after_ms: FROZEN[at],
            };
            self.steps.push(Step::Together {
                steps: vec![step, link],
            });
            return;
        }
        self.steps.push(step);
        match self.rng.below(100) {
            0..=5 if !self.is_broken => {
                self.is_broken = true;
                self.steps.push(Step::Link {
                    how: Break::Cut,
                    after_ms: 0,
                });
            }
            0..=29 if self.is_broken => self.mend(),
            30..=33 => {
                let how = if self.rng.chance(50) {
                    Stop::Terminate
                } else {
                    Stop::Kill
                };
                self.steps.push(Step::RestartLinked { how });
            }
            34..=42 => self.turn(),
            43..=50 => self.go_on(),
            51..=60 => self.endorse(),
            _ => {}
        }
    }

    fn how(&mut self) -> Break {
        if self.rng.chance(60) {
            Break::Cut
        } else {
            Break::Freeze
        }
    }

    fn mend(&mut self) {
        if std::mem::take(&mut self.is_broken) {
            self.steps.push(Step::Link {
                how: Break::Mend,
                after_ms: 0,
            });
        }
    }

    fn place(&mut self, ask: &mut Ask) {
        let agent = ask.agent.clone().unwrap_or_else(|| ask.question.clone());
        let is_linked = self.rng.chance(60);
        ask.linked = *self.agents.entry(agent).or_insert(is_linked);
    }

    /// An agent of its own, so that no question of the others is disturbed.
    fn turn(&mut self) {
        self.turns += 1;
        let question = format!("t{}", self.turns);
        let mut ask = Ask {
            question: question.clone(),
            agent: None,
            mark: None,
            slow_report: false,
            overtaken: false,
            linked: false,
            prompt: Prompt::Turn {
                message: "I have changed {mark}.\n\nShall I run the tests of {mark}?".to_owned(),
            },
        };
        self.place(&mut ask);
        self.steps.push(Step::Ask(ask));
        self.resting.push(question);
    }

    fn go_on(&mut self) {
        if let Some(question) = self.resting.pop() {
            let how = if self.rng.chance(70) {
                Terminal::NewPrompt
            } else {
                Terminal::Close
            };
            self.steps.push(Step::Terminal {
                question,
                how,
                settle: true,
            });
        }
    }

    fn endorse(&mut self) {
        let Some(device) = self.late.clone() else {
            return;
        };
        let how = match self.rng.below(8) {
            0 => Endorse::Everyday,
            1 => Endorse::Stranger,
            2 => Endorse::OtherHub,
            3 => Endorse::OtherKeys,
            _ => Endorse::Honest,
        };
        self.steps.push(Step::Endorse {
            device,
            by: "phone".to_owned(),
            how,
        });
    }
}
