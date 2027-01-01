//! What the app does before the owner's turn and on a gesture's cues: one act after
//! the other, each once the one before it took effect.
use super::*;

/// What an act still has to show before the next one is done.
pub(super) enum Wait {
    /// The practice host is on the screen.
    Host(String),
    /// The owner's settings are on the disk, before the first change.
    Settings,
    /// The picture is on the pasteboard, until when a paste would take what the
    /// owner copied elsewhere; or the app's own command ran.
    Done(Copying),
    /// The app shows what was arranged, so its commands find it.
    Arranged(Act),
}

impl Wait {
    /// `Ok(false)` while it is not there yet.
    fn over(&self, app: &Smoke, owner_safe: bool) -> Result<bool> {
        match self {
            Self::Host(host) => Ok(acts::shown(app, host)),
            Self::Settings => Ok(owner_safe),
            Self::Arranged(act) => Ok(acts::arranged(app, act)),
            Self::Done(done) => match done.try_recv() {
                Ok(result) => result.map(|()| true),
                Err(TryRecvError::Empty) => Ok(false),
                Err(TryRecvError::Disconnected) => self.late(),
            },
        }
    }

    fn late(&self) -> Result<bool> {
        let why = match self {
            Self::Host(_) => "the practice host did not open",
            Self::Settings => "the owner's settings are not on the disk",
            Self::Done(_) => "the app did not do it in time",
            Self::Arranged(_) => "the app does not show what was arranged",
        };
        Err(Error::DeviceCheck(why.into()))
    }
}

impl Run {
    pub(super) fn at_rest(&mut self, now: Instant) -> bool {
        let arranged = *self.arranged.get_or_insert(now);
        now.saturating_duration_since(self.stirred.max(arranged)) >= SETTLE
            || now.saturating_duration_since(arranged) >= SETTLE_LIMIT
    }

    /// Does the acts in order, each after the one before it took effect.
    /// `Some(true)` when none is left, `None` when one failed.
    pub(super) fn arrange(
        &mut self,
        app: &mut Smoke,
        store: &mut Store,
        owner_safe: bool,
        now: Instant,
        cx: &mut Context<Smoke>,
    ) -> Option<bool> {
        loop {
            if let Some((act, wait, since)) = &self.waiting {
                let there = match wait.over(app, owner_safe) {
                    Ok(false) if now.saturating_duration_since(*since) >= WAIT_LIMIT => wait.late(),
                    there => there,
                };
                match there {
                    Ok(true) => {
                        if matches!((act, wait), (Act::CopyImage { .. }, Wait::Done(_))) {
                            recorder::put_on_the_pasteboard();
                        }
                        self.waiting = None;
                        self.stirred = self.stirred.max(now);
                    }
                    Ok(false) => return Some(false),
                    Err(error) => {
                        let act = act.clone();
                        self.fail(store, &act, &error, now);
                        return None;
                    }
                }
            }
            let Some(act) = self.acts.pop_front() else {
                return Some(true);
            };
            if option(&act).is_some() && !owner_safe {
                self.waiting = Some((act.clone(), Wait::Settings, now));
                self.acts.push_front(act);
                return Some(false);
            }
            let turn = self.turn();
            let done = match self.kit.hosts.act(&act) {
                Ok(true) => {
                    self.told.push(act.clone());
                    let wait = matches!(act, Act::Arrange { .. });
                    let wait = wait.then(|| Wait::Arranged(act.clone()));
                    self.waiting = wait.map(|wait| (act.clone(), wait, now));
                    Ok(())
                }
                Ok(false) => acts::perform(app, &act, &turn, cx).map(|copying| {
                    let wait = match &act {
                        Act::Open { host, .. } => {
                            if !self.opened.contains(host) {
                                self.opened.push(host.clone());
                            }
                            Some(Wait::Host(host.clone()))
                        }
                        Act::Run { .. } | Act::Fill { .. } | Act::Select { .. } => {
                            self.ran = true;
                            copying.map(Wait::Done)
                        }
                        _ => copying.map(Wait::Done),
                    };
                    if matches!(act, Act::CopyText { .. }) {
                        recorder::put_on_the_pasteboard();
                    }
                    self.touched.extend(option(&act).map(str::to_owned));
                    self.waiting = wait.map(|wait| (act.clone(), wait, now));
                }),
                Err(error) => Err(error),
            };
            if let Err(error) = done {
                self.fail(store, &act, &error, now);
                return None;
            }
        }
    }

    /// A gesture the app could not arrange must not look like a failure of
    /// the hand, or like a pass: without the app's part, what was seen may be
    /// right for the wrong reason.
    pub(super) fn fail(&mut self, store: &mut Store, act: &Act, error: &Error, now: Instant) {
        if !matches!(self.phase, Phase::Broken(_)) {
            self.session.void(self.phase == Phase::Doing);
        }
        let name = acts::name(act);
        let event = Event::Auto {
            name: format!("act {name}"),
            ok: false,
            detail: error.to_string(),
            open: false,
        };
        self.record(store, event, now);
        self.acts.clear();
        self.waiting = None;
        self.phase = Phase::Broken(format!("{}（{error}）", acts::undone(act)));
        self.judge();
        // The hand's turn is over: an end of the app is no failure of it.
        self.save(store);
    }

    /// What the card asks for may be recorded as it is, also where a saved
    /// host's address would go, and the marker lines the claims name are looked
    /// for on the terminal.
    pub(super) fn tell_prompt(&mut self) {
        let Some(gesture) = self.session.gesture() else {
            return;
        };
        self.about = parts(gesture);
        if let Some(text) = gesture.text.as_deref() {
            recorder::shows(text);
        }
        recorder::looks_for(marks(gesture));
    }

    pub(super) fn prepare(&mut self, now: Instant) {
        self.tell_prompt();
        let prepare = self.gesture().map(|gesture| gesture.prepare.clone());
        let (autos, acts): (Vec<Act>, Vec<Act>) = prepare
            .unwrap_or_default()
            .into_iter()
            .partition(|act| matches!(act, Act::Auto { .. }));
        self.arranged = None;
        self.stirred = now;
        self.strayed = true;
        self.phase = if acts.is_empty() && self.revert.is_empty() {
            self.acts = autos.into();
            Phase::Doing
        } else {
            self.autos = autos;
            self.acts = acts.into();
            Phase::Preparing
        };
    }

    /// A text that the owner takes to another app before the stage.
    pub(in super::super) fn copy_for_the_owner(
        &mut self,
        app: &mut Smoke,
        copy: &Act,
        cx: &mut Context<Smoke>,
    ) -> Result<()> {
        let turn = self.turn();
        acts::perform(app, copy, &turn, cx)?;
        recorder::put_on_the_pasteboard();
        Ok(())
    }
}
