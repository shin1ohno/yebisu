//! What is left on screen once a full-screen program exits (issue #1929).
use super::support::{feed, saved, size};
use crate::core::screen::{Screen, publish_for};

const COLS: u16 = 40;

/// The published rows after a TUI drew `rows` rows between `enter` and
/// `leave`, and whether each feed replaced the whole frame.
fn exited(enter: &str, rows: usize, leave: &str) -> crate::Result<(Vec<String>, [bool; 3])> {
    let size = size(COLS, 10)?;
    let mut emulator = sheprd_terminal::Emulator::new(size, 100);
    let mut screens = [Screen::default()];
    let mut feed = |bytes: &str| feed(&mut screens[0], &mut emulator, bytes);
    let tui = vec!["旧行 old ".repeat(4); rows].join("\r\n");
    let whole = [
        feed("PS> claude\r\n"),
        feed(&format!("{enter}{tui}")),
        feed(&format!(
            "{leave}calude: not recognized\r\nCheck the spelling"
        )),
    ];
    let live = publish_for(&screens, &saved(0, false)?, size, (1, 1, 0), None);
    let Some(surface) = live.surface else {
        panic!("published a surface");
    };
    let rows = surface
        .frame
        .cells
        .chunks(usize::from(COLS))
        .map(|row| {
            row.iter()
                .map(|cell| cell.symbol.as_str())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect();
    Ok((rows, whole))
}

#[test]
fn issue_1929_an_exited_tui_leaves_no_rows_under_the_shell() -> crate::Result<()> {
    // The alternate screen; the primary screen, scrolled by the TUI; and the
    // primary screen within its height, erased line by line as Ink does it,
    // which arrives as single rows.
    let below = "\x1b[10A\r\x1b[J".to_owned();
    let lines = "\x1b[2K\x1b[1A".repeat(6) + "\x1b[2K\r";
    for (enter, rows, leave, patched) in [
        ("\x1b[?1049h\x1b[H", 10, "\x1b[?1049l".to_owned(), false),
        ("", 10, below, false),
        ("", 7, lines, true),
    ] {
        let (shown, whole) = exited(enter, rows, &leave)?;
        assert!(
            shown
                .iter()
                .all(|row| !row.contains(['旧', '行', 'o']) || row == "calude: not recognized"),
            "{rows} rows, {enter:?}: {shown:?}"
        );
        let at = shown.iter().position(|row| row == "calude: not recognized");
        let Some(at) = at else {
            panic!("the shell's first row is clipped: {shown:?}");
        };
        assert_eq!(shown[at + 1], "Check the spelling");
        assert!(shown[at + 2..].iter().all(String::is_empty), "{shown:?}");
        if patched {
            assert!(!whole[1] && !whole[2], "fixture: single rows, {whole:?}");
        }
    }
    Ok(())
}
