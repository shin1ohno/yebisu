use super::super::test_frames::{page, row, surface};
use super::*;
use sheprd_client::protocol::SurfaceRect;

fn typed(x: u16, symbol: &str, width: u8) -> OverlayCell {
    OverlayCell {
        x,
        y: 0,
        symbol: symbol.into(),
        style: Style::default(),
        width,
        unconfirmed: true,
    }
}

fn region(surface: &PaneSurfaceFrame) -> Region {
    let target = crate::terminal::InputTarget::Pane("w1:p1".into());
    Region::of(surface, &target).unwrap_or_else(|| panic!("a region"))
}

struct Desk {
    base: Arc<PaneSurfaceFrame>,
    region: Region,
    cache: Option<Composed>,
}

impl Desk {
    fn new(text: &str) -> Self {
        let base = Arc::new(surface(page(12, 2, &[text], (0, 0)), 1));
        Self {
            region: region(&base),
            base,
            cache: None,
        }
    }
    fn compose(&mut self, cells: Vec<OverlayCell>, caret: (u16, u16)) -> Arc<PaneSurfaceFrame> {
        if let Some(cache) = &mut self.cache {
            cache.stale = true;
        }
        let overlay = Overlay {
            cells,
            caret: Some(caret),
        };
        let guess = Guess {
            region: &self.region,
            overlay: &overlay,
            parked: true,
        };
        compose(&mut self.cache, &self.base, guess)
    }
}

#[test]
fn a_wide_character_takes_its_spacer_cell() {
    let mut desk = Desk::new("$ ");
    let drawn = desk.compose(vec![typed(2, "語", 2)], (4, 0));
    let cells = &drawn.frame.cells;
    assert_eq!((cells[2].symbol.as_str(), cells[2].skip), ("語", false));
    assert_eq!((cells[3].symbol.as_str(), cells[3].skip), ("", true));
}

#[test]
fn half_of_a_wide_character_never_stays() {
    let mut desk = Desk::new("$ 日本");
    // Over the first half, then over the second half of another.
    let drawn = desk.compose(vec![typed(2, "a", 1), typed(5, "b", 1)], (6, 0));
    let shown: Vec<_> = drawn.frame.cells[2..6]
        .iter()
        .map(|cell| (cell.symbol.as_str(), cell.skip))
        .collect();
    assert_eq!(
        shown,
        [("a", false), (" ", false), (" ", false), ("b", false)]
    );
}

/// A second guess on the same frame reuses the copy and leaves nothing of
/// the first behind.
#[test]
fn a_new_guess_starts_from_the_confirmed_frame() {
    let mut desk = Desk::new("$ 日本");
    let first = desk.compose(vec![typed(2, "abcd", 1), typed(7, "z", 1)], (8, 0));
    let copy = Arc::as_ptr(&first);
    drop(first);
    let second = desk.compose(vec![typed(6, "c", 1)], (7, 0));
    assert_eq!(Arc::as_ptr(&second), copy, "every cell was copied again");
    assert_eq!(row(&second.frame, 0), "$ 日本c");
    assert_eq!(second.frame.cells[3], desk.base.frame.cells[3]);
    // Nobody may see a frame change that is still being painted.
    let third = desk.compose(vec![], (0, 0));
    assert_eq!(row(&second.frame, 0), "$ 日本c");
    assert_eq!(third.frame, desk.base.frame);
}

#[test]
fn an_unstyled_character_keeps_the_ground_it_stands_on() {
    let mut desk = Desk::new("$ ");
    let mut base = PaneSurfaceFrame::clone(&desk.base);
    for cell in &mut base.frame.cells {
        cell.bg = 0x0233_3333;
    }
    desk.base = Arc::new(base);
    let drawn = desk.compose(vec![typed(2, "a", 1)], (3, 0));
    assert_eq!(drawn.frame.cells[2].bg, 0x0233_3333);
}

/// Claude Code's empty line on Herdr 1: the caret cell's own ground is the
/// text colour, which a character typed there must not take.
#[test]
fn a_character_over_an_exchanged_caret_takes_the_ground_beside_it() {
    for (modifier, ground) in [(0, 0x0211_1111), (crate::terminal::REVERSED, 0x02ff_ffff)] {
        let mut desk = Desk::new("> ");
        let mut base = PaneSurfaceFrame::clone(&desk.base);
        base.frame.cells[1].bg = 0x0211_1111;
        base.frame.cells[2].bg = 0x02ff_ffff;
        base.frame.cells[2].modifier = modifier;
        if let Some(cursor) = &mut base.frame.cursor {
            (cursor.x, cursor.visible) = (2, false);
        }
        desk.base = Arc::new(base);
        let drawn = desk.compose(vec![typed(2, "a", 1)], (3, 0));
        assert_eq!(drawn.frame.cells[2].bg, ground, "modifier {modifier}");
    }
}

#[test]
fn nothing_is_written_outside_the_region() {
    let mut desk = Desk::new("$ ");
    let mut base = PaneSurfaceFrame::clone(&desk.base);
    base.panes = crate::mock_peer::split::panes(12, 2, [true, true], false);
    base.panes[0].inner_rect = SurfaceRect {
        x: 1,
        y: 0,
        width: 4,
        height: 1,
    };
    desk.base = Arc::new(base);
    desk.region = region(&desk.base);
    let outside = vec![typed(4, "a", 1), typed(3, "語", 2), typed(0, "b", 1)];
    let drawn = desk.compose(outside, (9, 9));
    let changed: Vec<_> = (0..24)
        .filter(|&at| drawn.frame.cells[at] != desk.base.frame.cells[at])
        .collect();
    assert_eq!(changed, [1], "only the cell inside the pane");
    assert_eq!(drawn.frame.cursor, desk.base.frame.cursor);
}
