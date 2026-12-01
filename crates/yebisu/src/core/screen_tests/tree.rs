//! N panes (Option C): a nested tree tiles while every pane keeps the
//! 280 x 206 pt minimum along each axis the tree divides; past that, or
//! zoomed, or protected, the focused pane gets the whole column and the
//! others keep their sizes. A flat row keeps the two-pane rule exactly.
use super::support::{column, size};
use crate::core::{
    pane_tree::{Axis, Node},
    screen::{arrange, publish_for, sizes},
    store::Saved,
};
use sheprd_backend::{Size, TerminalId};

fn id(name: &str) -> TerminalId {
    TerminalId::new(name.to_owned()).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// `[ a | b / d | c ]`, `d` focused.
fn nested() -> Saved {
    let mut tree = Node::flat(&["a", "b", "c"], false);
    assert!(tree.split("b", "d", ("pd".into(), "sd".into()), Axis::Column));
    Saved {
        ids: ["a", "b", "d", "c"].map(id).to_vec(),
        active: 2,
        tree: Some(tree),
        ..Saved::default()
    }
}

#[test]
fn a_nested_tree_tiles_with_each_pane_its_own_rect() -> crate::Result<()> {
    let saved = nested();
    let whole = size(200, 60)?;
    let wide = Some(column(1700.0, 1000.0, (8.0, 16.0)));
    let arranged = arrange(whole, &saved, wide);
    assert!(!arranged.single);
    let sent = sizes(whole, &saved, wide)?;
    let rects = arranged.layout.rects;
    assert_eq!(sent.len(), 4);
    for (sent, rect) in sent.iter().zip(&rects) {
        assert_eq!(*sent, Some(Size::new(rect.cols, rect.rows)?));
    }
    // Unequal panes: the stacked two are half as tall as the others.
    assert!(rects[1].rows < rects[0].rows && rects[2].rows < rects[3].rows);
    Ok(())
}

#[test]
fn past_the_minimum_the_focused_pane_takes_the_column() -> crate::Result<()> {
    let saved = nested();
    let cell = (8.0, 16.0);
    let mut seen = (false, false);
    for width in (600..=1800).step_by(20) {
        let metrics = column(width as f32, 1000.0, cell);
        let whole = size((width as f32 / cell.0) as u16, 60)?;
        let arranged = arrange(whole, &saved, Some(metrics));
        let (least_cols, _) = metrics.minimum_cells();
        if arranged.single {
            seen.0 = true;
            // Hidden panes keep their sizes; the focused one gets the column.
            assert_eq!(
                sizes(whole, &saved, Some(metrics))?,
                vec![None, None, Some(whole), None],
                "{width}"
            );
        } else {
            seen.1 = true;
            for rect in &arranged.layout.rects {
                assert!(rect.cols >= least_cols, "{width}: {rect:?}");
            }
        }
    }
    assert_eq!(
        seen,
        (true, true),
        "both sides of the boundary were reached"
    );
    // Too short for the stacked pair: one pane, however wide.
    let short = column(1800.0, 380.0, cell);
    assert!(arrange(size(225, 23)?, &saved, Some(short)).single);
    Ok(())
}

#[test]
fn zoom_and_protected_layouts_draw_one_pane() -> crate::Result<()> {
    let whole = size(200, 60)?;
    let wide = Some(column(1700.0, 1000.0, (8.0, 16.0)));
    let mut zoomed = nested();
    zoomed.zoomed = true;
    assert!(arrange(whole, &zoomed, wide).single);
    assert!(arrange(whole, &zoomed, None).single);
    let mut protected = nested();
    protected.protected = true;
    assert!(arrange(whole, &protected, None).single);
    let screens = (0..4)
        .map(|_| super::support::screen("x", 10, 10))
        .collect::<Vec<_>>();
    let live = publish_for(&screens, &zoomed, whole, (1, 1, 0), wide);
    let surface = live.surface.as_ref().unwrap_or_else(|| panic!("surface"));
    assert_eq!(surface.panes.len(), 1);
    assert_eq!(surface.panes[0].pane_id, "d");
    assert!(live.status.contains("Zoomed"), "{}", live.status);
    // Every pane stays in the snapshot for the navigator.
    let snapshot = live.snapshot.as_ref().unwrap_or_else(|| panic!("snapshot"));
    assert_eq!(snapshot.panes.len(), 4);
    Ok(())
}

#[test]
fn a_flat_row_keeps_the_equal_pane_rule() {
    for count in 2..=4 {
        let names = (0..count).map(|i| format!("p{i}")).collect::<Vec<_>>();
        let names = names.iter().map(String::as_str).collect::<Vec<_>>();
        for vertical in [false, true] {
            let tree = Node::flat(&names, vertical);
            for width in (300..=2400).step_by(45) {
                for height in [380.0, 700.0, 1100.0] {
                    let metrics = column(width as f32, height, (8.4, 17.0));
                    assert_eq!(
                        metrics.tree_fits(&tree),
                        metrics.equal_panes_fit(count, vertical),
                        "{count} {vertical} {width}x{height}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_lines_of_a_nested_tree_are_drawn_between_its_panes() -> crate::Result<()> {
    let saved = nested();
    let screens = (0..4)
        .map(|_| super::support::screen("x", 100, 60))
        .collect::<Vec<_>>();
    let whole = size(81, 25)?;
    let live = publish_for(&screens, &saved, whole, (1, 1, 0), None);
    let surface = live.surface.as_ref().unwrap_or_else(|| panic!("surface"));
    assert_eq!(surface.panes.len(), 4);
    let symbol = |x: u16, y: u16| {
        surface.frame.cells[usize::from(y) * 81 + usize::from(x)]
            .symbol
            .clone()
    };
    // The root's lines, and the stacked pair's line inside the middle one.
    assert_eq!(symbol(26, 3), "│");
    assert_eq!(symbol(53, 3), "│");
    assert_eq!(symbol(30, 12), "─");
    assert!(live.status.contains("Mixed"), "{}", live.status);
    Ok(())
}
