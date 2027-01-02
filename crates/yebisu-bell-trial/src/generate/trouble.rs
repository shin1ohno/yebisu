//! The unusual actions: races, restarts, bad networks, lost devices, attacks.

use super::{Draw, HOUR_MS};
use crate::schedule::{
    Alter, AppleAnswer, Cut, Forgery, Level, Malformed, Nowhere, Order, Pick, Probe, Prompt,
    ReceiptMode, Signer, Step, Stop, Terminal,
};

impl Draw {
    /// Several things at the same instant, mostly around one question.
    pub(super) fn together(&mut self) {
        let Some(at) = self.any_question(true) else {
            return;
        };
        let mut steps = Vec::new();
        for device in self.devices.clone() {
            if self.rng.chance(80) {
                let press = self.press(at, &device, |_| {});
                self.close(&press);
                self.sent.push(press.clone());
                steps.push(Step::Send { press, times: 1 });
            }
        }
        if self.rng.chance(35) {
            let ways = [Terminal::Kill, Terminal::ToolRan, Terminal::Refuse];
            let how = self.rng.pick(&ways).copied().unwrap_or(Terminal::Kill);
            steps.push(Step::Terminal {
                question: self.questions[at].name.clone(),
                how,
                settle: false,
            });
            self.questions[at].open = false;
        }
        if let Some(press) = self
            .rng
            .pick(&self.sent)
            .cloned()
            .filter(|_| self.rng.chance(20))
        {
            steps.push(Step::Send { press, times: 1 });
        }
        if self.restarts < 2 && self.rng.chance(10) {
            self.restarts += 1;
            steps.push(Step::Restart { how: Stop::Kill });
            for question in &mut self.questions {
                question.open = false;
            }
        }
        if !steps.is_empty() {
            self.steps.push(Step::Together { steps });
        }
    }

    pub(super) fn terminal(&mut self) {
        let Some(at) = self.any_question(true) else {
            return;
        };
        let ways = [
            Terminal::Kill,
            Terminal::ToolRan,
            Terminal::Refuse,
            Terminal::Started,
            Terminal::NewPrompt,
        ];
        let how = self.rng.pick(&ways).copied().unwrap_or(Terminal::Kill);
        // The dialog stays open behind a new prompt.
        self.questions[at].open = how == Terminal::NewPrompt;
        self.steps.push(Step::Terminal {
            question: self.questions[at].name.clone(),
            how,
            settle: self.rng.chance(70),
        });
    }

    pub(super) fn restart(&mut self) {
        if self.restarts < 2 {
            self.restarts += 1;
            let how = if self.rng.chance(50) {
                Stop::Kill
            } else {
                Stop::Terminate
            };
            self.steps.push(Step::Restart { how });
            for question in &mut self.questions {
                question.open = false;
            }
        }
    }

    /// A restart in the middle of an answer, and the same press once more.
    pub(super) fn cut(&mut self) {
        let Some(at) = self.any_question(true).filter(|_| self.restarts < 2) else {
            return;
        };
        self.restarts += 1;
        let device = self.any_device();
        let press = self.press(at, &device, |_| {});
        let at = if self.rng.chance(50) {
            Cut::Committed
        } else {
            Cut::Printed
        };
        let again = press.clone();
        self.steps.push(Step::Cut { press, at });
        for question in &mut self.questions {
            question.open = false;
        }
        self.send(again);
    }

    pub(super) fn network(&mut self) {
        let device = self.any_device().name;
        if let Some(at) = self.held.iter().position(|held| *held == device) {
            self.held.remove(at);
            let orders = [
                Order::AsSent,
                Order::Reversed,
                Order::Twice,
                Order::Newest,
                Order::Lost,
            ];
            let order = self.rng.pick(&orders).copied().unwrap_or(Order::AsSent);
            if self.rng.chance(50) {
                let by_ms = self.rng.between(1, 48) * HOUR_MS;
                let device = device.clone();
                self.steps.push(Step::Clock { device, by_ms });
            }
            self.steps.push(Step::Release { device, order });
        } else {
            self.held.push(device.clone());
            self.steps.push(Step::Hold { device });
        }
    }

    pub(super) fn apple(&mut self) {
        let device = self.any_device();
        if !device.push || self.revoked.contains(&device.name) {
            return;
        }
        if self.rng.chance(30) {
            self.steps.push(Step::Token {
                device: device.name,
            });
            return;
        }
        let troubles = [
            (503, "ServiceUnavailable", 0),
            (500, "InternalServerError", 0),
            (403, "ExpiredProviderToken", 0),
            (410, "Unregistered", 0),
            (0, "", 0),
            (200, "", 150),
        ];
        let (status, reason, delay_ms) = self.rng.pick(&troubles).copied().unwrap_or((200, "", 0));
        self.steps.push(Step::Apple {
            device: device.name,
            answers: vec![AppleAnswer {
                status,
                reason: reason.to_owned(),
                delay_ms,
            }],
        });
    }

    pub(super) fn revoke(&mut self) {
        // The phone stays, so that somebody can always look.
        let device = self.any_device().name;
        if device != "phone" && !self.revoked.contains(&device) {
            self.revoked.push(device.clone());
            self.steps.push(Step::Revoke {
                device,
                by_itself: self.rng.chance(40),
            });
        }
    }

    pub(super) fn receipts(&mut self) {
        let device = self.any_device().name;
        if self.revoked.contains(&device) {
            return;
        }
        let how = match self.rng.below(10) {
            0..=5 => ReceiptMode::Send,
            6..=8 => ReceiptMode::Again,
            _ => ReceiptMode::Forged,
        };
        self.steps.push(Step::Receipts { device, how });
    }

    pub(super) fn attack(&mut self) {
        let Some(at) = self.any_question(true) else {
            return;
        };
        let device = self.any_device();
        let others: Vec<usize> = (0..self.questions.len()).filter(|q| *q != at).collect();
        let other = self.rng.pick(&others).copied().unwrap_or(at);
        let other = self.questions[other].name.clone();
        // Mostly the device's own number; now and then another device's.
        let any = self.rng.chance(20);
        let own: Vec<String> = self
            .sent
            .iter()
            .filter(|press| any || self.device_of(press) == Some(&device.name))
            .cloned()
            .collect();
        let earlier = self.rng.pick(&own).cloned();
        let bearer = (!self.revoked.contains(&device.name)).then(|| device.name.clone());
        let which = self.rng.below(14);
        let press = self.press(at, &device, |press| match which {
            0 => press.sign_with = Some(Signer::Stranger),
            1 => {
                press.sign_with = Some(Signer::Everyday);
                press.level = Level::Presence;
            }
            2 => press.alter = Some(Alter::Question(other)),
            3 => press.alter = Some(Alter::Host),
            4 => press.alter = Some(Alter::Request),
            5 => press.alter = Some(Alter::Time),
            6 | 12 | 13 => press.digest_of = Some(other),
            7 => press.signed_for = Some(Nowhere::UnknownQuestion),
            8 => press.signed_for = Some(Nowhere::UnknownHost),
            9 => press.request_of = earlier,
            10 => {
                press.sign_with = Some(Signer::Stranger);
                press.session_of = bearer;
            }
            _ => press.pick = Pick::Invented,
        });
        self.steps.push(Step::Send {
            press: press.clone(),
            times: 1,
        });
        self.sent.push(press);
    }

    fn device_of(&self, press: &str) -> Option<&String> {
        self.steps.iter().find_map(|step| match step {
            Step::Press(plan) if plan.press == press => Some(&plan.device),
            _ => None,
        })
    }

    /// Attacks that are not answers.
    pub(super) fn noise(&mut self) {
        let device = self.any_device().name;
        let Some(at) = self.any_question(true) else {
            return;
        };
        let question = self.questions[at].name.clone();
        let approval = !matches!(self.questions[at].prompt, Prompt::Choose { .. });
        if self.revoked.contains(&device) {
            return;
        }
        match self.rng.below(3) {
            0 if approval => {
                let kinds = [
                    Malformed::Truncated,
                    Malformed::Oversized,
                    Malformed::WrongVersion,
                    Malformed::LongReply,
                    Malformed::ExtraPart,
                    Malformed::Deep,
                ];
                let how = self.rng.pick(&kinds).copied();
                self.steps.push(Step::Malformed {
                    device,
                    question,
                    how: how.unwrap_or(Malformed::NotJson),
                });
            }
            1 => {
                let kinds = [
                    Probe::NoSession,
                    Probe::StrangerSession,
                    Probe::ChallengeTwice,
                ];
                let how = self.rng.pick(&kinds).copied().unwrap_or(Probe::NoSession);
                self.steps.push(Step::Probe { how, device });
            }
            _ => {
                let kinds = [Forgery::WrongKey, Forgery::ChangedText, Forgery::NewDigest];
                let how = self.rng.pick(&kinds).copied().unwrap_or(Forgery::WrongKey);
                self.steps.push(Step::ForgedPush {
                    device: device.clone(),
                    question,
                    how,
                });
                if how == Forgery::NewDigest {
                    let plan = self.devices.iter().find(|d| d.name == device).cloned();
                    if let Some(plan) = plan {
                        let press = self.press(at, &plan, |press| press.fooled = true);
                        self.steps.push(Step::Send { press, times: 1 });
                    }
                }
            }
        }
    }

    pub(super) fn expire(&mut self) {
        if let Some(at) = self.any_question(true) {
            let question = self.questions[at].name.clone();
            let device = self.any_device();
            let early = self.press(at, &device, |_| {});
            self.steps.push(Step::Expire { question });
            self.steps.push(Step::Send {
                press: early,
                times: 1,
            });
            for question in &mut self.questions {
                question.open = false;
            }
            self.ask();
        }
    }
}
