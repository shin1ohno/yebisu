//! SH1-150: real Herdr 1 full/patch cells and the Herdr 2 skip shape.
use crate::{app::Smoke, handoff::Selection, mock_peer};
use gpui::{ClipboardItem, MouseButton, TestAppContext, point, px, size};
use sheprd_backend::Size;
use sheprd_client::{
    ClientEvent,
    protocol::{CellData, FrameData},
};
use std::sync::Arc;
use unicode_width::UnicodeWidthChar;

fn frame(symbols: &[&str], skip: bool) -> FrameData {
    FrameData {
        width: symbols.len() as u16,
        height: 1,
        cells: symbols
            .iter()
            .map(|s| CellData {
                symbol: (*s).into(),
                fg: 0,
                bg: 0,
                modifier: 0,
                skip: skip && s.is_empty(),
                hyperlink: None,
            })
            .collect(),
        cursor: None,
        hyperlinks: vec![],
        graphics: vec![],
    }
}
fn select(frame: &FrameData, anchor: u16, end: u16) -> Selection {
    Selection {
        frame: Arc::new(frame.clone()),
        anchor: (anchor, 0),
        end: (end, 0),
        dragging: false,
    }
}
#[test]
fn sh1_150_herdr1_full() {
    check_cjk(" ", " ", " ", false);
}
#[test]
fn sh1_150_herdr1_patch() {
    check_cjk("", "", "", false);
}
#[test]
fn sh1_150_herdr1_mixed() {
    check_cjk(" ", "", " ", false);
}
#[test]
fn sh1_150_herdr2_skip() {
    check_cjk("", "", "", true);
}
fn check_cjk(a: &str, b: &str, c: &str, skip: bool) {
    let f = frame(&["日", a, "本", b, "語", c, " ", "A", "B", "C"], skip);
    for (start, end) in [(1, 9), (9, 1)] {
        let s = select(&f, start, end);
        assert_eq!(s.text().as_deref(), Some("日本語 ABC"));
        assert_eq!(s.spans(), vec![(0, 0..10)]);
        assert_eq!(s.highlights()[0].columns, 0..10);
    }
    for (start, end) in [(1, 3), (3, 1)] {
        let s = select(&f, start, end);
        assert_eq!(s.text().as_deref(), Some("日本"));
        assert_eq!(s.spans(), vec![(0, 0..4)]);
    }
    assert_eq!(select(&f, 3, 3).text().as_deref(), Some("本"));
}
#[test]
fn sh1_150_vs16_preserves_real_space_and_covered_text() {
    for spacer in ["", " "] {
        let f = frame(&["日", spacer, "✈️", "", " ", "X"], false);
        assert_eq!(select(&f, 1, 5).text().as_deref(), Some("日✈️ X"));
        assert_eq!(select(&f, 3, 3).text().as_deref(), Some("✈️"));
    }
    // Sequence-only width does not swallow a real space or nonempty cell.
    let f = frame(&["日", "", "✈️", " ", "X"], false);
    assert_eq!(select(&f, 1, 4).text().as_deref(), Some("日✈️ X"));
    let f = frame(&["日", "", "✈️", "X"], false);
    assert_eq!(select(&f, 1, 3).text().as_deref(), Some("日✈️X"));
}

#[gpui::test]
fn sh1_150_real_selection_and_clipboard_adapter(cx: &mut TestAppContext) {
    for spacer in [" ", ""] {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        // SH1-157 L2b retired the handoff band whose "Select: On" wrap moved
        // the terminal (L2a widened this to 1500); 1200 holds again.
        cx.simulate_resize(size(px(1200.), px(1000.)));
        view.update(cx, |this, cx| {
            this.terminal.open = true;
            this.terminal.live.apply(ClientEvent::Snapshot(Arc::new(
                serde_json::from_str(mock_peer::SNAPSHOT)
                    .unwrap_or_else(|e| panic!("fixture: {e}")),
            )));
            let mut surface = mock_peer::surface(7);
            // Keep the real surface geometry and populate one known row.
            for (x, s) in ["日", spacer, "本", spacer, "語", spacer, " ", "A", "B", "C"]
                .iter()
                .enumerate()
            {
                surface.frame.cells[160 + x].symbol = (*s).into();
                surface.frame.cells[160 + x].skip = false;
            }
            this.terminal
                .live
                .apply(ClientEvent::Surface(Arc::new(surface)));
            this.terminal.live.connected = true;
            this.terminal.link.inbox = Arc::new(std::sync::Mutex::new(this.terminal.live.clone()));
            cx.notify();
        });
        cx.run_until_parked();
        let before = view.update(cx, |this, _| this.terminal.geometry);
        view.update(cx, |this, cx| {
            this.handoff.select_mode = true;
            cx.notify();
        });
        cx.run_until_parked();
        let g = view.update(cx, |this, _| this.terminal.geometry);
        // Turning Select on must not move the terminal column (L2b).
        assert_eq!(
            g.grid.origin, before.grid.origin,
            "Select moved the terminal"
        );
        assert_eq!(g.grid.size, before.grid.size, "Select resized the terminal");
        let at =
            |x: f32| g.grid.origin + point(px((x + 0.5) * g.cell_width), px(2.5 * g.cell_height));
        cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
        cx.simulate_mouse_down(at(1.), MouseButton::Left, Default::default());
        cx.simulate_mouse_move(at(9.), Some(MouseButton::Left), Default::default());
        cx.simulate_mouse_up(at(9.), MouseButton::Left, Default::default());
        view.update(cx, |this, cx| {
            let s = this
                .handoff
                .selection
                .as_ref()
                .unwrap_or_else(|| panic!("selection"));
            assert_eq!(s.highlights()[0].columns, 0..10);
            this.copy_selection(cx);
            assert_eq!(this.handoff.clipboard_writes, 1);
        });
        assert_eq!(
            cx.read_from_clipboard()
                .and_then(|item| item.text())
                .as_deref(),
            Some("日本語 ABC")
        );
    }
}

/// What the terminal of either Herdr shows of `lines`. Herdr 1 marks no
/// wrapped row, and a blank can stand for the second half of a wide glyph.
fn terminal(lines: &[&str], width: u16, herdr2: bool) -> FrameData {
    let size = Size::new(width, 24).unwrap_or_else(|e| panic!("size: {e}"));
    let mut emulator = sheprd_terminal::Emulator::new(size, 100);
    emulator.feed(lines.join("\r\n").as_bytes());
    let mut frame = emulator.frame();
    if !herdr2 {
        for cell in &mut frame.cells {
            cell.modifier &= !sheprd_terminal::SOFT_WRAP;
            if std::mem::take(&mut cell.skip) {
                cell.symbol = " ".into();
            }
        }
    }
    frame
}

/// All of it, by Copy as One Line in the app.
fn one_line(cx: &mut TestAppContext, frame: &FrameData, herdr2: bool) -> String {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, cx| {
        this.terminal.open = true;
        this.terminal.core_mode = herdr2;
        this.terminal.live.apply(ClientEvent::Snapshot(Arc::new(
            serde_json::from_str(mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("fixture: {e}")),
        )));
        let mut surface = mock_peer::surface(7);
        surface.frame = frame.clone();
        surface.panes.clear();
        this.terminal
            .live
            .apply(ClientEvent::Surface(Arc::new(surface)));
        this.terminal.live.connected = true;
        this.terminal.link.inbox = Arc::new(std::sync::Mutex::new(this.terminal.live.clone()));
        this.sync_handoff();
        let width = usize::from(frame.width);
        let text = |cell: &CellData| !cell.symbol.trim().is_empty();
        let last = frame.cells.iter().rposition(text).unwrap_or_default();
        this.handoff.selection = Some(Selection {
            frame: Arc::new(frame.clone()),
            anchor: (0, 0),
            end: (frame.width - 1, (last / width) as u16),
            dragging: false,
        });
        this.copy_selection_as_one_line(cx);
    });
    cx.read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap_or_else(|| panic!("nothing was copied"))
}

/// dc-offline-finger/finger.55 and finger.63: in every other width a wide
/// character does not fit into the last column and begins the next row. The
/// blank it leaves is neither the end of the line nor a space in it.
#[gpui::test]
fn copy_as_one_line_drops_the_blank_before_a_wide_character(cx: &mut TestAppContext) {
    let lines = [
        "端末の文字を選んで一行にまとめて貼り付ける確認です。",
        "short",
        "abc漢字と英字mixedの行がどこで折り返しても一つの行になること",
        "end",
    ];
    for herdr2 in [false, true] {
        for width in 10..32 {
            let frame = terminal(&lines, width, herdr2);
            let mut wanted = String::new();
            for (index, line) in lines.iter().enumerate() {
                wanted.push_str(line);
                // On Herdr 1 a line that ends at the edge looks like a wrapped one.
                if index + 1 < lines.len() && (herdr2 || laid(line, width).0 < width) {
                    wanted.push('\n');
                }
            }
            let copied = one_line(cx, &frame, herdr2);
            assert_eq!(copied, wanted, "Herdr 2 {herdr2}, {width} columns");
        }
    }
}

/// The column after the last character of a line in `width` columns, and the
/// line without the spaces that no terminal tells from the blank before a
/// wide character: those in the last column above one.
fn laid(line: &str, width: u16) -> (u16, String) {
    let (mut column, mut text) = (0, String::new());
    let mut following = line.chars().skip(1);
    for character in line.chars() {
        let cells = character.width().unwrap_or_default() as u16;
        if column + cells > width {
            column = 0;
        }
        column += cells;
        let wide = following.next().is_some_and(|next| next.width() == Some(2));
        if !(character == ' ' && column == width && wide) {
            text.push(character);
        }
    }
    (column, text)
}

/// On Herdr 1 a line that ends one cell before the edge, above a line that
/// begins with a wide character, reads like a wrapped one and is joined
/// (docs/terminal-links.md). Herdr 2 marks what it wrapped.
#[gpui::test]
fn only_herdr2_tells_a_line_that_ends_before_the_edge(cx: &mut TestAppContext) {
    for (lines, herdr1) in [
        (["123456789", "日本語"], "123456789日本語"),
        (["12345678", "日本語"], "12345678\n日本語"),
        (["123456789", "abc"], "123456789\nabc"),
        (["1234567890", "abc"], "1234567890abc"),
    ] {
        let copied = [false, true].map(|herdr2| {
            let frame = terminal(&lines, 10, herdr2);
            one_line(cx, &frame, herdr2)
        });
        assert_eq!(copied, [herdr1.to_owned(), lines.join("\n")]);
    }
}

/// A space that falls into the last cell of a wrapped row is the text's own:
/// Herdr 2 marks that row too, so its line stays one and keeps the space.
#[gpui::test]
fn copy_as_one_line_keeps_a_space_at_the_edge_on_herdr2(cx: &mut TestAppContext) {
    let lines = [
        "one two three four  five six seven",
        "日本 語の 空白 も abc 漢字 x  y",
    ];
    for width in 4..24 {
        let frame = terminal(&lines, width, true);
        let wanted = lines.map(|line| laid(line, width).1).join("\n");
        assert_eq!(one_line(cx, &frame, true), wanted, "{width} columns");
    }
}
