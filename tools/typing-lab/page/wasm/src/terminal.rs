//! One terminal of the page.

use crate::{Error, Result, answer::Answerer, pack::Packed};
use sheprd_backend::{ClientPaneInputEvent, FrameData, Size};
use sheprd_terminal::Emulator;
use std::time::Duration;
use wasm_bindgen::prelude::wasm_bindgen;
use yebisu_predict::{
    Engine, Hint,
    herdr::{Pane, key},
};

/// Lines of history: the page shows only the live screen.
const HISTORY: usize = 0;

#[wasm_bindgen]
pub struct Terminal {
    answerer: Answerer,
    emulator: Emulator,
    engine: Option<Engine>,
    frame: FrameData,
    packed: Packed,
    program: Option<String>,
    replies: Vec<u8>,
}

#[wasm_bindgen]
impl Terminal {
    /// A blank terminal; `predicts` adds the engine.
    #[wasm_bindgen(constructor)]
    pub fn new(cols: u16, rows: u16, predicts: bool) -> Result<Self, wasm_bindgen::JsError> {
        Ok(Self::make(cols, rows, predicts)?)
    }

    /// Program output, in order. The engine sees the result at `settle`.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.emulator.feed(bytes);
        self.replies.extend(self.answerer.feed(bytes));
    }

    /// What the server writes back to a program that asked its terminal
    /// something since the last call.
    pub fn take_replies(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.replies)
    }

    /// The foreground program's name as the server reports it.
    pub fn set_program(&mut self, name: Option<String>) {
        self.program = name.filter(|name| !name.is_empty());
    }

    /// The output fed so far is one screen of the server, as of `now`.
    pub fn settle(&mut self, now: f64) -> Result<(), wasm_bindgen::JsError> {
        Ok(self.confirm(now)?)
    }

    /// The user's input event, at `now`: the guess is ready on return.
    pub fn key(&mut self, now: f64, event: &str) -> Result<(), wasm_bindgen::JsError> {
        Ok(self.press(now, event)?)
    }

    /// The bytes a program reads for the event under its current modes.
    pub fn encode(&self, event: &str) -> Result<Vec<u8>, wasm_bindgen::JsError> {
        Ok(self.bytes(event)?)
    }

    /// Lets time pass; true when the overlay changed.
    pub fn tick(&mut self, now: f64) -> bool {
        self.engine
            .as_mut()
            .is_some_and(|engine| engine.tick(at(now)))
    }

    /// When `tick` next has something to do.
    pub fn deadline(&self) -> Option<f64> {
        let deadline = self.engine.as_ref()?.deadline()?;
        Some(deadline.as_secs_f64() * 1000.0)
    }

    /// The confirmed screen: four numbers a cell (`pack.rs`).
    pub fn cells(&mut self) -> Vec<u32> {
        self.packed.clusters.clear();
        self.packed.cells(&self.frame)
    }

    /// The guess over it: six numbers a cell. Call after `cells`.
    pub fn overlay(&mut self) -> Vec<u32> {
        match self.engine.as_ref().and_then(Engine::overlay) {
            Some(overlay) => self.packed.overlay(overlay),
            None => Vec::new(),
        }
    }

    /// The cluster table of the last `cells` and `overlay`.
    pub fn clusters(&self) -> Vec<String> {
        self.packed.clusters.clone()
    }

    /// The caret as drawn: x, y, visible, shape, then the confirmed one's x
    /// and y, which differ while it is a guess. Empty while there is none.
    pub fn caret(&self) -> Vec<u32> {
        let cursor = self.frame.cursor.as_ref();
        let guess = self
            .engine
            .as_ref()
            .and_then(Engine::overlay)
            .and_then(|overlay| overlay.caret);
        let (visible, shape) = cursor.map_or((false, 0), |cursor| (cursor.visible, cursor.shape));
        let place = guess.or(cursor.map(|cursor| (cursor.x, cursor.y)));
        place.map_or_else(Vec::new, |(x, y)| {
            let (under_x, under_y) = cursor.map_or((x, y), |cursor| (cursor.x, cursor.y));
            vec![
                u32::from(x),
                u32::from(y),
                u32::from(visible),
                u32::from(shape),
                u32::from(under_x),
                u32::from(under_y),
            ]
        })
    }

    /// Since when the oldest unanswered key waits.
    pub fn waiting_since(&self) -> Option<f64> {
        let since = self.engine.as_ref()?.waiting_since()?;
        Some(since.as_secs_f64() * 1000.0)
    }

    /// keys, drawn, confirmed, repaired, silent, withheld.
    pub fn counters(&self) -> Vec<f64> {
        let Some(engine) = &self.engine else {
            return Vec::new();
        };
        let counters = engine.counters();
        [
            counters.keys,
            counters.drawn,
            counters.confirmed,
            counters.repaired,
            counters.silent,
            counters.withheld,
        ]
        .into_iter()
        .map(|count| count as f64)
        .collect()
    }

    pub fn resize(&mut self, cols: u16, rows: u16) -> Result<(), wasm_bindgen::JsError> {
        let size = Size::new(cols, rows).map_err(Error::from)?;
        self.emulator.resize(size);
        self.answerer.resize(cols, rows);
        self.frame = self.emulator.frame();
        Ok(())
    }

    /// Whether the program holds output back in a synchronized update.
    pub fn sync_pending(&self) -> bool {
        self.emulator.sync_pending()
    }

    /// Shows a synchronized update the program has not ended.
    pub fn end_sync(&mut self) {
        self.emulator.end_sync();
    }

    /// Whether pasted text would be bracketed.
    pub fn bracketed_paste(&self) -> bool {
        self.emulator.modes().bracketed_paste
    }
}

impl Terminal {
    pub fn make(cols: u16, rows: u16, predicts: bool) -> Result<Self> {
        let emulator = Emulator::new(Size::new(cols, rows)?, HISTORY);
        Ok(Self {
            answerer: Answerer::new(cols, rows),
            frame: emulator.frame(),
            emulator,
            engine: predicts.then(Engine::new),
            packed: Packed::default(),
            program: None,
            replies: Vec::new(),
        })
    }

    pub fn confirm(&mut self, now: f64) -> Result<()> {
        self.frame = self.emulator.frame();
        if let Some(engine) = &mut self.engine {
            let modes = self.emulator.modes();
            let hint = Hint {
                program: self.program.as_deref(),
                bracketed_paste: Some(modes.bracketed_paste),
                alternate_screen: Some(modes.alt_screen),
            };
            engine.frame(at(now), &Pane::whole(&self.frame), hint)?;
        }
        Ok(())
    }

    pub fn press(&mut self, now: f64, event: &str) -> Result<()> {
        let event: ClientPaneInputEvent = serde_json::from_str(event)?;
        if let (Some(engine), Some(key)) = (&mut self.engine, key(&event)) {
            engine.key(at(now), &key);
        }
        Ok(())
    }

    pub fn bytes(&self, event: &str) -> Result<Vec<u8>> {
        let event: ClientPaneInputEvent = serde_json::from_str(event)?;
        Ok(self.emulator.encode(&event))
    }
}

/// The page's clock as the engine's; a clock that is not a time reads as 0.
fn at(now: f64) -> Duration {
    Duration::try_from_secs_f64(now / 1000.0).unwrap_or_default()
}
