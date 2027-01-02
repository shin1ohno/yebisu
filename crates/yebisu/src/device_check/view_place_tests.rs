use super::*;

const AREA: Area = area(24., 1000.);
const WIDTHS: Widths = Widths {
    card: 560.,
    pill: 176.,
    strip: None,
};

const fn area(top: f32, bottom: f32) -> Area {
    Area {
        left: 8.,
        right: 1024.,
        span: Span { top, bottom },
    }
}

fn row(top: f32) -> Clear {
    Clear {
        row: Some(Span {
            top,
            bottom: top + 20.,
        }),
        ..Clear::default()
    }
}

fn part(left: f32, top: f32, right: f32, bottom: f32) -> Area {
    Area {
        left,
        right,
        span: Span { top, bottom },
    }
}

fn parts(parts: &[Area]) -> Clear {
    Clear {
        parts: parts.to_vec(),
        ..Clear::default()
    }
}

fn wish(edge: Edge, pill: bool) -> Wish {
    Wish {
        edge,
        pill,
        side: Side::Middle,
    }
}

/// What the card may take.
fn taken(placed: Placed) -> Area {
    let span = match placed.edge {
        Edge::Top => Span {
            top: placed.span.top,
            bottom: placed.span.top + placed.max_height,
        },
        Edge::Bottom => Span {
            top: placed.span.bottom - placed.max_height,
            bottom: placed.span.bottom,
        },
    };
    Area {
        left: placed.left,
        right: placed.left + placed.width,
        span,
    }
}

fn touch(a: Area, b: Area) -> bool {
    a.left < b.right && b.left < a.right && a.span.top < b.span.bottom && b.span.top < a.span.bottom
}

#[test]
fn it_stays_where_the_owner_put_it_while_that_is_free() {
    for edge in [Edge::Top, Edge::Bottom] {
        let placed = place(AREA, &Clear::default(), wish(edge, false), WIDTHS);
        assert_eq!((placed.edge, placed.pill), (edge, false));
        assert_eq!(placed.side, Side::Middle);
        assert!(
            placed.max_height < AREA.span.height(),
            "the terminal stays in view"
        );
    }
    let edge = |at: f32, edge: Edge| place(AREA, &row(at), wish(edge, false), WIDTHS).edge;
    assert_eq!(edge(40., Edge::Bottom), Edge::Bottom);
    assert_eq!(edge(900., Edge::Top), Edge::Top);
}

#[test]
fn it_never_covers_the_composed_row() {
    // Every row, at every height a docked keyboard leaves.
    for bottom in [120., 260., 420., 700., 1000.] {
        let area = area(24., bottom);
        for step in 0..=(bottom as usize / 5) {
            let clear = row(step as f32 * 5.);
            for edge in [Edge::Top, Edge::Bottom] {
                for pill in [false, true] {
                    let placed = place(area, &clear, wish(edge, pill), WIDTHS);
                    let card = taken(placed).span;
                    let line = clear.row.unwrap_or(area.span);
                    let free = card.bottom <= line.top || card.top >= line.bottom;
                    let room = bottom >= 260.;
                    assert!(free || !room, "{area:?} {line:?} {edge:?} {placed:?}");
                    assert!(!pill || placed.pill, "a pill stays one");
                }
            }
        }
    }
}

#[test]
fn it_moves_away_then_shrinks_when_no_edge_has_room() {
    let away = place(AREA, &row(950.), wish(Edge::Bottom, false), WIDTHS);
    assert_eq!((away.edge, away.pill), (Edge::Top, false));
    let small = place(
        area(24., 380.),
        &row(180.),
        wish(Edge::Bottom, false),
        WIDTHS,
    );
    assert_eq!((small.edge, small.pill), (Edge::Bottom, true));
    assert_eq!(small.max_height, PILL);
}

/// The sidebar, a row of tabs, the palette, the key row: whatever it is about.
#[test]
fn it_keeps_clear_of_the_parts_a_gesture_is_about() {
    let sidebar = part(0., 0., 290., 1000.);
    let tabs = part(290., 24., 1032., 72.);
    let status = part(0., 960., 1032., 1000.);
    let palette = part(232., 90., 800., 520.);
    for clear in [
        parts(&[sidebar]),
        parts(&[tabs]),
        parts(&[status]),
        parts(&[palette]),
        parts(&[sidebar, tabs, status]),
        Clear {
            parts: vec![tabs, status],
            ..row(500.)
        },
    ] {
        for edge in [Edge::Top, Edge::Bottom] {
            let placed = place(AREA, &clear, wish(edge, false), WIDTHS);
            assert!(!placed.pill, "{clear:?}: there is room");
            let card = taken(placed);
            let hit = clear.parts.iter().find(|part| touch(card, **part));
            assert!(hit.is_none(), "{card:?} over {hit:?}");
            assert!(card.left >= AREA.left && card.right <= AREA.right);
        }
    }
}

#[test]
fn it_stays_at_the_side_where_it_had_to_go() {
    let sidebar = parts(&[part(0., 0., 290., 1000.)]);
    let placed = place(AREA, &sidebar, wish(Edge::Bottom, false), WIDTHS);
    assert_eq!(placed.side, Side::Right);
    let again = Wish {
        side: placed.side,
        ..wish(placed.edge, false)
    };
    let stays = place(AREA, &Clear::default(), again, WIDTHS);
    assert_eq!((stays.side, stays.left), (Side::Right, placed.left));
}

/// Two parts leave no room for the card, and one that fills the window none at
/// all. The row where text is composed is free all the same.
#[test]
fn it_shrinks_between_parts_and_never_disappears() {
    let halves = parts(&[part(0., 180., 1032., 500.), part(0., 660., 1032., 1000.)]);
    let placed = place(AREA, &halves, wish(Edge::Bottom, false), WIDTHS);
    assert!(placed.pill);
    assert!(!halves.parts.iter().any(|one| touch(taken(placed), *one)));
    let whole = Clear {
        parts: vec![part(0., 0., 1032., 1000.)],
        ..row(960.)
    };
    let placed = place(AREA, &whole, wish(Edge::Bottom, false), WIDTHS);
    let card = taken(placed).span;
    assert!(placed.pill && card.bottom <= 960., "{placed:?}");
}

/// 375 points wide, above a docked keyboard: the buttons take two rows there.
#[test]
fn a_narrow_window_leaves_room_to_read() {
    let small = Area {
        left: 8.,
        right: 367.,
        span: Span {
            top: 28.,
            bottom: 400.,
        },
    };
    let widths = Widths {
        card: 359.,
        pill: 176.,
        strip: None,
    };
    let placed = place(small, &row(28.), wish(Edge::Bottom, false), widths);
    assert!(!placed.pill && placed.max_height >= 290., "{placed:?}");
}

/// The owner opens the card where it has no room: the row is the last it covers.
#[test]
fn an_opened_card_covers_the_parts_before_the_row() {
    let whole = part(0., 0., 1032., 1000.);
    let over = Clear {
        parts: vec![whole],
        ..row(500.)
    };
    let placed = open(AREA, &over, wish(Edge::Bottom, true), WIDTHS);
    assert!(!placed.pill && taken(placed).span.top >= 520., "{placed:?}");
    // Between a bar and a docked keyboard.
    for (area, row) in [(area(24., 340.), row(180.)), (area(24., 140.), row(60.))] {
        assert!(place(area, &row, wish(Edge::Bottom, false), WIDTHS).pill);
        let placed = open(area, &row, wish(Edge::Bottom, false), WIDTHS);
        assert!(!placed.pill && placed.max_height > 100., "{placed:?}");
    }
}

/// Where the card has no room, a strip with the next step lies there before the pill
/// does, and under the same rules.
#[test]
fn a_strip_says_what_comes_next_where_a_card_has_no_room() {
    let widths = Widths {
        strip: Some((448., 90.)),
        ..WIDTHS
    };
    let full = part(0., 0., 1032., 860.);
    let placed = place(AREA, &parts(&[full]), wish(Edge::Bottom, false), widths);
    assert!(placed.pill);
    assert_eq!((placed.width, placed.max_height), (448., 90.));
    assert!(!touch(taken(placed), full), "{placed:?}");
    // Less room than that leaves the pill.
    let more = part(0., 0., 1032., 920.);
    let placed = place(AREA, &parts(&[more]), wish(Edge::Bottom, false), widths);
    assert_eq!((placed.width, placed.max_height), (176., PILL));
    // With room for the card it is a card.
    let placed = place(AREA, &Clear::default(), wish(Edge::Bottom, false), widths);
    assert!(!placed.pill);
}
