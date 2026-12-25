//! Partial updates patch the kept frame to exactly what a whole frame shows.
use super::support::{cell, saved, screen, size};
use crate::core::screen::{Screen, publish_for};
use sheprd_backend::SurfaceUpdate;
use sheprd_client::protocol::{CellData, CursorState, FrameData, PaneSurfacePatchRow};

fn cells(text: &str) -> Vec<CellData> {
    text.chars()
        .map(|c| cell(c.encode_utf8(&mut [0; 4])))
        .collect()
}

fn patch(x: u16, y: u16, text: &str) -> PaneSurfacePatchRow {
    PaneSurfacePatchRow {
        x,
        y,
        cells: cells(text),
    }
}

/// A screen given one whole frame of `lines`, padded with blanks.
fn whole(cols: u16, lines: &[&str], cursor: (u16, u16)) -> Screen {
    let mut all = Vec::new();
    for line in lines {
        let mut row = cells(line);
        row.resize(usize::from(cols), cell(" "));
        all.extend(row);
    }
    let mut screen = Screen::default();
    screen.apply(SurfaceUpdate::Frame(FrameData {
        width: cols,
        height: u16::try_from(lines.len()).unwrap_or_else(|e| panic!("{e}")),
        cells: all,
        cursor: Some(at(cursor)),
        hyperlinks: vec![],
        graphics: vec![],
    }));
    screen
}

fn at((x, y): (u16, u16)) -> CursorState {
    CursorState {
        x,
        y,
        visible: true,
        shape: 1,
    }
}

/// What the painter is given for `screen` alone in the tab.
fn drawn(screen: Screen, cols: u16, rows: u16) -> crate::Result<FrameData> {
    let live = publish_for(
        &[screen],
        &saved(0, false)?,
        size(cols, rows)?,
        (1, 1, 0),
        None,
    );
    let Some(surface) = live.surface else {
        panic!("published a surface");
    };
    Ok(surface.frame.clone())
}

#[test]
fn issue_2015_a_patched_screen_shows_every_reply_a_whole_frame_shows() -> crate::Result<()> {
    let mut patched = screen(" ", 40, 10);
    patched.apply(SurfaceUpdate::Rows {
        cursor: Some(at((10, 7))),
        rows: vec![
            // Not of this screen; it must not cost the rows after it.
            patch(0, 10, "gone"),
            patch(0, 3, "Foundation Models SDK"),
            patch(0, 7, "JSON Lines"),
        ],
    });
    let mut lines = [""; 10];
    lines[3] = "Foundation Models SDK";
    lines[7] = "JSON Lines";
    let expected = drawn(whole(40, &lines, (10, 7)), 40, 10)?;
    assert_eq!(expected.cells.len(), 400);
    assert_eq!(drawn(patched, 40, 10)?, expected);
    Ok(())
}

#[test]
fn issue_1344_streamed_runs_neither_drop_nor_double_characters() -> crate::Result<()> {
    let start = ["", "src/i18n/index.ts/i18n/index.ts"];
    let runs = [
        patch(0, 0, "inmutables en "),
        patch(14, 0, "cierres mensuales"),
        patch(17, 1, &" ".repeat(14)),
    ];
    let done = ["inmutables en cierres mensuales", "src/i18n/index.ts"];
    let mut patched = whole(40, &start, (0, 0));
    // One update a run, as a program streams them.
    for run in runs {
        patched.apply(SurfaceUpdate::Rows {
            cursor: Some(at((0, 1))),
            rows: vec![run],
        });
    }
    let expected = whole(40, &done, (0, 1));
    assert_eq!(patched.frame, expected.frame);

    // A run past the right edge keeps its own row's columns and no others.
    patched.apply(SurfaceUpdate::Rows {
        cursor: Some(at((0, 1))),
        rows: vec![patch(38, 0, "12345"), patch(40, 0, "6789")],
    });
    let clipped = format!("{:<38}12", done[0]);
    let expected = drawn(whole(40, &[&clipped, done[1]], (0, 1)), 40, 2)?;
    assert_eq!(drawn(patched, 40, 2)?, expected);
    Ok(())
}
