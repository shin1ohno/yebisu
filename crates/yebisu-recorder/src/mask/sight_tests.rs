//! What is kept of a row is what the row shows, whatever a program does. The
//! rows check that themselves whenever somebody asks for one.

// The emulator's own tests use the same noise.
#[allow(dead_code)]
#[path = "../../../yebisu-recall/src/tap/noise.rs"]
mod noise;

use super::super::{Masker, tests::rules};
use noise::Noise;
use yebisu_recall::model::{Event, Moment};

#[test]
fn a_kept_row_is_what_the_screen_shows() {
    let rules = rules();
    for seed in noise::seeds(250) {
        let mut noise = Noise(seed);
        let (mut cols, mut rows) = (2 + noise.below(40), 1 + noise.below(9));
        let mut masker = Masker::new(rules.clone(), cols as u16, rows as u16);
        let mut now = 0;
        for _ in 0..40 {
            now += noise.next() % 700;
            let event = match noise.below(20) {
                0 | 1 => {
                    cols = (cols + noise.below(12)).saturating_sub(4).clamp(2, 60);
                    rows = 1 + noise.below(9);
                    Event::Size {
                        cols: cols as u16,
                        rows: rows as u16,
                    }
                }
                2..=7 => Event::Output(noise.stream(cols, rows, 8)),
                8 => Event::Output(b"\x1b[?1049h".to_vec()),
                9 => Event::Output(b"\x1b[?1049l".to_vec()),
                _ => {
                    let mut out = Vec::new();
                    noise.wrapped(cols, rows, &mut out);
                    Event::Output(out)
                }
            };
            masker.push(Moment(now), event);
            masker.poll(Moment(now), &mut |_, _| ());
        }
        masker.finish(&mut |_, _| ());
    }
}
