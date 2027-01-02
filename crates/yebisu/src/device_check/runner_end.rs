//! How an attempt, a stage or the session ends, and what is kept of it for the next
//! launch and for the results.
use super::*;

impl Run {
    /// Outside the owner's turn nothing is evidence, so an attempt that ends
    /// there passes no claim and fails none. One that broke is void already.
    pub(super) fn drop_unproven(&mut self) {
        if matches!(self.phase, Phase::Setup | Phase::Preparing) {
            self.session.rebegin();
        }
    }

    /// Judges what comes next by the time `now`. No poll may have brought it
    /// since the last event. Only for the end of an attempt, which needs no cue
    /// any more.
    pub(super) fn catch_up(&mut self, now: Instant) {
        drop(self.session.due(self.kit.clock.ms(now)));
    }

    /// An attempt that is given up although it failed already stays in the
    /// results, as with [`Self::again`].
    pub(super) fn keep_failure(&mut self, store: &mut Store) {
        if self.session.standing() == Standing::Failed {
            self.session.again();
            self.write_new(store);
        }
    }

    pub(in super::super) fn again(&mut self, store: &mut Store, now: Instant) {
        self.catch_up(now);
        self.drop_unproven();
        self.write_new(store);
        self.session.again();
        self.arrive(store, now);
    }

    /// Ends the gesture as it stands, or as impossible for `reason`.
    pub(in super::super) fn close(
        &mut self,
        store: &mut Store,
        reason: Option<&str>,
        now: Instant,
    ) {
        self.catch_up(now);
        self.drop_unproven();
        self.write_new(store);
        self.session.close(reason);
        self.arrive(store, now);
    }

    /// Ends every gesture of the stage as impossible.
    pub(in super::super) fn skip_stage(&mut self, store: &mut Store, reason: &str, now: Instant) {
        let stage = self.stage.clone();
        self.drop_unproven();
        self.write_new(store);
        while self.gesture().is_some_and(|gesture| gesture.stage == stage) {
            // One that was done before is all there is of the stage.
            let back = self.session.is_back();
            self.session.close(Some(reason));
            self.write_new(store);
            if back {
                break;
            }
        }
        self.arrive(store, now);
    }

    /// Ends the session here: what was not reached is written down as that.
    pub(in super::super) fn end(&mut self, store: &mut Store, now: Instant) {
        self.catch_up(now);
        self.drop_unproven();
        self.write_new(store);
        if matches!(self.phase, Phase::Setup | Phase::Preparing) {
            self.session.end_ahead();
        } else {
            self.session.end();
        }
        self.arrive(store, now);
    }

    /// Ends a session that nobody goes on with. Its gesture may be one that begins
    /// without a page, but no hand came to it here.
    pub(in super::super) fn end_unbegun(&mut self, store: &mut Store, now: Instant) {
        self.phase = Phase::Setup;
        self.end(store, now);
    }

    /// The session after its end, with the last event the log has and the time
    /// now on its clock.
    pub(in super::super) fn leave_behind(self, now: Instant) -> (Session, u64, u64) {
        let ms = self.kit.clock.ms(now);
        (self.session, self.written, ms)
    }

    /// The practice hosts end.
    pub(in super::super) fn dismiss_hosts(&mut self) {
        self.kit.hosts = Box::new(Nobody);
    }

    /// The owner stops here for now.
    pub(in super::super) fn pause(&mut self, store: &mut Store, now: Instant) {
        self.catch_up(now);
        self.drop_unproven();
        self.write_new(store);
        self.keep_failure(store);
        self.paused = true;
        self.save(store);
    }

    /// The app leaves the screen, or has left it already.
    pub(in super::super) fn leave(&mut self) {
        let failed = self.had_its_turn() && self.standing == Standing::Failed;
        self.left.get_or_insert(failed);
    }

    /// The owner's turn of this attempt began. What failed in it stays, also when
    /// the app then could not do its part.
    pub(super) fn had_its_turn(&self) -> bool {
        matches!(self.phase, Phase::Doing | Phase::Broken(_)) && !self.paused
    }

    /// The app is on the screen; whether it had left it.
    pub(in super::super) fn come_back(&mut self) -> bool {
        self.left.take().is_some()
    }

    /// The state and the results so far, for a relaunch.
    pub(in super::super) fn save(&mut self, store: &mut Store) {
        self.write_new(store);
        let at = At {
            hands: self.phase == Phase::Doing && !self.paused,
            left: self.left.is_some(),
            failed: self.stands_failed(),
        };
        if let Some(saved) = self.session.saved() {
            store.state(saved, at);
        }
        store.results(self.results(false));
    }

    /// The running attempt failed in the owner's turn, before the app left the
    /// screen.
    pub(super) fn stands_failed(&self) -> bool {
        self.had_its_turn()
            && self.left.unwrap_or(true)
            && self.session.standing() == Standing::Failed
    }

    /// The session itself records the beginning of a gesture; the log gets it
    /// here.
    pub(super) fn write_new(&mut self, store: &mut Store) {
        let Some(saved) = self.session.saved() else {
            return;
        };
        for event in saved.record {
            if event.seq > self.written {
                self.written = event.seq;
                store.event(event);
            }
        }
    }

    pub(super) fn finish(&mut self, store: &mut Store) {
        store.finish(self.results(true));
    }

    /// The results as if the owner stopped here: a running attempt that failed
    /// already is among them.
    pub(super) fn results(&self, finished: bool) -> serde_json::Value {
        let stopped = (!finished && self.stands_failed())
            .then(|| self.session.saved())
            .flatten()
            .and_then(|saved| Session::resume(self.session.catalog().clone(), saved).ok())
            .map(|mut stopped| {
                stopped.again();
                stopped.results().to_vec()
            });
        store::results(
            &self.kit.build,
            &self.kit.dir,
            self.session.catalog(),
            finished,
            stopped.as_deref().unwrap_or_else(|| self.session.results()),
        )
    }
}
