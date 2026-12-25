//! Records written by hand, line by line, for the tests of the report.

use yebisu_bell_core::{
    desk::{Closed, Outcome},
    id::{DeviceId, Epoch, HostId, PushId, QuestionId, RequestId},
    record::{EndedBy, Event, Handed, Line, PushPurpose, PushStatus, Seen},
    report::{Options, Record, Report, Role, Row, compare},
    trust::Level,
};

/// 2026-12-24 00:00:00 UTC.
pub const T0: u64 = 1_798_070_400_000;
pub const HOUR: u64 = 3_600_000;

pub const HUB: HostId = HostId::from_bytes([1; 32]);
pub const SATELLITE: HostId = HostId::from_bytes([2; 32]);
pub const PHONE: DeviceId = device(1);
pub const TABLET: DeviceId = device(2);
pub const WATCH: DeviceId = device(3);

const fn id(kind: u8, number: u16) -> [u8; 16] {
    let [high, low] = number.to_be_bytes();
    [high, low, kind, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, kind]
}

pub const fn question(number: u16) -> QuestionId {
    QuestionId::from_bytes(id(0xa1, number))
}

pub const fn device(number: u16) -> DeviceId {
    DeviceId::from_bytes(id(0xd1, number))
}

pub const fn push(number: u16) -> PushId {
    PushId::from_bytes(id(0xb1, number))
}

pub const fn request(number: u16) -> RequestId {
    RequestId::from_bytes(id(0xc1, number))
}

/// The device's clock: what to add for the host's, and the error of that.
#[derive(Clone, Copy)]
pub struct Watch {
    pub offset_ms: i64,
    pub error_ms: u64,
}

pub const TRUE: Watch = Watch {
    offset_ms: 0,
    error_ms: 0,
};

/// One host's record while it is written. Moments are milliseconds after [`T0`].
pub struct Book {
    pub lines: Vec<Line>,
    host: HostId,
    epoch: u8,
    /// When the current run started; its monotonic clock counts from there.
    started: u64,
    /// The host's wall clock against the true time.
    pub wall_off: i64,
    /// Time during which the monotonic clock stood still.
    pub asleep: u64,
    /// What `seen_ms` lies before a wait line.
    pub lead: u64,
    pub agent: &'static str,
    pub source: &'static str,
    pub answerable: bool,
    pub lifetime: u64,
    /// Somebody is at the terminal of the next questions.
    pub held: u64,
}

impl Book {
    /// The hub's record: started, and the iPhone is paired.
    pub fn hub() -> Self {
        let mut book = Self::bare(HUB);
        book.start(0, "0.1.1");
        book.pair(1, PHONE, "phone");
        book
    }

    pub fn satellite() -> Self {
        Self::satellite_with_clock(0)
    }

    /// Another host whose clock is `off` ms ahead of the hub's.
    pub fn satellite_with_clock(off: i64) -> Self {
        let mut book = Self::bare(SATELLITE);
        book.wall_off = off;
        book.epoch = 100;
        book.start(0, "0.1.1");
        book
    }

    pub fn bare(host: HostId) -> Self {
        Self {
            lines: Vec::new(),
            host,
            epoch: 0,
            started: 0,
            wall_off: 0,
            asleep: 0,
            lead: 0,
            agent: "claude",
            source: "claude_hook",
            answerable: true,
            lifetime: 24 * HOUR,
            held: 0,
        }
    }

    pub fn event(&mut self, at: u64, event: Event) -> &mut Self {
        let seq = self.lines.last().map_or(1, |line| line.seq + 1);
        self.lines.push(Line {
            seq,
            at_ms: self.wall(at),
            mono_ms: at.saturating_sub(self.started).saturating_sub(self.asleep),
            epoch: Epoch::from_bytes([self.epoch; 16]),
            event,
        });
        self
    }

    pub fn wall(&self, at: u64) -> u64 {
        (T0 + at).checked_add_signed(self.wall_off).unwrap()
    }

    pub fn start(&mut self, at: u64, version: &str) -> &mut Self {
        self.epoch += 1;
        self.started = at;
        let start = Event::Start {
            host: self.host,
            version: version.to_owned(),
        };
        self.event(at, start)
    }

    pub fn stop(&mut self, at: u64) -> &mut Self {
        self.event(at, Event::Stop {})
    }

    pub fn gap(&mut self, at: u64, source: &str) -> &mut Self {
        let source = source.to_owned();
        self.event(at, Event::Gap { source })
    }

    pub fn pair(&mut self, at: u64, device: DeviceId, kind: &str) -> &mut Self {
        let kind = kind.to_owned();
        self.event(
            at,
            Event::DevicePaired {
                device,
                kind,
                by: None,
            },
        )
    }

    pub fn revoke(&mut self, at: u64, device: DeviceId) -> &mut Self {
        self.event(at, Event::DeviceRevoked { device })
    }

    pub fn wait(&mut self, at: u64, number: u16) -> &mut Self {
        self.wait_of(at, number, self.host)
    }

    pub fn wait_of(&mut self, at: u64, number: u16, host: HostId) -> &mut Self {
        let wait = Event::Wait {
            question: question(number),
            host,
            agent: self.agent.to_owned(),
            source: self.source.to_owned(),
            kind: "approval".to_owned(),
            answerable: self.answerable,
            seen_ms: self.wall(at) - self.lead,
            expires_ms: self.wall(at) + self.lifetime,
            held_ms: self.held,
        };
        self.event(at, wait)
    }

    pub fn sent(
        &mut self,
        at: u64,
        purpose: PushPurpose,
        pushed: u16,
        number: u16,
        device: DeviceId,
    ) -> &mut Self {
        let sent = Event::PushSent {
            push: push(pushed),
            purpose,
            question: Some(question(number)),
            device,
            attempt: 1,
        };
        self.event(at, sent)
    }

    pub fn result(
        &mut self,
        at: u64,
        pushed: u16,
        device: DeviceId,
        status: PushStatus,
    ) -> &mut Self {
        let reason = matches!(status, PushStatus::Rejected | PushStatus::Gone)
            .then(|| "BadDeviceToken".to_owned());
        let result = Event::PushResult {
            push: push(pushed),
            device,
            attempt: 1,
            status,
            reason,
            took_ms: 80,
        };
        self.event(at, result)
    }

    /// An asking push that never leaves the hub, with the word for it.
    pub fn kept(
        &mut self,
        at: u64,
        pushed: u16,
        number: u16,
        device: DeviceId,
        status: PushStatus,
        reason: &str,
    ) -> &mut Self {
        let sent = Event::PushSent {
            push: push(pushed),
            purpose: PushPurpose::Ask,
            question: Some(question(number)),
            device,
            attempt: 0,
        };
        let result = Event::PushResult {
            push: push(pushed),
            device,
            attempt: 0,
            status,
            reason: Some(reason.to_owned()),
            took_ms: 0,
        };
        self.event(at, sent).event(at, result)
    }

    /// An asking push that Apple accepts 100 ms later.
    pub fn ask(&mut self, at: u64, pushed: u16, number: u16, device: DeviceId) -> &mut Self {
        self.sent(at, PushPurpose::Ask, pushed, number, device)
            .result(at + 100, pushed, device, PushStatus::Accepted)
    }

    pub fn gone(&mut self, at: u64, pushed: u16, number: u16, device: DeviceId) -> &mut Self {
        self.sent(at, PushPurpose::Gone, pushed, number, device)
            .result(at + 100, pushed, device, PushStatus::Accepted)
    }

    /// A receipt that reaches the hub at `at` about something the device did
    /// at `was`, told on the device's own clock.
    pub fn receipt(
        &mut self,
        at: u64,
        was: u64,
        seen: Seen,
        pushed: u16,
        number: u16,
        by: (DeviceId, Watch),
    ) -> &mut Self {
        let (device, watch) = by;
        let device_ms = (T0 + was).checked_add_signed(-watch.offset_ms).unwrap();
        let receipt = Event::Receipt {
            push: push(pushed),
            question: Some(question(number)),
            device,
            seen,
            device_ms,
            offset_ms: watch.offset_ms,
            error_ms: watch.error_ms,
            opened: true,
            surface: "phone".to_owned(),
        };
        self.event(at, receipt)
    }

    pub fn received(&mut self, at: u64, pushed: u16, number: u16, device: DeviceId) -> &mut Self {
        self.receipt(at + 50, at, Seen::Received, pushed, number, (device, TRUE))
    }

    /// A press at `sent` on the device's true clock that reaches this host at `at`.
    pub fn answer(
        &mut self,
        at: u64,
        sent: u64,
        number: u16,
        pressed: u16,
        device: DeviceId,
        surface: &str,
    ) -> &mut Self {
        let received = Event::AnswerReceived {
            question: question(number),
            device,
            request: request(pressed),
            level: Level::Unlocked,
            surface: surface.to_owned(),
            sent_ms: T0 + sent,
        };
        self.event(at, received)
    }

    pub fn commit(&mut self, at: u64, number: u16, pressed: u16, device: DeviceId) -> &mut Self {
        let committed = Event::Committed {
            question: question(number),
            device,
            request: request(pressed),
            content: "00".repeat(32),
        };
        self.event(at, committed)
    }

    pub fn hand(&mut self, at: u64, number: u16, pressed: u16, result: Handed) -> &mut Self {
        let handed = Event::HandedOver {
            question: question(number),
            request: request(pressed),
            result,
        };
        self.event(at, handed)
    }

    pub fn decide(
        &mut self,
        at: u64,
        number: u16,
        pressed: u16,
        device: DeviceId,
        outcome: Outcome,
    ) -> &mut Self {
        let decided = Event::AnswerDecided {
            question: question(number),
            device,
            request: request(pressed),
            content: "00".repeat(32),
            outcome,
        };
        self.event(at, decided)
    }

    pub fn end(&mut self, at: u64, number: u16, by: EndedBy, reason: Closed) -> &mut Self {
        let question = question(number);
        self.event(
            at,
            Event::Resolved {
                question,
                by,
                reason,
            },
        )
    }

    pub fn terminal(&mut self, at: u64, number: u16) -> &mut Self {
        self.end(at, number, EndedBy::Terminal, Closed::AnsweredAtTerminal)
    }

    /// Everything from the accepted press to the agent working again.
    pub fn applied(&mut self, at: u64, number: u16, pressed: u16, device: DeviceId) -> &mut Self {
        let seen_ms = self.wall(at + 300);
        self.commit(at, number, pressed, device)
            .hand(at + 10, number, pressed, Handed::Applied)
            .decide(at + 10, number, pressed, device, Outcome::Applied)
            .end(at + 10, number, EndedBy::Device, Closed::Answered)
            .event(
                at + 300,
                Event::Resumed {
                    question: question(number),
                    seen_ms,
                },
            )
    }

    pub fn as_hub(&self) -> Record {
        Record::from_lines(Role::Hub, "pro-dev", self.lines.iter().cloned())
    }

    pub fn as_satellite(&self) -> Record {
        Record::from_lines(Role::Satellite, "mini", self.lines.iter().cloned())
    }

    /// The file as the program writes it.
    pub fn file(&self) -> String {
        self.lines
            .iter()
            .map(|line| serde_json::to_string(line).unwrap() + "\n")
            .collect()
    }

    pub fn report(&self) -> Report {
        compare(&[self.as_hub()], &Options::default())
    }

    /// The row of a question on the iPhone.
    pub fn row(&self, number: u16) -> Row {
        row(&self.report(), number, PHONE).expect("a row for the iPhone")
    }
}

pub fn row(report: &Report, number: u16, device: DeviceId) -> Option<Row> {
    report
        .rows
        .iter()
        .find(|row| row.question == question(number) && row.device == device)
        .cloned()
}
