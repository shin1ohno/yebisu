//! A program that rewrites a cell with new colors only (issue #1757).
use super::support::{feed, saved, size};
use crate::core::screen::{Screen, publish_for};

#[test]
fn issue_1757_a_repaint_of_the_colours_alone_shows_at_once() -> crate::Result<()> {
    let size = size(51, 40)?;
    let mut emulator = sheprd_terminal::Emulator::new(size, 100);
    let mut screens = [Screen::default()];
    let mut border = |bytes: &str| -> crate::Result<_> {
        let whole = feed(&mut screens[0], &mut emulator, bytes);
        let live = publish_for(&screens, &saved(0, false)?, size, (1, 1, 0), None);
        let Some(surface) = live.surface else {
            panic!("published a surface");
        };
        let cell = &surface.frame.cells[51 + 1];
        Ok((whole, cell.symbol.clone(), cell.fg, cell.bg))
    };
    // OpenCode's block border: fg #35322D on bg #1F1C16, then swapped.
    let first = border("\x1b[2;2H\x1b[38;2;53;50;45m\x1b[48;2;31;28;22m┃")?;
    assert_eq!(first, (true, "┃".into(), 0x0235_322d, 0x021f_1c16));
    let swapped = border("\x1b[2;2H\x1b[38;2;31;28;22m\x1b[48;2;53;50;45m┃")?;
    assert_eq!(swapped, (false, "┃".into(), 0x021f_1c16, 0x0235_322d));
    Ok(())
}
