//! Random tabs and random families against rules that are easy to read.
use yebisu_parity::family::{Member, arrange, urgency};
use yebisu_parity::map::{Drawn, MapSource, MapSpec, Mark, pane_at, tab_map};
use yebisu_parity::pane_tree::{Axis, Child, Extent, Node};

/// The same numbers on every run.
struct Dice(u32);

impl Dice {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as usize % bound
    }
}

fn tree(dice: &mut Dice, depth: usize, next: &mut usize) -> Node {
    *next += 1;
    let id = *next;
    if depth == 0 || dice.below(3) == 0 {
        return Node::leaf(&format!("t{id}"));
    }
    let children = (0..2 + dice.below(2))
        .map(|_| Child {
            extent: match dice.below(6) {
                0 => Extent::Pixels(50.0 + dice.below(300) as f64),
                size => Extent::Weight(size as f64 / 2.0),
            },
            node: tree(dice, depth - 1, next),
        })
        .collect();
    Node::Split {
        id: format!("s{id}"),
        axis: Axis::from_vertical(dice.below(2) == 0),
        children,
    }
}

#[test]
fn every_point_of_a_map_hits_a_pane_and_panes_keep_their_gap() {
    let mut dice = Dice(7);
    let mut drawn = 0;
    for round in 0..400 {
        let root = tree(&mut dice, 3, &mut 0);
        let spec = MapSpec {
            width: 300.0,
            height: 200.0,
            gap: dice.below(4) as f32,
            least: 1.0,
        };
        let source = MapSource::Tree {
            root: &root,
            real: (round % 2 == 0).then_some((900.0, 600.0)),
            focused: 0,
            zoomed: false,
        };
        let map = tab_map(&source, &|_| Mark::Idle, spec);
        let Drawn::Panes(panes) = &map.drawn else {
            continue;
        };
        drawn += 1;
        for (index, a) in panes.iter().enumerate() {
            assert_eq!(a.number, index + 1);
            let middle = pane_at(&map, a.x + a.w / 2.0, a.y + a.h / 2.0);
            assert_eq!(middle, Some(a), "{root:?}");
            for b in &panes[index + 1..] {
                let across = (b.x - a.x - a.w).max(a.x - b.x - b.w);
                let down = (b.y - a.y - a.h).max(a.y - b.y - b.h);
                assert!(across.max(down) >= spec.gap - 0.01, "{a:?} {b:?}");
            }
        }
        for _ in 0..50 {
            let (x, y) = (
                dice.below(3001) as f32 / 10.0,
                dice.below(2001) as f32 / 10.0,
            );
            assert!(pane_at(&map, x, y).is_some(), "{x} {y} {root:?} {spec:?}");
        }
    }
    assert!(drawn > 200, "{drawn}");
}

/// The rows below `top` as the rules say: listed helpers in the order of the
/// list, then the others.
fn below(
    top: usize,
    members: &[Member],
    order: &[usize],
    own: &dyn Fn(usize) -> bool,
) -> Vec<usize> {
    let mut kids: Vec<usize> = (0..members.len())
        .filter(|&kid| members[kid].parent.as_deref() == Some(members[top].address.as_str()))
        .filter(|&kid| !own(kid))
        .collect();
    kids.sort_by_key(|kid| {
        order
            .iter()
            .position(|at| at == kid)
            .unwrap_or(order.len() + kid)
    });
    let mut rows = Vec::new();
    for kid in kids {
        rows.push(kid);
        rows.extend(below(kid, members, order, own));
    }
    rows
}

#[test]
fn families_follow_the_rules_whatever_the_order_and_the_pins_are() {
    // The place of a mark in AGENTS; a pin is between Error and Working.
    let place = |mark: Mark, pinned: bool| match mark {
        Mark::NeedsYou => 0,
        Mark::Error => 1,
        _ if pinned => 2,
        mark => 1 + mark.rank(),
    };
    let mut dice = Dice(20_261_224);
    for _ in 0..2_000 {
        let count = 1 + dice.below(9);
        // Parents come earlier or not at all, so there is no circle here.
        let members: Vec<Member> = (0..count)
            .map(|n| Member {
                scope: 0,
                address: format!("t{n}"),
                parent: (dice.below(3) > 0)
                    .then(|| format!("t{}", dice.below(n + 1)))
                    .filter(|parent| *parent != format!("t{n}")),
                mark: Mark::ALL[dice.below(7)],
            })
            .collect();
        let pins: Vec<bool> = (0..count).map(|_| dice.below(5) == 0).collect();
        let mut order: Vec<usize> = (0..count).filter(|_| dice.below(5) > 0).collect();
        order.sort_by_key(|&n| place(members[n].mark, pins[n]));
        let own = |n: usize| pins[n] && order.contains(&n);

        let rows = arrange(&order, &members, &|n| pins[n], &|_| false);
        let mut tops = Vec::new();
        let mut at = 0;
        while let Some(top) = rows.get(at) {
            assert_eq!(top.depth, 0);
            let kids = below(top.index, &members, &order, &own);
            let shown: Vec<usize> = rows[at + 1..=at + kids.len()]
                .iter()
                .map(|r| r.index)
                .collect();
            assert_eq!(shown, kids, "{members:?} {order:?} {pins:?}");
            let marks: Vec<Mark> = kids.iter().map(|&kid| members[kid].mark).collect();
            assert_eq!(top.group, urgency(members[top.index].mark, &marks));
            assert_eq!(top.helpers, kids.len());
            assert_eq!(
                top.helper_mark,
                (!kids.is_empty()).then(|| Mark::most_urgent(marks))
            );
            tops.push((place(top.group, pins[top.index]), top.index));
            at += kids.len() + 1;
        }
        // A list in the order of AGENTS stays in it, and no listed row is lost.
        assert!(tops.is_sorted_by_key(|(place, _)| *place), "{tops:?}");
        assert!(order.iter().all(|n| rows.iter().any(|row| row.index == *n)));
    }
}
