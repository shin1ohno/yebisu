//! Asking for the report: before all else, and of a host that takes long for it
//! after all else.
use super::{Answer, Broken, Fault, Session, Wish, wish};
use crate::recordings::{
    forgotten::{self, without},
    shared::{PATIENCE, lock, now},
    sync::{
        plan::Period,
        reporting::{Lost, Reporting, Reports},
    },
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use yebisu_recall::{
    model::Moment,
    report::Report,
    sync::{Ask, Tell},
};

/// The report asked for when the screens have not said which: a night.
const NIGHT_MS: u64 = 16 * 3600 * 1000;
/// How long the selected host waits for a worker that waits for a report.
const GRACE: Duration = Duration::from_secs(3);

impl Session<'_> {
    pub(super) fn reporting(&self) -> Reporting {
        self.shared
            .plan(|plan| plan.host(self.target).map(|one| one.reporting))
            .unwrap_or_default()
    }

    /// The period the screens asked for, else the last night.
    fn period(&self) -> Period {
        let to = self.host_now();
        self.shared.plan(|plan| plan.period).unwrap_or(Period {
            from: Moment(to.0.saturating_sub(NIGHT_MS)),
            to,
            number: 0,
        })
    }

    /// Asks for the report, once on one line. Not of a host that takes long, nor
    /// of one that may still be at the last one.
    pub(super) fn first_report(&mut self) -> Result<(), Fault> {
        let reporting = self.reporting();
        if self.is_reported || reporting.when != Reports::First || !reporting.may_ask() {
            return Ok(());
        }
        self.ask_report(self.period(), false)
    }

    /// The host's report has to be made anew: it quotes what is gone.
    pub(super) fn renew_report(&mut self) -> Result<(), Fault> {
        self.is_reported = false;
        self.shared.plan(|plan| {
            if let Some(one) = plan.host(self.target)
                && one.reporting.when == Reports::First
            {
                one.reporting.hurry();
            }
        });
        self.first_report()
    }

    /// What to ask for now that all else is here, of a host that takes long.
    pub(super) fn late_report(&self) -> Option<Period> {
        let period = self.period();
        let is_new = |answered: u64| answered < period.number;
        let (reporting, is_free) = self.shared.plan(|plan| {
            let other = plan.late.as_deref().filter(|one| *one != self.target);
            let is_free = other.is_none();
            Some((plan.host(self.target)?.reporting, is_free))
        })?;
        let asks = match reporting.when {
            Reports::First => false,
            Reports::Last => !self.is_reported || is_new(reporting.answered),
            Reports::Never(last) => is_new(last) && is_new(reporting.answered),
        };
        (asks && is_free && reporting.may_ask()).then_some(period)
    }

    pub(super) fn ask_report(&mut self, period: Period, late: bool) -> Result<(), Fault> {
        let Period { from, to, number } = period;
        let patience = self.shared.parts.as_ref().map(|parts| parts.patience);
        let [quick, long, pause] = patience.unwrap_or(PATIENCE);
        let ask = Ask::Report { from, to };
        let began = Instant::now();
        let answer = if late {
            self.wait_for_report(&ask, long)
        } else {
            self.client.ask_for(&ask, quick, self.stop)
        };
        let took = began.elapsed();
        let fault = match answer {
            Ok(Answer::Tell(answer)) => {
                let taken = match answer {
                    Tell::Report(value) => self.take_report(value),
                    _ => Ok(()),
                };
                self.is_reported = true;
                self.shared.change(|plan| {
                    if let Some(one) = plan.host(self.target) {
                        one.reporting.came(number, took, took < quick);
                    }
                    plan.news = true;
                });
                return taken;
            }
            Ok(Answer::Data(_)) => Fault::Damaged,
            Err(fault) => fault,
        };
        let how = match fault {
            Fault::Silent | Fault::Damaged => Lost::Useless,
            Fault::Broken(Broken::Unreachable) => Lost::Broken,
            _ => Lost::Cut,
        };
        let pause = match (late, how) {
            (true, _) => pause,
            (false, Lost::Useless) => quick,
            // Most reports are ready in a second or two.
            (false, _) => quick / 4,
        };
        self.shared.change(|plan| {
            if let Some(one) = plan.host(self.target) {
                one.reporting.lost(how, number, pause);
            }
            plan.news = true;
        });
        if how == Lost::Useless {
            crate::diagnostics::record("recordings_report_slow");
            // The answer may still come on this line, or the next one begins in
            // the middle of this one: a new line goes on.
            return Err(Fault::Stopped);
        }
        Err(fault)
    }

    /// Waits for a report that takes long, unless the owner wants something.
    fn wait_for_report(&mut self, ask: &Ask, patience: Duration) -> Result<Answer, Fault> {
        let (shared, store, target) = (self.shared, self.store, self.target);
        let (id, skip, stop) = (self.id, &self.skip, self.stop);
        let is_wanted = || {
            let wish = wish(shared, store, target, id, skip);
            matches!(wish, Some(Wish::Control(..) | Wish::Open(_)))
                || shared.plan(|plan| plan.is_overdue(GRACE))
        };
        shared.plan(|plan| plan.late = Some(target.to_owned()));
        // Nobody waits for a report behind it: the line is made anew.
        let stop = || stop() || is_wanted();
        let answer = self.client.ask_for(ask, patience, &stop);
        shared.plan(|plan| plan.late = None);
        answer
    }

    fn take_report(&mut self, value: serde_json::Value) -> Result<(), Fault> {
        let json = serde_json::to_vec(&value).map_err(|_| Fault::Damaged)?;
        // One that does not read here is from a newer recorder. The older report
        // stays.
        let Ok(report) = serde_json::from_value::<Report>(value) else {
            return Ok(());
        };
        let at = now();
        // One that the host made before it forgot a terminal.
        let gone = self
            .store
            .with(self.id, |shelf| shelf.catalog.forgotten.clone());
        let report = match without(&report, &gone.unwrap_or_default()) {
            Some(rest) => {
                forgotten::keep(self.store, self.id, at, &rest)?;
                rest
            }
            None => {
                self.store.save_report(self.id, at, &json)?;
                report
            }
        };
        let report = Arc::new(report);
        lock(&self.shared.reports).insert(self.id, (at, Arc::clone(&report)));
        self.store
            .learn(self.id, |catalog| catalog.learn_from(&report));
        self.report = Some(report);
        // What it points at comes before the other replay.
        self.is_stale = true;
        Ok(())
    }
}
