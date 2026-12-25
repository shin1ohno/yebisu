//! What real programs wrote, in `tests/captures`: bash, less, nano, tmux and
//! vim with Japanese text, recorded at 97 columns and 31 rows.

use alacritty_terminal::{
    Term,
    index::Line,
    term::Config,
    vte::ansi::{Processor, Timeout},
};
use std::{io::Read, path::Path, time::Duration};
use yebisu_recall::{
    model::{Event, PaintReason},
    screen::{Frame, Screen},
    tap::{Nothing, Quiet, Tap, row_text},
};

const COLS: u16 = 97;
const ROWS: u16 = 31;

fn captures() -> Vec<(String, Vec<u8>)> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/captures");
    let names = ["bash", "less", "nano", "tmux", "vim"];
    let read = |name: &str| -> std::io::Result<Vec<u8>> {
        let file = std::fs::File::open(folder.join(format!("{name}.zst")))?;
        let mut bytes = Vec::new();
        ruzstd::decoding::StreamingDecoder::new(file)
            .map_err(std::io::Error::other)?
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    names
        .map(|name| {
            let bytes = read(name).unwrap_or_else(|error| panic!("{name}: {error}"));
            (name.to_owned(), bytes)
        })
        .into()
}

fn drawn(bytes: Vec<u8>, reason: PaintReason) -> Screen {
    let mut screen = Screen::new(COLS, ROWS);
    screen.apply(&Event::Paint { reason, bytes });
    screen
}

#[test]
fn a_keyframe_anywhere_in_a_real_program() {
    for (name, bytes) in captures() {
        let mut screen = Screen::new(COLS, ROWS);
        let mut copies: Vec<Screen> = Vec::new();
        // An odd length, so that cuts fall into sequences and characters.
        for (step, piece) in bytes.chunks(1013).enumerate() {
            let event = Event::Output(piece.to_vec());
            screen.apply(&event);
            copies.iter_mut().for_each(|copy| copy.apply(&event));
            let frame: Frame = screen.frame();
            for copy in &copies {
                assert!(copy.frame() == frame, "{name} step {step}: a copy differs");
            }
            let keyframe = screen.keyframe();
            // Any terminal reads it. Only a mark that no one sees can be
            // missing there: that the last row goes on in the next one.
            let plain = drawn(keyframe.clone(), PaintReason::Redrawn);
            let rows = |screen: &Screen| -> Vec<String> {
                let rows = screen.text();
                rows.iter().map(|row| row.trim_end().to_owned()).collect()
            };
            assert_eq!(rows(&plain), rows(&screen), "{name} step {step}, plain");
            let copy = drawn(keyframe, PaintReason::Keyframe);
            assert!(copy.frame() == frame, "{name} step {step}: not restored");
            if copies.len() == 5 {
                copies.remove(0);
            }
            copies.push(copy);
        }
        assert!(copies.len() > 1, "{name} is empty");
    }
}

#[derive(Default)]
struct Immediately;

impl Timeout for Immediately {
    fn set_timeout(&mut self, _: Duration) {}
    fn clear_timeout(&mut self) {}
    fn pending_timeout(&self) -> bool {
        false
    }
}

/// Where the tap follows herdr-core and not the emulator it is built on, no
/// real program shows the difference.
#[test]
fn real_programs_look_as_in_the_bare_emulator() {
    for (name, bytes) in captures() {
        let mut tap = Tap::new(COLS, ROWS, 0, Nothing);
        let config = Config {
            scrolling_history: 0,
            ..Config::default()
        };
        let mut term = Term::new(config, tap.term(), Quiet);
        let mut parser = Processor::<Immediately>::new();
        for piece in bytes.chunks(4099) {
            tap.feed(piece);
            parser.advance(&mut term, piece);
            for line in 0..i32::from(ROWS) {
                let (mut ours, mut bare) = (String::new(), String::new());
                row_text(&tap.grid()[Line(line)][..], &mut ours);
                row_text(&term.grid()[Line(line)][..], &mut bare);
                assert_eq!(ours.trim_end(), bare.trim_end(), "{name} row {line}");
            }
        }
    }
}
