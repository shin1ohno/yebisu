//! Who guesses: nobody, the engine under test, or the oracle that proves the
//! scorer right.

use crate::{
    Error, Result,
    caret::same_line,
    screens::{BLANK, Timeline},
    truth::Truths,
};
use std::time::Duration;
use yebisu_predict::{Counters, Engine, Hint, Key, Overlay, OverlayCell};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    None,
    Oracle,
    Predict,
}

impl Kind {
    pub fn parse(name: &str) -> Result<Self> {
        Ok(match name {
            "none" => Self::None,
            "oracle" => Self::Oracle,
            "predict" => Self::Predict,
            _ => {
                return Err(Error::Usage(format!(
                    "unknown engine {name:?}: none, predict or oracle"
                )));
            }
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Oracle => "oracle",
            Self::Predict => "predict",
        }
    }

    pub fn start<'a>(self, timeline: &'a Timeline, truths: &'a Truths) -> Box<dyn Predictor + 'a> {
        match self {
            Self::None => Box::new(Nobody),
            Self::Oracle => Box::new(Oracle {
                timeline,
                truths,
                base: 0,
                pressed: None,
                overlay: None,
            }),
            Self::Predict => Box::new(Engine::new()),
        }
    }
}

/// What the replay calls, as the app calls the engine.
pub trait Predictor {
    /// Key number `index` of the session was sent. Events the engine is not
    /// told about have no `key`.
    fn key(&mut self, now: Duration, index: usize, key: Option<&Key>);
    /// Screen number `state` arrived.
    fn frame(
        &mut self,
        now: Duration,
        state: usize,
        timeline: &Timeline,
        hint: Hint<'_>,
    ) -> Result<()>;
    /// What is known beside the screen changed.
    fn hint(&mut self, _now: Duration, _hint: Hint<'_>) {}
    fn received(&mut self, _now: Duration, _keys: u64) {}
    fn deadline(&self) -> Option<Duration> {
        None
    }
    fn tick(&mut self, _now: Duration) -> bool {
        false
    }
    fn overlay(&self) -> Option<&Overlay> {
        None
    }
    fn counters(&self) -> Counters {
        Counters::default()
    }
    /// The engine's own view, without text.
    fn trace(&self) -> String {
        String::new()
    }
}

struct Nobody;

impl Predictor for Nobody {
    fn key(&mut self, _: Duration, _: usize, _: Option<&Key>) {}
    fn frame(&mut self, _: Duration, _: usize, _: &Timeline, _: Hint<'_>) -> Result<()> {
        Ok(())
    }
}

impl Predictor for Engine {
    fn key(&mut self, now: Duration, _: usize, key: Option<&Key>) {
        if let Some(key) = key {
            Engine::key(self, now, key);
        }
    }

    fn frame(
        &mut self,
        now: Duration,
        state: usize,
        timeline: &Timeline,
        hint: Hint<'_>,
    ) -> Result<()> {
        Ok(Engine::frame(self, now, &timeline.view(state), hint)?)
    }

    fn hint(&mut self, now: Duration, hint: Hint<'_>) {
        Engine::hint(self, now, hint);
    }

    fn received(&mut self, now: Duration, keys: u64) {
        Engine::received(self, now, keys);
    }

    fn deadline(&self) -> Option<Duration> {
        Engine::deadline(self)
    }

    fn tick(&mut self, now: Duration) -> bool {
        Engine::tick(self, now)
    }

    fn overlay(&self) -> Option<&Overlay> {
        Engine::overlay(self)
    }

    fn counters(&self) -> Counters {
        Engine::counters(self)
    }

    fn trace(&self) -> String {
        Engine::trace(self)
    }
}

/// Draws the truth of the latest key at once: its caret row and the row
/// above it, where typing can change something. It may use nothing but
/// overlay cells, as an engine must.
struct Oracle<'a> {
    timeline: &'a Timeline,
    truths: &'a Truths,
    base: usize,
    pressed: Option<usize>,
    overlay: Option<Overlay>,
}

impl Oracle<'_> {
    fn draw(&mut self) {
        self.overlay = self.guess();
    }

    fn guess(&self) -> Option<Overlay> {
        let truth = self.truths.keys.get(self.pressed?)?;
        let (base, after) = (
            self.timeline.state(self.base),
            self.timeline.state(truth.state),
        );
        if self.base >= truth.state || (self.base >= truth.settled && same_line(base, after)) {
            return None;
        }
        let caret = after.caret?;
        let mut cells = Vec::new();
        for y in caret.y.saturating_sub(1)..=caret.y {
            let row = after.row(i32::from(y))?;
            let under = base.row(i32::from(y))?;
            for (index, cell) in row.cells.iter().enumerate() {
                let old = under.cells.get(index)?;
                if cell.look == old.look || cell.spacer {
                    continue;
                }
                let wide = row.cells.get(index + 1).is_some_and(|next| next.spacer);
                cells.push(OverlayCell {
                    x: u16::try_from(index).ok()?,
                    y,
                    symbol: if cell.look == BLANK {
                        " ".to_owned()
                    } else {
                        self.timeline.symbols.text(cell.symbol).to_owned()
                    },
                    style: cell.style,
                    width: if wide { 2 } else { 1 },
                    unconfirmed: false,
                });
            }
        }
        Some(Overlay {
            cells,
            caret: Some((caret.x, caret.y)),
        })
    }
}

impl Predictor for Oracle<'_> {
    fn key(&mut self, _: Duration, index: usize, _: Option<&Key>) {
        self.pressed = Some(index);
        self.draw();
    }

    fn frame(&mut self, _: Duration, state: usize, _: &Timeline, _: Hint<'_>) -> Result<()> {
        self.base = state;
        self.draw();
        Ok(())
    }

    fn overlay(&self) -> Option<&Overlay> {
        self.overlay.as_ref()
    }
}
