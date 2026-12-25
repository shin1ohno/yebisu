//! Reads one pane until text and screen show the same moment.

use super::{
    api::{Api, Reply, Screen, Selected, Source, View},
    error::{Error, Result},
    pane::{Next, Pane, When},
    row::Row,
    snapshot::{Fit, Parts, Snapshot, rows_of},
    width,
};
use yebisu_recall::model::{Event, Moment};

/// Looks at a pane that keeps changing before its text alone has to do.
const TRIES: usize = 4;

/// The columns of a pane, which only asking finds out.
#[derive(Debug, Clone, Copy, Default)]
pub struct Columns {
    known: Option<u16>,
    /// The height they were found at: a new height means a new width.
    rows: u16,
    /// Rows counted this wide did fit: some characters are counted wider here
    /// than in Herdr.
    excused: usize,
}

impl Columns {
    pub fn known(&self) -> Option<u16> {
        self.known
    }

    /// The columns, as long as nothing suggests that they changed.
    fn at(&self, view: View) -> Option<u16> {
        self.known.filter(|_| self.rows == view.rows)
    }

    fn find(&mut self, api: &Api, pane_id: &str, view: View, likely: &[u16]) -> Result<u16> {
        if let Some(cols) = self.at(view) {
            return Ok(cols);
        }
        // Its own last width first, then those of the other panes.
        let likely: Vec<u16> = self
            .known
            .into_iter()
            .chain(likely.iter().copied())
            .collect();
        let cols = width::columns(api, pane_id, view.above, &likely)?;
        (self.known, self.rows, self.excused) = (Some(cols), view.rows, 0);
        Ok(cols)
    }

    /// Checks a screen against the width; false when it does not fit.
    fn fits(&mut self, api: &Api, pane_id: &str, view: View, screen: &[Row]) -> Result<bool> {
        let Some(cols) = self.known else {
            return Ok(true);
        };
        let widest = screen.iter().map(Row::width).max().unwrap_or(0);
        if widest <= usize::from(cols).max(self.excused) {
            return Ok(true);
        }
        if api.has_column(pane_id, view.above, cols)? {
            self.rows = 0;
            return Ok(false);
        }
        self.excused = widest;
        Ok(true)
    }
}

/// Everything one look needs.
pub struct Look<'a> {
    pub api: &'a Api,
    pub pane_id: &'a str,
    pub likely: &'a [u16],
    pub asked: Moment,
    /// Reads of the program's output since the last look, as far as known.
    pub reads: u64,
    /// Reads the whole history, to see whether it is still the recorded one.
    pub audit: bool,
    pub now: &'a dyn Fn() -> Moment,
}

/// A look whose questions are on their way.
pub struct Begun {
    view: View,
    /// The screen in the window, unless it shows older rows.
    screen: Option<Reply<Screen>>,
    /// The text of the rows it reaches, unless the screen may be enough.
    text: Option<(Reach, Reply<Selected>)>,
}

impl Begun {
    fn new(view: View) -> Self {
        Self {
            view,
            screen: None,
            text: None,
        }
    }
}

/// What a look found.
pub struct Seen {
    pub events: Vec<Event>,
    /// Nothing was left for the next look, even if the program stops here.
    pub complete: bool,
    /// What the pane is once the events are recorded.
    pub next: Next,
}

impl Look<'_> {
    /// Asks what a look at the pane will most likely need. `view` was read
    /// after the revision that made this look necessary.
    pub fn begin(&self, view: View, columns: &Columns, pane: &Pane) -> Result<Begun> {
        let mut begun = Begun::new(view);
        let Some(cols) = columns.at(view) else {
            return Ok(begun);
        };
        if self.audit || !pane.can_glance(view, cols) {
            begun.text = Some(self.ask_text(view, cols, pane, self.audit)?);
        }
        if !view.scrolled {
            begun.screen = Some(self.ask_screen(view)?);
        }
        Ok(begun)
    }

    /// The events that bring the recording of `pane` up to date.
    pub fn finish(&self, begun: Begun, columns: &mut Columns, pane: &Pane) -> Result<Seen> {
        let mut next = Some(begun);
        let mut all = self.audit;
        for tries in 1..=2 * TRIES {
            let begun = match next.take() {
                Some(begun) => begun,
                None => Begun::new(self.api.view(self.pane_id)?),
            };
            match self.once(begun, columns, pane, all, tries >= TRIES) {
                Ok(Once::Done(seen)) => return Ok(*seen),
                Ok(Once::Again(view)) => next = view.map(Begun::new),
                Ok(Once::All) if !all => all = true,
                Ok(Once::All) => return Err(Error::Strange("pane.selection.read")),
                // Resized or shortened since its height was asked for.
                Err(Error::OutOfRange) if tries < TRIES => columns.rows = 0,
                Err(error) => return Err(error),
            }
        }
        // Its width is another one at every look; it is tried again later.
        Err(Error::Strange("pane.selection.read"))
    }

    fn once(
        &self,
        begun: Begun,
        columns: &mut Columns,
        pane: &Pane,
        all: bool,
        last: bool,
    ) -> Result<Once> {
        let view = begun.view;
        let cols = columns.find(self.api, self.pane_id, view, self.likely)?;
        // Both answers are taken before either can end this look.
        let text = begun
            .text
            .map(|(reach, reply)| (reach, self.api.text(reply)));
        let screen = self.screen(view, cols, begun.screen)?;
        if let Some(screen) = &screen
            && !columns.fits(self.api, self.pane_id, view, screen)?
        {
            return Ok(Once::Again(None));
        }
        let (reach, text) = match text {
            Some((reach, text)) => (reach, text?),
            None => {
                if !all
                    && pane.can_glance(view, cols)
                    && let Some(screen) = &screen
                    && let Some(step) = pane.glance(screen, self.when())
                {
                    return Ok(Once::Done(Box::new(Seen {
                        events: step.events,
                        next: step.next,
                        complete: true,
                    })));
                }
                let (reach, reply) = self.ask_text(view, cols, pane, all)?;
                (reach, self.api.text(reply)?)
            }
        };
        let joined = screen
            .clone()
            .and_then(|screen| Snapshot::join(reach.parts(&text, view, cols, screen)));
        let (snapshot, complete) = match joined {
            Some((snapshot, Fit::Exact)) => (snapshot, true),
            other => {
                // Either rows scrolled since the height of the history was
                // asked for, or the screen was drawn again, or a character is
                // counted wider here than in Herdr.
                let now = self.api.view(self.pane_id)?;
                let runs = now.above != view.above;
                match other {
                    Some((snapshot, _)) if !runs => (snapshot, true),
                    _ if !runs && !last => return Ok(Once::Again(Some(now))),
                    // Lines are running through: it will not stand still.
                    _ => {
                        let parts = reach.parts(&text, view, cols, screen.unwrap_or_default());
                        (Snapshot::of_text(parts, pane.rows(), now.above), false)
                    }
                }
            }
        };
        let mut when = self.when();
        if pane.wonders(&snapshot) {
            // One row: the last one with content on the ordinary screen, the
            // blank one at the bottom on that of a full-screen program.
            let last = self.api.ask_screen(self.pane_id, Source::Recent, 1)?;
            when.ordinary = !self.api.screen(last, 1)?.is_empty();
        }
        Ok(match pane.look(&snapshot, when) {
            Ok(step) => Once::Done(Box::new(Seen {
                events: step.events,
                next: step.next,
                complete,
            })),
            Err(_) => Once::All,
        })
    }

    fn when(&self) -> When {
        When {
            asked: self.asked,
            at: (self.now)(),
            reads: self.reads,
            ordinary: false,
        }
    }

    fn ask_text(
        &self,
        view: View,
        cols: u16,
        pane: &Pane,
        all: bool,
    ) -> Result<(Reach, Reply<Selected>)> {
        let reach = Reach::new(view, cols, pane, all);
        let reply = self
            .api
            .ask_text(self.pane_id, reach.from, view.end(), cols)?;
        Ok((reach, reply))
    }

    fn ask_screen(&self, view: View) -> Result<Reply<Screen>> {
        let source = if view.scrolled {
            Source::Recent
        } else {
            Source::Visible
        };
        self.api.ask_screen(self.pane_id, source, view.rows)
    }

    /// The rows of the screen. `None` when they moved while they were read.
    fn screen(
        &self,
        view: View,
        cols: u16,
        begun: Option<Reply<Screen>>,
    ) -> Result<Option<Vec<Row>>> {
        let reply = match begun {
            Some(reply) => reply,
            None => self.ask_screen(view)?,
        };
        let mut rows = self.api.screen(reply, view.rows)?;
        if !view.scrolled {
            return Ok(Some(rows));
        }
        // The window shows older rows. The last rows with content are the end
        // of the screen, with history above them when the screen ends blank.
        let reply = self
            .api
            .ask_text(self.pane_id, view.above, view.end(), cols)?;
        let text = self.api.text(reply)?;
        Ok(rows_of(&text, &rows).map(|count| rows.split_off(rows.len() - count)))
    }
}

enum Once {
    Done(Box<Seen>),
    /// Text and screen were not of one moment; the view after them, if known.
    Again(Option<View>),
    /// The history moved: it has to be read from its start.
    All,
}

/// Which rows one look reads.
struct Reach {
    from: u64,
    whole: bool,
    starts_line: bool,
}

impl Reach {
    fn new(view: View, cols: u16, pane: &Pane, all: bool) -> Self {
        let near = if all {
            None
        } else {
            pane.start(view.above, cols)
        };
        let reach = Api::reach(view.end(), cols);
        match near.filter(|from| *from >= reach) {
            Some(from) => Self {
                from,
                whole: from == 0,
                starts_line: true,
            },
            None => Self {
                from: reach,
                whole: true,
                starts_line: reach == 0,
            },
        }
    }

    fn parts<'a>(&self, text: &'a str, view: View, cols: u16, screen: Vec<Row>) -> Parts<'a> {
        Parts {
            text,
            from: self.from,
            whole: self.whole,
            starts_line: self.starts_line,
            view,
            cols,
            screen,
        }
    }
}

#[cfg(test)]
#[path = "read_tests.rs"]
mod tests;
