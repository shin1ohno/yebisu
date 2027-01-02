//! The last pushes to a removed device. Whoever has it now must hear nothing
//! more, but silence is not enough: what Apple still keeps for a phone without
//! network would arrive days later, and the phone has the key to open it. So each
//! notice that the device may have gets an empty one in its place, and its Live
//! Activity ends. Nothing of a question is in them.
//!
//! This is tried once, with the usual attempts. What it misses is in
//! docs/bell.md, "Removing a device".

use super::{About, How, Planner};
use crate::push::{
    ActivityStep, ActivityView, PushBodies, PushDevice, PushRecord, TokenKind, deliver::Content,
    stop::Stop,
};
use tokio::time::Instant;
use yebisu_bell_core::id::DeviceId;

impl<R: PushRecord, B: PushBodies> Planner<R, B> {
    /// Takes those out who are not on the list any more. A phone without tokens is
    /// still on it, so they were removed.
    pub(super) fn part_with(&mut self, devices: &[PushDevice]) {
        let is_there = |id: &DeviceId| devices.iter().any(|device| device.device == *id);
        // A watch can come back under its identifier.
        self.leaving.retain(|id, _| !is_there(id));
        for (id, mut line) in self.lines.extract_if(|id, _| !is_there(id)) {
            line.leave();
            if self.ways.apns.is_some() {
                self.leaving.insert(id, line);
            }
        }
        self.forget_who_left();
    }

    pub(super) fn say_farewell(&mut self, now: Instant) {
        let leaving: Vec<DeviceId> = self.leaving.keys().copied().collect();
        for device in leaving {
            while self.send_notice(device, now) {}
            self.end_activity(device);
        }
    }

    /// After the update that is under way: Apple would take the later one of two
    /// within a second, whichever that is.
    fn end_activity(&mut self, device: DeviceId) {
        let is_busy = self.has_activity_under_way(&device);
        let Some(line) = self.leaving.get_mut(&device) else {
            return;
        };
        if is_busy || !std::mem::take(&mut line.ends_activity) {
            return;
        }
        let content = Content::Activity {
            step: ActivityStep::End,
            view: ActivityView::default(),
            urgent: true,
        };
        if let Ok(delivery) = self.delivery(device, TokenKind::Activity, content) {
            let how = How::Send {
                attempts: self.ways.pace.attempts,
                stop: Stop::never(),
            };
            self.spawn(delivery, About::Record, how);
        }
    }

    fn has_activity_under_way(&self, device: &DeviceId) -> bool {
        let mut tickets = self.tickets.values();
        tickets.any(|ticket| {
            ticket.device.device == *device && matches!(ticket.about, About::Activity(_))
        })
    }

    /// Nothing is left of a removed device when its last push has ended.
    pub(super) fn forget_who_left(&mut self) {
        let tickets = &self.tickets;
        self.leaving.retain(|id, line| {
            let busy = tickets.values().any(|ticket| ticket.device.device == *id);
            busy || line.ends_activity || !line.queue.is_idle()
        });
    }
}
