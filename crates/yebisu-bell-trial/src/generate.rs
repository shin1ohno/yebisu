//! Draws schedules from a seed. The generator only keeps them possible; what
//! has to come out is decided by the oracle, from what really happened.

use serde_json::json;

use crate::rng::Rng;
use crate::schedule::{Ask, Choose, DevicePlan, Kind, Level, Pick, Press, Prompt, Schedule, Step};

mod trouble;
pub mod wide;

const HOUR_MS: i64 = 3_600_000;
const DAY_MS: u64 = 86_400_000;

/// What the generator remembers of a question.
struct Question {
    name: String,
    agent: String,
    mark: String,
    prompt: Prompt,
    /// Not certainly, only as far as the schedule's own order tells.
    open: bool,
    /// Its tool runs on after an approval until a `report` step.
    slow: bool,
}

struct Draw {
    rng: Rng,
    devices: Vec<DevicePlan>,
    revoked: Vec<String>,
    questions: Vec<Question>,
    unsent: Vec<String>,
    sent: Vec<String>,
    held: Vec<String>,
    steps: Vec<Step>,
    restarts: usize,
}

/// The schedule with this number. `slow` allows schedules that wait for a
/// question to expire, which takes over a minute with the real program.
pub fn schedule(seed: &str, number: u64, slow: bool) -> Schedule {
    let mut rng = Rng::new(seed, number);
    let mut devices = vec![device(&mut rng, "phone", Kind::Phone)];
    if rng.chance(50) {
        devices.push(device(&mut rng, "tablet", Kind::Tablet));
    }
    if rng.chance(70) {
        devices.push(device(&mut rng, "watch", Kind::Watch));
    }
    let expiring = slow && rng.chance(8);
    let count = 6 + rng.below(14);
    let mut draw = Draw {
        rng,
        devices,
        revoked: Vec::new(),
        questions: Vec::new(),
        unsent: Vec::new(),
        sent: Vec::new(),
        held: Vec::new(),
        steps: Vec::new(),
        restarts: 0,
    };
    draw.ask();
    for _ in 0..count {
        draw.step();
    }
    if expiring {
        draw.expire();
    }
    draw.finish();
    Schedule {
        v: 1,
        name: format!("random-{number}"),
        about: String::new(),
        lifetime_ms: if expiring { 4_000 } else { DAY_MS },
        linked: false,
        devices: draw.devices,
        steps: draw.steps,
    }
}

fn device(rng: &mut Rng, name: &str, kind: Kind) -> DevicePlan {
    let clock_ms = if rng.chance(40) {
        rng.between(-12, 12) * HOUR_MS
    } else {
        0
    };
    DevicePlan {
        name: name.to_owned(),
        kind,
        clock_ms,
        push: rng.chance(90),
        late: false,
    }
}

impl Draw {
    /// One action. The numbers are shares: the usual way is the most frequent.
    fn step(&mut self) {
        match self.rng.below(100) {
            0..=17 => self.ask(),
            18..=21 => self.burst(),
            22..=23 => self.cut(),
            24..=41 => {
                if let Some(press) = self.honest() {
                    self.send(press);
                }
            }
            42..=49 => {
                if let Some(press) = self.honest() {
                    self.unsent.push(press);
                }
            }
            50..=57 => self.send_late(),
            58..=61 => self.send_again(),
            62..=67 => self.together(),
            68..=72 => self.terminal(),
            73..=74 => self.restart(),
            75..=79 => self.network(),
            80..=82 => self.apple(),
            83 => self.revoke(),
            84..=86 => self.receipts(),
            87..=95 => self.attack(),
            96..=97 => self.noise(),
            98 => self.report(None),
            _ => {
                let ms = u64::try_from(self.rng.below(40)).unwrap_or_default();
                self.steps.push(Step::Pause { ms });
            }
        }
    }

    fn finish(&mut self) {
        for press in std::mem::take(&mut self.unsent) {
            if self.rng.chance(70) {
                self.send(press);
            }
        }
        while self.questions.iter().any(|question| question.slow) {
            self.report(None);
        }
    }

    /// The tool of a slow question ends: of this agent, or of any.
    fn report(&mut self, agent: Option<&str>) {
        let of = |question: &Question| agent.is_none_or(|agent| question.agent == agent);
        let slow = self.questions.iter_mut().find(|q| q.slow && of(q));
        if let Some(question) = slow {
            question.slow = false;
            let question = question.name.clone();
            self.steps.push(Step::Report { question });
        }
    }

    fn prompt(&mut self) -> Prompt {
        let bash = |command: &str, pad_to| Prompt::Bash {
            command: command.to_owned(),
            pad_to,
        };
        let options = |count: usize| {
            [
                "Left",
                "右側",
                "Both, but only if that is as easy to change later as it is to do now, and not \
                 otherwise (最後まで読んでください)",
                "None of them",
            ][..count]
                .iter()
                .map(|label| (*label).to_owned())
                .collect::<Vec<_>>()
        };
        match self.rng.below(12) {
            0 if self.rng.chance(40) => bash("git push --force origin {mark}", None),
            0 => bash("echo {mark}", Some(1500)),
            1 => bash("printf '\u{202e}{mark}\u{200b}'", None),
            2 => Prompt::Edit {
                path: "notes.txt".to_owned(),
                old: "one {mark}".to_owned(),
                new: "two {mark}".to_owned(),
            },
            3 => Prompt::Write {
                path: "{mark}.txt".to_owned(),
                content: "新しい {mark}".to_owned(),
            },
            4 => Prompt::Plan {
                plan: "# {mark}\n\n1. First\n2. Then".to_owned(),
            },
            5 => Prompt::Mcp {
                name: "lookup".to_owned(),
                arguments: json!({ "query": "{mark}" }),
            },
            6..=8 => {
                let count = 1 + self.rng.below(3);
                let questions = (0..count)
                    .map(|index| Choose {
                        question: format!("Question {index} of {{mark}}?"),
                        header: format!("Part {index}"),
                        options: options(2 + self.rng.below(3)),
                        multi: self.rng.chance(30),
                    })
                    .collect();
                Prompt::Choose { questions }
            }
            _ => bash("make {mark}", None),
        }
    }

    fn new_question(&mut self) -> Ask {
        let number = self.questions.len() + 1;
        let name = format!("q{number}");
        // A session asks again only after its last question is over.
        let idle: Vec<usize> = (0..self.questions.len())
            .filter(|at| {
                let agent = &self.questions[*at].agent;
                !self.questions.iter().any(|q| q.open && q.agent == *agent)
            })
            .collect();
        let earlier = self.rng.pick(&idle).copied();
        let same_agent = earlier.filter(|_| self.rng.chance(70));
        let agent = same_agent.map_or_else(
            || format!("agent{number}"),
            |at| self.questions[at].agent.clone(),
        );
        // Often exactly the same text: the hardest case for a late answer.
        let twin = same_agent.filter(|_| self.rng.chance(60)).or_else(|| {
            let any = self.any_question(true);
            any.filter(|_| same_agent.is_none() && self.rng.chance(10))
        });
        let (mark, prompt) = match twin {
            Some(at) => {
                let twin = &self.questions[at];
                (twin.mark.clone(), twin.prompt.clone())
            }
            None => (name.clone(), self.prompt()),
        };
        // A session goes on only after its tool has ended.
        self.report(Some(&agent));
        // A plan or a question ends at once.
        let is_call = !matches!(prompt, Prompt::Plan { .. } | Prompt::Choose { .. });
        let slow = is_call && self.rng.chance(20);
        self.questions.push(Question {
            name: name.clone(),
            agent: agent.clone(),
            mark: mark.clone(),
            prompt: prompt.clone(),
            open: true,
            slow,
        });
        Ask {
            question: name,
            agent: Some(agent),
            mark: Some(mark),
            slow_report: slow,
            overtaken: self.rng.chance(6),
            linked: false,
            prompt,
        }
    }

    fn ask(&mut self) {
        if self.questions.iter().filter(|q| q.open).count() < 5 {
            let ask = self.new_question();
            self.steps.push(Step::Ask(ask));
        }
    }

    fn burst(&mut self) {
        let mut asks: Vec<Ask> = Vec::new();
        for _ in 0..2 + self.rng.below(3) {
            let ask = self.new_question();
            // Two equal texts at the same moment could not be told apart, not
            // even by a person.
            if asks.iter().any(|other| other.mark == ask.mark) {
                self.questions.pop();
            } else {
                asks.push(ask);
            }
        }
        self.steps.push(Step::Burst { asks });
    }

    fn any_question(&mut self, open: bool) -> Option<usize> {
        let fitting: Vec<usize> = (0..self.questions.len())
            .filter(|at| !open || self.questions[*at].open)
            .collect();
        self.rng.pick(&fitting).copied()
    }

    fn any_device(&mut self) -> DevicePlan {
        let at = self.rng.below(self.devices.len());
        self.devices[at].clone()
    }

    fn new_press(&self) -> String {
        let made = self
            .steps
            .iter()
            .filter(|step| matches!(step, Step::Press(_)))
            .count();
        format!("p{}", made + 1)
    }

    /// A press of a person who read the card.
    fn honest(&mut self) -> Option<String> {
        let open = self.rng.chance(85);
        let at = self.any_question(open)?;
        let device = self.any_device();
        Some(self.press(at, &device, |_| {}))
    }

    fn press(&mut self, at: usize, device: &DevicePlan, change: impl FnOnce(&mut Press)) -> String {
        let name = self.new_press();
        let pick = self.choice(at);
        let level = match self.rng.below(10) {
            0 => Level::Locked,
            1 => Level::Unlocked,
            2 if device.kind.has_presence() => Level::Presence,
            _ => Level::Needed,
        };
        let mut press = Press {
            press: name.clone(),
            device: device.name.clone(),
            question: self.questions[at].name.clone(),
            pick,
            level,
            sign_with: None,
            alter: None,
            digest_of: None,
            request_of: None,
            session_of: None,
            signed_for: None,
            fooled: false,
            mirrored: self.rng.chance(50),
        };
        change(&mut press);
        self.steps.push(Step::Press(press));
        name
    }

    /// Something the card offers.
    fn choice(&mut self, at: usize) -> Pick {
        let prompt = self.questions[at].prompt.clone();
        if let Prompt::Choose { questions } = prompt {
            if self.rng.chance(20) {
                let words = questions.iter().map(|_| "自分の言葉 {mark}".to_owned());
                return Pick::Words(words.collect());
            }
            let labels = questions
                .iter()
                .map(|question| {
                    let mut labels: Vec<String> = question
                        .options
                        .iter()
                        .filter(|_| question.multi && self.rng.chance(50))
                        .cloned()
                        .collect();
                    if labels.is_empty() {
                        labels.extend(self.rng.pick(&question.options).cloned());
                    }
                    labels
                })
                .collect();
            return Pick::Options(labels);
        }
        match self.rng.below(10) {
            0..=5 => Pick::Allow,
            6..=7 => Pick::Deny,
            _ => Pick::Reply("まず {mark} を見て".to_owned()),
        }
    }

    fn close(&mut self, press: &str) {
        let question = self.steps.iter().find_map(|step| match step {
            Step::Press(plan) if plan.press == press && plan.sign_with.is_none() => {
                Some(plan.question.clone())
            }
            _ => None,
        });
        for known in &mut self.questions {
            // A guess: if the answer is refused, the question simply stays.
            known.open &= question.as_ref() != Some(&known.name);
        }
    }

    fn send(&mut self, press: String) {
        self.close(&press);
        let times = if self.rng.chance(20) { 2 } else { 1 };
        self.steps.push(Step::Send {
            press: press.clone(),
            times,
        });
        self.sent.push(press);
    }

    fn send_late(&mut self) {
        if !self.unsent.is_empty() {
            let at = self.rng.below(self.unsent.len());
            let press = self.unsent.remove(at);
            self.send(press);
        }
    }

    fn send_again(&mut self) {
        if let Some(press) = self.rng.pick(&self.sent).cloned() {
            self.steps.push(Step::Send { press, times: 1 });
        }
    }
}
