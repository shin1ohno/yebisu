//! The ways into a session and out of it: what the last run left, the buttons of
//! the pages before and after, going back to a gesture that failed, and the end
//! of a session that nobody goes on with.
use super::*;
use crate::device_check::{
    runner_catalog::expects_relaunch,
    runner_step::{Clock, End, Kit, Nobody},
    store::OwnersCopy,
    view_model::Left,
};
use std::time::Duration;
use yebisu_check::{
    result::Environment,
    session::{Saved, Session},
};

/// A gesture that asks for a relaunch goes on by itself when the app is back
/// within this time; later the owner has moved on and chooses.
const RELAUNCH_LIMIT: Duration = Duration::from_secs(600);

/// How a run begins.
struct Way {
    session: Session,
    /// The last event that its log has.
    written: u64,
    /// Where its clock stands.
    base: u64,
    end: End,
    /// A failed gesture that is done first.
    back: Option<String>,
    files: Files,
}

enum Files {
    /// A record of its own.
    New,
    /// The unfinished one on the disk, up to this length of its log.
    Kept(PathBuf, u64),
    /// The one that just ended, which is still open.
    Open,
}

impl Way {
    fn new(session: Session) -> Self {
        Self {
            session,
            written: 0,
            base: 0,
            end: End::Apart,
            back: None,
            files: Files::New,
        }
    }
}

impl DeviceCheck {
    pub(super) fn found(
        &mut self,
        app: &mut Smoke,
        unfinished: Option<Box<Unfinished>>,
        owner: Option<Box<OwnersCopy>>,
        now: Instant,
    ) {
        let Mode::Loading { launch } = self.mode else {
            return;
        };
        let found = unfinished.and_then(|found| match self.session_of(&found) {
            Ok(session) => Some((*found, session)),
            Err(error) => {
                self.warning = Some(error.to_string());
                None
            }
        });
        let goes_on = launch
            && found.as_ref().is_some_and(|(found, session)| {
                found.at.hands
                    && left(found)
                    && found.idle < RELAUNCH_LIMIT
                    && is_ours(found)
                    && session.gesture().is_some_and(expects_relaunch)
            });
        let owner = owner.map(|owner| *owner);
        match found {
            Some((found, session)) if goes_on => {
                // The options the gesture set are part of what it looks at.
                self.owner = owner.map_or(Owner::InPlace, |(_, values)| Owner::Kept {
                    values: Box::new(values),
                    safe: true,
                });
                if let Err(error) = self.go_on_inside(app, &found, now) {
                    self.warning = Some(error.to_string());
                    if let Owner::Kept { values, .. } = std::mem::take(&mut self.owner) {
                        self.owner = Owner::Due(found.dir.clone(), values);
                    }
                    self.show_page(Some((found, session)), false);
                }
            }
            found => {
                // After a pause they are on their way back already.
                if launch && let Some((dir, values)) = owner {
                    self.owner = Owner::Due(dir, Box::new(values));
                }
                self.show_page(found, !launch);
            }
        }
    }

    /// The start page. `paused`: the owner stopped in this process, and may leave
    /// the page for the terminal and come back to it.
    fn show_page(&mut self, found: Option<(Unfinished, Session)>, paused: bool) {
        let left = found.as_ref().map(|(found, session)| Left {
            session,
            same_build: is_ours(found),
            crashed: crashed(found),
            paused,
        });
        let start = Start::new(&offers(self.program.as_deref(), self.device), left, false);
        self.mode = Mode::Start(Box::new(Page {
            found: found.map(|(found, _)| found),
            start,
        }));
    }

    /// From a page to the app, or back.
    pub(super) fn turn_page(&mut self, press: &Press) {
        self.look.reset();
        self.mode = match (std::mem::take(&mut self.mode), press) {
            (Mode::Start(page), Press::Normal) if page.start.is_paused() => Mode::Paused(page),
            (Mode::Start(_), Press::Normal) | (Mode::Summary(..), Press::Close) => {
                self.tape = None;
                practice::end();
                Mode::Off
            }
            (Mode::Paused(page), Press::Page) => Mode::Start(page),
            (other, _) => other,
        };
    }

    /// The buttons of a page that begin, go on with or end a session.
    pub(super) fn press_page(
        &mut self,
        app: &mut Smoke,
        press: Press,
        now: Instant,
        cx: &mut Context<Smoke>,
    ) -> Result<()> {
        if !self.can_begin(app) {
            return Ok(());
        }
        let done = match (std::mem::take(&mut self.mode), press) {
            (Mode::Start(page), press) => match (page.found, press) {
                (None, press @ (Press::Begin | Press::BeginOther(_))) => {
                    self.begin_anew(app, &press, now, cx)
                }
                (Some(found), press @ (Press::Begin | Press::BeginOther(_))) => self
                    .end_found(&found, now)
                    .and_then(|_| self.begin_anew(app, &press, now, cx)),
                (Some(found), Press::End) => self.end_found(&found, now).map(|run| {
                    self.ended(Box::new(run));
                }),
                (Some(found), Press::GoOn) if is_ours(&found) => {
                    self.go_on(app, found, None, now, cx)
                }
                // Results name one build, so another build begins its own record
                // at the gesture where the old one stopped.
                (Some(found), Press::GoOn) => self
                    .end_found(&found, now)
                    .and_then(|_| self.begin_where(app, found.saved, now, cx)),
                (Some(found), Press::Redo(gesture)) if is_ours(&found) => {
                    self.go_on(app, found, Some(gesture), now, cx)
                }
                (found, _) => {
                    self.mode = Mode::Start(Box::new(Page { found, ..*page }));
                    return Ok(());
                }
            },
            (Mode::Summary(run, summary), Press::Redo(gesture)) if summary.failures.redo => {
                let (session, written, base) = run.leave_behind(now);
                let way = Way {
                    written,
                    base,
                    back: Some(gesture),
                    files: Files::Open,
                    ..Way::new(session)
                };
                self.start(app, way, now, cx)
            }
            (other, _) => {
                self.mode = other;
                return Ok(());
            }
        };
        if let (Err(_), Some(store)) = (&done, &mut self.store) {
            // The start page again, with what is on the disk.
            store.find();
            self.mode = Mode::Loading { launch: false };
        }
        done
    }

    /// The unfinished session with the events its state missed.
    fn session_of(&self, found: &Unfinished) -> Result<Session> {
        let mut saved = found.saved.clone();
        if let Some(last) = found.tail.last() {
            saved.next_seq = last.seq + 1;
            saved.ms = last.ms;
            saved.record.extend(found.tail.iter().cloned());
        }
        Ok(Session::resume(
            self.catalog(&saved.catalog)?.clone(),
            saved,
        )?)
    }

    /// The session `id`, also one for another device: its record may have come here
    /// with a backup.
    fn catalog(&self, id: &str) -> Result<&Catalog> {
        let program = self.program.as_deref();
        program
            .and_then(|program| program.session(id))
            .map(|session| &session.catalog)
            .ok_or_else(no_catalog)
    }

    fn kit(&self, catalog: &Catalog, now: Instant, base: u64) -> Result<Kit> {
        let start = self.start_hosts.unwrap_or(start_hosts);
        Ok(Kit {
            hosts: start()?,
            build: auto::build(),
            dir: self.dir.clone(),
            catalog: Arc::new(catalog.clone()),
            clock: Clock { origin: now, base },
            pid: self.pid,
        })
    }

    /// Inside the running gesture, right after the launch it asked for.
    fn go_on_inside(&mut self, app: &mut Smoke, found: &Unfinished, now: Instant) -> Result<()> {
        let session = self.session_of(found)?;
        self.dir.clone_from(&found.dir);
        let kit = self.kit(session.catalog(), now, base_after(&session, found))?;
        let Some(store) = &mut self.store else {
            return Ok(());
        };
        store.go_on(found.dir.clone(), found.length);
        let written = last_seq(&session);
        let run = Run::relaunched(session, written, kit, store);
        // In the list before the launch restore asks whether they are saved.
        for host in &run.opened {
            acts::list(app, &practice::address(host));
        }
        self.mode = Mode::Running(Box::new(run));
        Ok(())
    }

    /// A new record of the session that the button names, from its first gesture.
    fn begin_anew(
        &mut self,
        app: &mut Smoke,
        press: &Press,
        now: Instant,
        cx: &mut Context<Smoke>,
    ) -> Result<()> {
        let mut offered = offers(self.program.as_deref(), self.device).into_iter();
        let wanted = match press {
            Press::BeginOther(id) => offered.find(|one| one.catalog.id == *id),
            _ => offered.next(),
        };
        let catalog = wanted.ok_or_else(no_catalog)?.catalog.clone();
        self.start(app, Way::new(Session::new(catalog, 0)), now, cx)
    }

    /// A new record from where `saved` stopped.
    fn begin_where(
        &mut self,
        app: &mut Smoke,
        saved: Saved,
        now: Instant,
        cx: &mut Context<Smoke>,
    ) -> Result<()> {
        let catalog = self.catalog(&saved.catalog)?.clone();
        // One that it went back to was done; the hour stopped elsewhere. After its end
        // only that one is left.
        let (stopped, after) = match saved.after {
            Some(after) if after.gesture.is_none() => (None, Some(after)),
            after => (after.and_then(|after| after.gesture), None),
        };
        let session = Session::resume(
            catalog,
            Saved {
                gesture: stopped.unwrap_or(saved.gesture),
                attempt: 1,
                next_seq: 1,
                ms: 0,
                results: Vec::new(),
                record: Vec::new(),
                start: 0,
                void: None,
                after,
                kept: Vec::new(),
                ..saved
            },
        )?;
        self.start(app, Way::new(session), now, cx)
    }

    /// The unfinished session from the beginning of its gesture, or of one that
    /// failed before.
    fn go_on(
        &mut self,
        app: &mut Smoke,
        found: Unfinished,
        back: Option<String>,
        now: Instant,
        cx: &mut Context<Smoke>,
    ) -> Result<()> {
        let session = self.session_of(&found)?;
        let way = Way {
            written: last_seq(&session),
            base: base_after(&session, &found),
            end: end_of(&found),
            back,
            files: Files::Kept(found.dir, found.length),
            session,
        };
        self.start(app, way, now, cx)
    }

    fn start(
        &mut self,
        app: &mut Smoke,
        way: Way,
        now: Instant,
        cx: &mut Context<Smoke>,
    ) -> Result<()> {
        let name = chrono::Utc::now().format(STARTED).to_string();
        match &way.files {
            Files::New => self.dir = self.root.join(&name),
            Files::Kept(dir, _) => self.dir.clone_from(dir),
            Files::Open => {}
        }
        let kit = self.kit(way.session.catalog(), now, way.base)?;
        let Some(store) = &mut self.store else {
            return Ok(());
        };
        // What the start page saw is no part of the session.
        if let Some(tape) = &self.tape {
            drop(tape.take());
        } else {
            self.tape = Some(Tape::start());
        }
        recorder::afresh();
        match way.files {
            Files::New => store.begin(name),
            Files::Kept(dir, length) => store.go_on(dir, length),
            Files::Open => {}
        }
        let back = way.back.as_deref();
        let run = Run::new(way.session, way.written, kit, way.end, back, store)?;
        let values = app.settings_values();
        store.keep_owner(values.clone());
        self.owner = Owner::Kept {
            values: Box::new(values),
            safe: false,
        };
        self.owners_view = acts::owners_view(app);
        acts::hold(app);
        self.mode = Mode::Running(Box::new(run));
        self.fresh();
        cx.notify();
        Ok(())
    }

    /// Ends a session that nobody goes on with, under the build that recorded it.
    /// What it did not reach gets a result that says so: without one nobody would
    /// see that it is open.
    fn end_found(&mut self, found: &Unfinished, now: Instant) -> Result<Run> {
        let session = self.session_of(found)?;
        let kit = Kit {
            hosts: Box::new(Nobody),
            build: found.build.clone().unwrap_or_else(auto::build),
            dir: found.dir.clone(),
            catalog: Arc::new(session.catalog().clone()),
            clock: Clock {
                origin: now,
                base: base_after(&session, found),
            },
            pid: self.pid,
        };
        let Some(store) = &mut self.store else {
            return Err(crate::Error::DeviceCheck("no files".into()));
        };
        store.go_on(found.dir.clone(), found.length);
        let written = last_seq(&session);
        let mut run = Run::new(session, written, kit, end_of(found), None, store)?;
        run.end_unbegun(store, now);
        self.dir.clone_from(&found.dir);
        Ok(run)
    }

    /// The saved hosts and settings are read, and no session's settings are
    /// still in place of the owner's.
    pub(super) fn can_begin(&self, app: &Smoke) -> bool {
        matches!(self.owner, Owner::InPlace)
            && self.store.is_some()
            && app.setup.loaded
            && app.settings.as_ref().is_some_and(|host| host.loaded())
            && !offers(self.program.as_deref(), self.device).is_empty()
    }
}

/// Whether this very build recorded it.
fn is_ours(found: &Unfinished) -> bool {
    found.build.as_ref() == Some(&auto::build())
}

/// Whether the last process ended the way an owner ends it: after the app had
/// left the screen. A Mac window can end while it is in front.
fn left(found: &Unfinished) -> bool {
    found.at.left || auto::environment() == Environment::Mac
}

/// Whether it ended by itself in the owner's turn.
fn crashed(found: &Unfinished) -> bool {
    found.at.hands && !left(found)
}

fn end_of(found: &Unfinished) -> End {
    if crashed(found) {
        End::Crashed
    } else if found.at.failed {
        End::Failed
    } else {
        End::Apart
    }
}

fn base_after(session: &Session, found: &Unfinished) -> u64 {
    let ms = session.saved().map_or(0, |saved| saved.ms);
    ms.saturating_add(u64::try_from(found.idle.as_millis()).unwrap_or(0))
}

fn last_seq(session: &Session) -> u64 {
    session
        .saved()
        .map_or(0, |saved| saved.next_seq.saturating_sub(1))
}
