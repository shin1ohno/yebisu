//! What the server answers to a program that asks its terminal something
//! (device attributes, cursor position, colors). herdr-core does this on the
//! server; the app's emulator stays silent, so the page adds it to the one
//! terminal that stands for the server.

use alacritty_terminal::{
    Term,
    event::{Event, EventListener},
    grid::Dimensions,
    term::Config,
    vte::ansi::{Processor, Rgb, Timeout},
};
use std::{
    cell::RefCell,
    rc::Rc,
    time::Duration,
};

const FOREGROUND: Rgb = Rgb {
    r: 0xe4,
    g: 0xe5,
    b: 0xe7,
};
const BACKGROUND: Rgb = Rgb {
    r: 0x0b,
    g: 0x0c,
    b: 0x0d,
};
/// alacritty's index of the default background color.
const BACKGROUND_INDEX: usize = 257;

#[derive(Clone, Default)]
struct Replies(Rc<RefCell<Vec<u8>>>);

impl EventListener for Replies {
    fn send_event(&self, event: Event) {
        let text = match event {
            Event::PtyWrite(text) => text,
            Event::ColorRequest(index, format) => format(if index == BACKGROUND_INDEX {
                BACKGROUND
            } else {
                FOREGROUND
            }),
            _ => return,
        };
        if let Ok(mut replies) = self.0.try_borrow_mut() {
            replies.extend_from_slice(text.as_bytes());
        }
    }
}

/// Synchronized updates end only with the program's own sequence: this
/// terminal is never drawn, so nothing waits for it.
#[derive(Default)]
struct NoClock(bool);

impl Timeout for NoClock {
    fn set_timeout(&mut self, _: Duration) {
        self.0 = true;
    }

    fn clear_timeout(&mut self) {
        self.0 = false;
    }

    fn pending_timeout(&self) -> bool {
        self.0
    }
}

struct Dims {
    cols: u16,
    rows: u16,
}

impl Dimensions for Dims {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        usize::from(self.rows)
    }

    fn columns(&self) -> usize {
        usize::from(self.cols)
    }
}

pub(crate) struct Answerer {
    processor: Processor<NoClock>,
    replies: Replies,
    term: Term<Replies>,
}

impl Answerer {
    pub(crate) fn new(cols: u16, rows: u16) -> Self {
        let replies = Replies::default();
        let config = Config {
            scrolling_history: 0,
            kitty_keyboard: true,
            ..Config::default()
        };
        Self {
            processor: Processor::new(),
            term: Term::new(config, &Dims { cols, rows }, replies.clone()),
            replies,
        }
    }

    pub(crate) fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.processor.advance(&mut self.term, bytes);
        self.replies
            .0
            .try_borrow_mut()
            .map(|mut replies| std::mem::take(&mut *replies))
            .unwrap_or_default()
    }

    pub(crate) fn resize(&mut self, cols: u16, rows: u16) {
        self.term.resize(Dims { cols, rows });
    }
}
