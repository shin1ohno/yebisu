//! The rules of docs/bell-report.md once more, written for clarity and not for
//! speed: every answer is found by reading the whole record again. It shares
//! no code with the report. One host, exact clocks, no damage.

use yebisu_bell_core::{
    desk::{Closed, Outcome},
    id::{DeviceId, PushId, QuestionId, RequestId},
    record::{EndedBy, Event, Handed, Line, PushPurpose, PushStatus, Seen},
    report::{Class, Reason},
};

const LIMIT: u64 = 10_000;

pub struct Slow<'l>(pub &'l [Line]);

impl Slow<'_> {
    pub fn waits(&self) -> Vec<(usize, QuestionId)> {
        let lines = self.0.iter().enumerate();
        lines
            .filter_map(|(at, line)| match line.event {
                Event::Wait { question, .. } => Some((at, question)),
                _ => None,
            })
            .collect()
    }

    pub fn paired(&self, before: usize) -> Vec<DeviceId> {
        let mut paired = Vec::new();
        for line in &self.0[..before] {
            match line.event {
                Event::DevicePaired { device, .. } => paired.push(device),
                Event::DeviceRevoked { device } => paired.retain(|held| *held != device),
                _ => {}
            }
        }
        paired.sort_unstable();
        paired.dedup();
        paired
    }

    fn after(&self, wait: usize, at: usize) -> u64 {
        self.0[at].at_ms - self.0[wait].at_ms
    }

    fn find(&self, from: usize, fits: impl Fn(&Event) -> bool) -> Option<usize> {
        (from..self.0.len()).find(|at| fits(&self.0[*at].event))
    }

    fn pushes(&self, asked: QuestionId, to: DeviceId, of: PushPurpose) -> Vec<(usize, PushId)> {
        let mut pushes: Vec<(usize, PushId)> = Vec::new();
        for (at, line) in self.0.iter().enumerate() {
            if let Event::PushSent {
                push,
                purpose,
                question,
                device,
                ..
            } = line.event
                && (purpose, question, device) == (of, Some(asked), to)
                && pushes.iter().all(|(_, held)| *held != push)
            {
                pushes.push((at, push));
            }
        }
        pushes
    }

    /// What Apple said about a push, or with `kept` what the hub noted about
    /// one that it did not send.
    fn results(&self, of: PushId, kept: bool) -> Vec<(usize, PushStatus)> {
        let lines = self.0.iter().enumerate();
        lines
            .filter_map(|(at, line)| match line.event {
                Event::PushResult {
                    push,
                    status,
                    attempt,
                    ..
                } if push == of && (attempt == 0) == kept => Some((at, status)),
                _ => None,
            })
            .collect()
    }

    /// Whether a push went to Apple at least once.
    fn left(&self, of: PushId) -> bool {
        let results = self.results(of, false);
        let tried = self.0.iter().any(|line| {
            matches!(line.event, Event::PushSent { push, attempt, .. }
                if push == of && attempt > 0)
        });
        let skipped = |(_, status): &(usize, PushStatus)| *status == PushStatus::Skipped;
        tried && (results.is_empty() || !results.iter().all(skipped))
    }

    /// The hub could send none of these, for another reason than the end.
    fn barred(&self, asks: &[(usize, PushId)]) -> bool {
        let kept = asks.iter().flat_map(|(_, push)| self.results(*push, true));
        !asks.iter().any(|(_, push)| self.left(*push))
            && kept
                .last()
                .is_some_and(|(_, status)| status != PushStatus::Skipped)
    }

    /// Whether the question was on the screen of the device.
    fn used(&self, asked: QuestionId, on: DeviceId) -> bool {
        self.0.iter().any(|line| match line.event {
            Event::Receipt {
                question,
                device,
                seen: Seen::Shown | Seen::Pressed,
                push,
                ..
            } => {
                let gone = self.pushes(asked, on, PushPurpose::Gone);
                (question, device) == (Some(asked), on)
                    && gone.iter().all(|(_, held)| *held != push)
            }
            Event::AnswerReceived {
                question, device, ..
            } => (question, device) == (asked, on),
            _ => false,
        })
    }

    /// Alerts for one push on the host's clock, and whether the device could open it.
    fn alerts(&self, of: PushId) -> Vec<(u64, bool)> {
        let mut alerts = Vec::new();
        for line in self.0 {
            if let Event::Receipt {
                push,
                seen: Seen::Received,
                device_ms,
                offset_ms,
                opened,
                ..
            } = line.event
                && push == of
            {
                let alert = (device_ms.checked_add_signed(offset_ms).unwrap(), opened);
                if !alerts.contains(&alert) {
                    alerts.push(alert);
                }
            }
        }
        alerts
    }

    /// When the question ended, and whether the agent did not need it any more.
    fn end(&self, wait: usize, of: QuestionId) -> Option<(usize, bool)> {
        let over = self.find(wait + 1, |event| {
            matches!(event, Event::Start { .. } | Event::Stop {})
        });
        let resolved = self.find(
            0,
            |event| matches!(event, Event::Resolved { question, .. } if *question == of),
        );
        match (resolved, over) {
            (Some(at), over) if over.is_none_or(|over| at < over) => {
                let Event::Resolved { by, reason, .. } = self.0[at].event else {
                    return None;
                };
                let withdrawn = by == EndedBy::AgentGone && reason == Closed::Withdrawn;
                Some((at, !(withdrawn && self.gave_up(wait, at))))
            }
            (_, over) => {
                let handed = self.find(
                    0,
                    |event| matches!(event, Event::HandedOver { question, .. } if *question == of),
                );
                handed
                    .map(|at| {
                        let known = !matches!(
                            self.0[at].event,
                            Event::HandedOver {
                                result: Handed::Unknown,
                                ..
                            }
                        );
                        (at, known)
                    })
                    .or(over.map(|at| (at, false)))
            }
        }
    }

    fn gave_up(&self, wait: usize, end: usize) -> bool {
        let Event::Wait { source: of, .. } = &self.0[wait].event else {
            return false;
        };
        (wait + 1..self.0.len()).any(|at| {
            let away = self.0[at].mono_ms.abs_diff(self.0[end].mono_ms);
            let near = away <= 1_000;
            let run = self.0[at].epoch == self.0[end].epoch;
            run && match &self.0[at].event {
                Event::Stop {} => near || (at > end && away <= 10_000),
                Event::Gap { source } => near && (source == of || source == "sources"),
                _ => false,
            }
        })
    }

    pub fn class(&self, wait: usize, of: QuestionId, on: DeviceId) -> (Class, Option<Reason>) {
        let asks = self.pushes(of, on, PushPurpose::Ask);
        let begun = self.0[wait].at_ms;
        let alerts: Vec<_> = asks
            .iter()
            .flat_map(|(_, push)| self.alerts(*push))
            .collect();
        match alerts[..] {
            [] => {}
            [(_, false)] => return (Class::Never, Some(Reason::NotOpened)),
            [(at, true)] if at <= begun + LIMIT => return (Class::Arrived, None),
            [_] => return (Class::Late, None),
            _ => return (Class::Twice, None),
        }
        let gone = self.pushes(of, on, PushPurpose::Gone);
        let told = gone.iter().any(|(_, push)| !self.alerts(*push).is_empty());
        let revoked = self.find(
            wait,
            |event| matches!(event, Event::DeviceRevoked { device } if *device == on),
        );
        if revoked.is_some_and(|at| self.after(wait, at) <= LIMIT) {
            return (Class::NotNeeded, Some(Reason::DeviceRevoked));
        }
        let results: Vec<(usize, PushStatus)> = asks
            .iter()
            .flat_map(|(_, push)| self.results(*push, false))
            .filter(|(_, status)| *status != PushStatus::Skipped)
            .collect();
        let end = self.end(wait, of);
        if let Some((end, true)) = end
            && !self.barred(&asks)
            && self.after(wait, end) <= LIMIT
        {
            if results.iter().all(|(at, _)| *at > end) {
                return (Class::NotNeeded, Some(Reason::EndedBeforeSent));
            }
            if told {
                return (Class::NotNeeded, Some(Reason::EndedOnTheWay));
            }
        }
        let said = |wanted: &[PushStatus]| results.iter().any(|(_, was)| wanted.contains(was));
        let reason = if told {
            Reason::OnlyGone
        } else if said(&[PushStatus::Accepted]) && self.used(of, on) {
            Reason::NoAlertReceipt
        } else if said(&[PushStatus::Accepted]) {
            Reason::AcceptedByApple
        } else if let Some((_, last)) = results.last() {
            if *last == PushStatus::Unreachable {
                Reason::AppleUnreachable
            } else {
                Reason::RefusedByApple
            }
        } else if self.barred(&asks) {
            Reason::NotSent
        } else if end.is_some_and(|(at, real)| !real && self.after(wait, at) <= LIMIT) {
            Reason::ProgramStopped
        } else if asks.iter().any(|(_, push)| self.left(*push)) {
            Reason::NoResult
        } else {
            Reason::NotSent
        };
        (Class::Never, Some(reason))
    }

    /// How long after the wait the device first alerted with a question it
    /// could open.
    pub fn notice(&self, wait: usize, of: QuestionId, on: DeviceId) -> Option<u64> {
        let asks = self.pushes(of, on, PushPurpose::Ask);
        let alerts = asks.iter().flat_map(|(_, push)| self.alerts(*push));
        let opened = alerts.filter(|(_, opened)| *opened);
        opened.map(|(at, _)| at - self.0[wait].at_ms).min()
    }

    /// Whether every receipt that could change the class would be here by now.
    pub fn settled(&self, wait: usize, of: QuestionId, on: DeviceId) -> bool {
        let removed = self.find(
            wait,
            |event| matches!(event, Event::DeviceRevoked { device } if *device == on),
        );
        if removed.is_some() || self.class(wait, of, on).0 == Class::Twice {
            return true;
        }
        let asks = self.pushes(of, on, PushPurpose::Ask);
        asks.iter().all(|(sent, push)| {
            let refused = [PushStatus::Gone, PushStatus::Limited, PushStatus::Rejected];
            let results = self.results(*push, false);
            let said_no =
                !results.is_empty() && results.iter().all(|(_, was)| refused.contains(was));
            !self.left(*push)
                || said_no
                || !self.alerts(*push).is_empty()
                || self.0[*sent..].iter().any(|line| match line.event {
                    Event::Receipt {
                        device,
                        device_ms,
                        offset_ms,
                        ..
                    } if device == on => {
                        let at = device_ms.checked_add_signed(offset_ms).unwrap();
                        at > self.0[*sent].at_ms + LIMIT
                    }
                    _ => false,
                })
        })
    }

    /// The `seq` of every line that says an answer went wrong.
    pub fn wrong(&self) -> Vec<u64> {
        (0..self.0.len())
            .filter(|at| self.is_wrong(*at))
            .map(|at| self.0[at].seq)
            .collect()
    }

    fn is_wrong(&self, at: usize) -> bool {
        match self.0[at].event {
            Event::Wait { question: of, .. } => self.earlier(
                at,
                |event| matches!(event, Event::Wait { question, .. } if *question == of),
            ),
            Event::Committed {
                question,
                device,
                request,
                ..
            } => self.wrong_commit(at, question, (device, request)),
            Event::HandedOver {
                question,
                request,
                result,
            } => self.wrong_hand_over(at, question, request, result),
            Event::AnswerDecided {
                question: of,
                request: by,
                outcome: Outcome::Applied,
                ..
            } => !self.0.iter().any(|line| {
                matches!(line.event, Event::Committed { question, request, .. }
                        if (question, request) == (of, by))
            }),
            _ => false,
        }
    }

    fn earlier(&self, at: usize, fits: impl Fn(&Event) -> bool) -> bool {
        self.0[..at].iter().any(|line| fits(&line.event))
    }

    fn wrong_commit(&self, at: usize, of: QuestionId, by: (DeviceId, RequestId)) -> bool {
        let wait = self
            .waits()
            .into_iter()
            .find(|(wait, held)| *wait < at && *held == of);
        let Some((wait, _)) = wait else { return true };
        let Event::Wait {
            answerable,
            expires_ms,
            ..
        } = self.0[wait].event
        else {
            return true;
        };
        let received: Vec<QuestionId> = self
            .0
            .iter()
            .filter_map(|line| match line.event {
                Event::AnswerReceived {
                    question,
                    device,
                    request,
                    ..
                } if (device, request) == by => Some(question),
                _ => None,
            })
            .collect();
        let restarted = self.0[wait].epoch != self.0[at].epoch;
        let lived = expires_ms.saturating_sub(self.0[wait].at_ms) + 1_000;
        let removed = self.0[..at].iter().rev().find_map(|line| match line.event {
            Event::DeviceRevoked { device } if device == by.0 => Some(true),
            Event::DevicePaired { device, .. } if device == by.0 => Some(false),
            _ => None,
        });
        !received.contains(&of)
            || !answerable
            || restarted
            || removed == Some(true)
            || self.after(wait, at) > lived
            || self.earlier(at, |event| match event {
                Event::Resolved { question, .. } => *question == of,
                Event::Committed {
                    question,
                    device,
                    request,
                    ..
                } => *question == of || (*device, *request) == by,
                _ => false,
            })
    }

    fn wrong_hand_over(&self, at: usize, of: QuestionId, by: RequestId, how: Handed) -> bool {
        let commit = (0..at).find_map(|line| match self.0[line].event {
            Event::Committed {
                question, request, ..
            } if question == of => Some((line, request)),
            _ => None,
        });
        let Some((accepted, press)) = commit else {
            return true;
        };
        let restarted = self.0[accepted].epoch != self.0[at].epoch;
        let ended = self.earlier(
            at,
            |event| matches!(event, Event::Resolved { question, .. } if *question == of),
        );
        press != by
            || (restarted && how != Handed::Unknown)
            || (ended && how != Handed::Lost)
            || self.earlier(
                at,
                |event| matches!(event, Event::HandedOver { question, .. } if *question == of),
            )
    }
}
