//! Whoever rests wakes as it was.

use super::*;
use crate::tap::{
    Nothing,
    noise::{Noise, seeds},
    state::assert_same,
};

#[test]
fn a_tap_that_rested_goes_on_as_before() {
    for seed in seeds(400) {
        let mut noise = Noise(seed);
        let (cols, rows) = (2 + noise.below(40) as u16, 1 + noise.below(9) as u16);
        let history = [0, 0, 7][noise.below(3)];
        let new = || {
            let tap = Tap::new(cols, rows, history, Nothing);
            match seed % 3 {
                0 => tap.with_origins(),
                1 => tap.holding_updates(),
                _ => tap,
            }
        };
        let (mut rested, mut other) = (new(), new());
        for step in 0..25 {
            let when = format!("seed {seed}, step {step}");
            if noise.chance(8) {
                let (cols, rows) = (2 + noise.below(40) as u16, 1 + noise.below(9) as u16);
                rested.resize(cols, rows);
                other.resize(cols, rows);
            }
            let bytes = noise.stream(usize::from(cols), usize::from(rows), 12);
            rested.feed(&bytes);
            other.feed(&bytes);
            rested = rested.rest().wake();
            assert_same(&mut rested, &mut other, &when);
        }
    }
}

/// Words, colours and Japanese on a screen of the usual size.
#[test]
fn a_resting_screen_is_small() {
    let mut tap = Tap::new(200, 120, 0, Nothing).with_origins();
    for line in 0..120 {
        let text = format!("\r\n\x1b[1;3{}mline {line}\x1b[m of a program: ", line % 8);
        tap.feed(text.as_bytes());
        tap.feed("words and 日本語の文字列、もう少し長く続く行".as_bytes());
    }
    let resting = tap.rest();
    let weight = |row: &Packed| row.text.len() + row.runs.len() * size_of::<Run>() + 32;
    let weight: usize = resting.shown.iter().map(weight).sum();
    assert!(weight < 80_000, "{weight}");
    assert!(resting.primary.is_empty());
}
