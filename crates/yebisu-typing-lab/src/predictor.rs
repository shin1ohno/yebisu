//! Who guesses: nobody, the engine under test, or the oracle that proves the
//! scorer right.

use crate::{
    Error, Result,
    caret::same_line,
    net::Random,
    screens::{BLANK, State, Timeline},
    truth::Truths,
};
use std::time::Duration;
use yebisu_predict::{Counters, Engine, Hint, Key, Overlay, OverlayCell};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The oracle, but now and then with one wrong letter: the scorer must
    /// find every lie.
    Liar,
    None,
    Oracle,
    Predict,
}

impl Kind {
    pub fn parse(name: &str) -> Result<Self> {
        Ok(match name {
            "liar" => Self::Liar,
            "none" => Self::None,
            "oracle" => Self::Oracle,
            "predict" => Self::Predict,
            _ => {
                return Err(Error::Usage(format!(
                    "unknown engine {name:?}: none, predict, oracle or liar"
                )));
            }
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Liar => "liar",
            Self::None => "none",
            Self::Oracle => "oracle",
            Self::Predict => "predict",
        }
    }

    /// `seed` chooses the liar's lies.
    pub fn start<'a>(
        self,
        timeline: &'a Timeline,
        truths: &'a Truths,
        seed: &str,
    ) -> Box<dyn Predictor + 'a> {
        let oracle = Oracle {
            timeline,
            truths,
            base: 0,
            pressed: None,
            overlay: None,
        };
        match self {
            Self::Liar => Box::new(Liar::new(oracle, seed)),
            Self::None => Box::new(Nobody),
            Self::Oracle => Box::new(oracle),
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
    fn lies(&self) -> &[Lie] {
        &[]
    }
}

/// Something wrong that was drawn on purpose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lie {
    /// The key it was drawn at.
    pub key: usize,
    /// The confirmed screen under it.
    pub base: usize,
    pub x: u16,
    pub y: u16,
    pub letter: char,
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

/// Draws what the latest key does at once: the caret's row and the row above
/// it, where typing can change something. It may use nothing but overlay
/// cells, as an engine must.
struct Oracle<'a> {
    timeline: &'a Timeline,
    truths: &'a Truths,
    base: usize,
    pressed: Option<usize>,
    overlay: Option<Overlay>,
}

impl<'a> Oracle<'a> {
    /// What the screen is after key `index`, as far as it can be known.
    fn target(&self, index: usize) -> Option<&'a State> {
        let truth = self.truths.keys.get(index)?;
        let derived = self.truths.derived.get(index)?;
        Some(
            derived
                .as_ref()
                .unwrap_or_else(|| self.timeline.state(truth.state)),
        )
    }

    fn draw(&mut self) {
        self.overlay = self.guess();
    }

    fn guess(&self) -> Option<Overlay> {
        let pressed = self.pressed?;
        let truth = self.truths.keys.get(pressed)?;
        let base = self.timeline.state(self.base);
        let after = self.target(pressed)?;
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

/// One lie in this many keys.
const LIE_EVERY: u64 = 50;

struct Liar<'a> {
    oracle: Oracle<'a>,
    random: Random,
    /// The key at or after which the next lie is told.
    next: usize,
    told: Vec<Lie>,
    lie: Option<Overlay>,
}

impl<'a> Liar<'a> {
    fn new(oracle: Oracle<'a>, seed: &str) -> Self {
        let mut liar = Self {
            oracle,
            random: Random::stream(1, &format!("liar/{seed}")),
            next: 0,
            told: Vec::new(),
            lie: None,
        };
        liar.next = liar.below(LIE_EVERY);
        liar
    }

    fn below(&mut self, count: u64) -> usize {
        usize::try_from(self.random.between(0, count - 1)).unwrap_or(0)
    }

    /// The oracle's guess with one letter on the caret's row that is neither
    /// there now nor there after the key.
    fn make(&mut self, index: usize) -> Option<(Lie, Overlay)> {
        let timeline = self.oracle.timeline;
        let base = timeline.state(self.oracle.base);
        let target = self.oracle.target(index)?;
        let mut overlay = self.oracle.overlay.clone().unwrap_or_else(|| Overlay {
            cells: Vec::new(),
            caret: base.caret.map(|caret| (caret.x, caret.y)),
        });
        let (_, y) = overlay.caret?;
        let cols = u64::try_from(base.row(i32::from(y))?.cells.len()).ok()?;
        // What an older key left there is late, not a lie.
        let (truths, shown) = (self.oracle.truths, self.oracle.base);
        let older = (0..=index)
            .rev()
            .take_while(move |&index| truths.keys[index].state > shown)
            .flat_map(|index| {
                let truth = timeline.state(truths.keys[index].state);
                truths.derived[index].iter().chain([truth])
            });
        let x = self.below(cols.max(1));
        let column = u16::try_from(x).ok()?;
        // By the screen's rows and by the caret's, as the scorer looks at them.
        let there = |state: &State| {
            let look = |y: u16| Some(state.row(i32::from(y))?.cells.get(x)?.look);
            [look(y), state.caret.and_then(|caret| look(caret.y))]
        };
        let taken: Vec<Option<u32>> = older.chain([base, target]).flat_map(there).collect();
        let start = self.random.between(0, 25);
        let letter = (0..26)
            .filter_map(|step| char::from_u32(u32::from('a') + ((start + step) % 26) as u32))
            .find(|letter| {
                let look = timeline.symbols.look(letter.encode_utf8(&mut [0; 4]));
                !taken.contains(&Some(look))
            })?;
        overlay.cells.retain(|cell| (cell.x, cell.y) != (column, y));
        overlay.cells.push(OverlayCell {
            x: column,
            y,
            symbol: letter.to_string(),
            style: yebisu_predict::Style::default(),
            width: 1,
            unconfirmed: true,
        });
        let lie = Lie {
            key: index,
            base: self.oracle.base,
            x: column,
            y,
            letter,
        };
        Some((lie, overlay))
    }
}

impl Predictor for Liar<'_> {
    fn key(&mut self, now: Duration, index: usize, key: Option<&Key>) {
        self.oracle.key(now, index, key);
        self.lie = None;
        if index < self.next {
            return;
        }
        if let Some((lie, overlay)) = self.make(index) {
            self.lie = Some(overlay);
            self.told.push(lie);
            self.next = index + 1 + self.below(2 * LIE_EVERY - 1);
        }
    }

    fn frame(
        &mut self,
        now: Duration,
        state: usize,
        timeline: &Timeline,
        hint: Hint<'_>,
    ) -> Result<()> {
        self.lie = None;
        self.oracle.frame(now, state, timeline, hint)
    }

    fn overlay(&self) -> Option<&Overlay> {
        self.lie.as_ref().or(self.oracle.overlay.as_ref())
    }

    fn lies(&self) -> &[Lie] {
        &self.told
    }
}
