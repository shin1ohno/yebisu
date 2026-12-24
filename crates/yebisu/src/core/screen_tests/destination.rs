//! `screen::destination` says where `publish`'s frame would send input,
//! without composing it.
use super::support::{saved, screen, size};
use crate::{core::screen::Screen, terminal_input};

fn ended(symbol: &str) -> Screen {
    Screen {
        ended: true,
        ..screen(symbol, 40, 10)
    }
}

#[test]
fn the_destination_is_that_of_the_composed_frame() -> crate::Result<()> {
    let blank = Screen::default;
    let cases: [[Screen; 2]; 6] = [
        [screen("a", 40, 10), screen("b", 40, 10)],
        [blank(), blank()],
        [screen("a", 40, 10), blank()],
        [blank(), screen("b", 40, 10)],
        [ended("a"), screen("b", 40, 10)],
        [ended("a"), ended("b")],
    ];
    let mut known = 0;
    for screens in &cases {
        for active in 0..2 {
            for (generation, epoch) in [(1, 0), (7, 3)] {
                let saved = saved(active, false)?;
                let live = super::super::publish(
                    screens,
                    &saved,
                    size(81, 10)?,
                    generation,
                    5,
                    epoch,
                    None,
                );
                let composed = terminal_input::destination(&live, generation);
                let cheap = super::super::destination(screens, &saved, generation, epoch);
                assert_eq!(cheap, composed);
                known += usize::from(cheap.is_some());
            }
        }
    }
    assert_eq!(known, 14, "fixture: both answers occur");
    Ok(())
}
