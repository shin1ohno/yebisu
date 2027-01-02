//! What a practice terminal paints, measured: which row is there, where its wide
//! characters stand and how wide iPadOS's own font draws them. And what the
//! process takes of the iPad's memory.
use super::{COMMIT, Finding, Label, environment, judged, native};
use crate::{app::Smoke, device_check::recorder, device_check::tap};
use gpui::{Context, TextRun, px};
use std::time::Duration;
use yebisu_check::result::Environment;

/// The practice host has printed and yebisu has painted within this time.
pub(super) const PAINTED: Duration = Duration::from_secs(6);
/// Half a point is one pixel of an iPad.
const PIXEL: f32 = 0.5;
/// What the practice host prints for the widths (dc-p3/4.1).
pub(super) const WIDE: &str = "日本語 かな カナ 漢字";
/// What the cost model of docs/scrollback.md counts with.
const MODEL: [(&str, usize); 2] = [("cell_size", 24), ("row_size", 32)];

pub(super) fn start(label: Label, cx: &mut Context<Smoke>) {
    match label.name.as_str() {
        "cell_widths" => until(label, cx, cells),
        "memory_metric" => label.record(footprint(native::footprint())),
        "memory_peak" => peak(label, cx),
        "memory_tool" => label.record(tool(COMMIT.unwrap_or_default())),
        name => {
            let found = layout(name, environment(), std::env::consts::ARCH);
            label.record(found);
        }
    }
}

/// How long the footprint is watched for its largest value, and how often.
const WATCHED: Duration = Duration::from_secs(3);
const EVERY: Duration = Duration::from_millis(100);

/// The largest footprint of three seconds in which nothing else is asked of the app.
fn peak(label: Label, cx: &mut Context<Smoke>) {
    let executor = cx.background_executor().clone();
    cx.background_executor()
        .spawn(async move {
            let end = tap::now() + WATCHED;
            let mut largest = native::footprint();
            while tap::now() < end {
                executor.timer(EVERY).await;
                largest = largest.max(native::footprint());
            }
            label.record(footprint(largest));
        })
        .detach();
}

fn cells(app: &Smoke, cx: &mut Context<Smoke>) -> Finding {
    match recorder::painted_row(WIDE) {
        Some((_, columns)) => widths(
            &columns,
            &measure(app, cx),
            app.terminal.geometry.cell_width,
        ),
        // The host has printed it.
        None => Finding::Bad(format!("no row reads {WIDE}")),
    }
}

/// A row on the screen reads exactly `text`.
pub(super) fn row(label: Label, text: String, cx: &mut Context<Smoke>) {
    until(label, cx, move |_, _| match recorder::painted_row(&text) {
        Some((row, _)) => Finding::Good(format!("row {row} reads {text}")),
        None => Finding::Bad(format!("no row reads {text} alone")),
    });
}

/// Looks at the app until the finding is good or the time is over.
fn until(
    label: Label,
    cx: &mut Context<Smoke>,
    look: impl Fn(&Smoke, &mut Context<Smoke>) -> Finding + 'static,
) {
    cx.spawn(async move |weak, cx| {
        let end = tap::now() + PAINTED;
        loop {
            let Ok(found) = weak.update(cx, |app, cx| look(app, cx)) else {
                return;
            };
            if found.is_good() || label.turn.over() || tap::now() >= end {
                return label.record(found);
            }
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
        }
    })
    .detach();
}

/// A character as the font draws it, in points from where its cell begins.
#[derive(Clone, Copy, Debug)]
struct Glyph {
    advance: f32,
    left: f32,
    right: f32,
}

/// Each character of [`WIDE`] in the font the system takes for it: the terminal's
/// own has no Japanese.
fn measure(app: &Smoke, cx: &mut Context<Smoke>) -> Vec<(char, Option<Glyph>)> {
    let fonts = cx.text_system().clone();
    let system = gpui::WindowTextSystem::new(fonts.clone());
    let size = px(app.terminal.painter.font_size);
    let font = gpui::font(app.terminal.font.family.clone());
    let wide = WIDE.chars().filter(|letter| *letter != ' ');
    wide.map(|letter| {
        let text = letter.to_string();
        let run = TextRun {
            len: text.len(),
            font: font.clone(),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = system.layout_line(&text, size, &[run], None);
        let used = line.runs.first().map(|run| run.font_id);
        let glyph = used.and_then(|font| {
            let ink = fonts.typographic_bounds(font, size, letter).ok()?;
            Some(Glyph {
                advance: f32::from(line.width),
                left: f32::from(ink.left()),
                right: f32::from(ink.right()),
            })
        });
        (letter, glyph)
    })
    .collect()
}

/// Nine characters, each two cells behind the one before it (three after a
/// space), and each drawn inside its own two cells.
fn widths(columns: &[(char, u16)], glyphs: &[(char, Option<Glyph>)], cell: f32) -> Finding {
    let mut wanted = columns.first().map_or(0, |(_, column)| *column);
    for (letter, column) in columns {
        if *column != wanted {
            return Finding::Bad(format!("{letter} is in column {column}, not {wanted}"));
        }
        wanted += if *letter == ' ' { 1 } else { 2 };
    }
    let (mut least, mut most) = (f32::INFINITY, 0_f32);
    for (letter, glyph) in glyphs {
        let Some(glyph) = glyph else {
            return Finding::Bad(format!("no font draws {letter}"));
        };
        let cells = glyph.advance / cell;
        if cells <= 1. || glyph.advance > 2. * cell + PIXEL {
            return Finding::Bad(format!("{letter} is {cells:.2} cells wide"));
        }
        if glyph.left < -PIXEL || glyph.right > 2. * cell + PIXEL {
            return Finding::Bad(format!("{letter} is drawn out of its two cells"));
        }
        (least, most) = (least.min(cells), most.max(cells));
    }
    Finding::Good(format!(
        "{} characters in two cells each, {least:.2} to {most:.2} cells wide, a cell is {cell:.2} pt",
        glyphs.len()
    ))
}

/// What iPadOS counts against the app's memory limit.
fn footprint(bytes: Option<u64>) -> Finding {
    match bytes {
        Some(bytes) if bytes > 0 => Finding::Good(format!("phys_footprint, {bytes} bytes now")),
        Some(_) => Finding::Bad("phys_footprint is 0".into()),
        None => Finding::Open("only iPadOS has phys_footprint".into()),
    }
}

/// The recorder of this build is what measures.
fn tool(commit: &str) -> Finding {
    let known = commit.len() == 40 && commit.bytes().all(|byte| byte.is_ascii_hexdigit());
    judged(known, format!("the session in yebisu {commit}"))
}

/// The size of a cell or a row of the history in this build. Only the one for
/// the device says what it is there.
fn layout(name: &str, environment: Environment, architecture: &str) -> Finding {
    use alacritty_terminal::{grid::Row, term::cell::Cell};
    let bytes = match name {
        "cell_size" => size_of::<Cell>(),
        _ => size_of::<Row<Cell>>(),
    };
    let model = MODEL.iter().find(|(named, _)| *named == name);
    let said = format!(
        "{bytes} bytes on {architecture}; the cost model has {}",
        model.map_or(0, |(_, bytes)| *bytes)
    );
    if environment == Environment::Device && architecture == "aarch64" {
        Finding::Good(said)
    } else {
        Finding::Open(format!("{said}, and this is no iPad"))
    }
}

#[cfg(test)]
#[path = "auto_look_tests.rs"]
mod tests;
