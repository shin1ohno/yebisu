use super::*;

const AREA: Span = Span {
    top: 24.,
    bottom: 1000.,
};

fn row(top: f32) -> Option<Span> {
    Some(Span {
        top,
        bottom: top + 20.,
    })
}

/// The span the card may take.
fn taken(placed: Placed, area: Span) -> Span {
    match placed.edge {
        Edge::Top => Span {
            top: area.top,
            bottom: area.top + placed.max_height,
        },
        Edge::Bottom => Span {
            top: area.bottom - placed.max_height,
            bottom: area.bottom,
        },
    }
}

#[test]
fn it_stays_where_the_owner_put_it_while_that_is_free() {
    for edge in [Edge::Top, Edge::Bottom] {
        let placed = place(AREA, None, edge, false);
        assert_eq!((placed.edge, placed.pill), (edge, false));
        assert!(
            placed.max_height < AREA.height(),
            "the terminal stays in view"
        );
    }
    assert_eq!(
        place(AREA, row(40.), Edge::Bottom, false).edge,
        Edge::Bottom
    );
    assert_eq!(place(AREA, row(900.), Edge::Top, false).edge, Edge::Top);
}

#[test]
fn it_never_covers_the_composed_row() {
    // Every row, at every height a docked keyboard leaves.
    for bottom in [120., 260., 420., 700., 1000.] {
        let area = Span { bottom, ..AREA };
        for step in 0..=(bottom as usize / 5) {
            let at = row(step as f32 * 5.);
            for edge in [Edge::Top, Edge::Bottom] {
                for pill in [false, true] {
                    let placed = place(area, at, edge, pill);
                    let card = taken(placed, area);
                    let line = at.unwrap_or(area);
                    let clear = card.bottom <= line.top || card.top >= line.bottom;
                    let room = bottom >= 260.;
                    assert!(clear || !room, "{area:?} {at:?} {edge:?} {placed:?}");
                    assert!(!pill || placed.pill, "a pill stays one");
                }
            }
        }
    }
}

#[test]
fn it_moves_away_then_shrinks_when_no_edge_has_room() {
    let away = place(AREA, row(950.), Edge::Bottom, false);
    assert_eq!((away.edge, away.pill), (Edge::Top, false));
    let low = Span {
        bottom: 380.,
        ..AREA
    };
    let small = place(low, row(180.), Edge::Bottom, false);
    assert_eq!((small.edge, small.pill), (Edge::Bottom, true));
    assert_eq!(small.max_height, PILL);
}
