//! The sidebar on the right: the same columns, mirrored.
use super::super::{
    ControlsReach, Input, Insets, Layout, ModSlot, RULE, Rect, Regions, SIDEBAR_HEADER_HEIGHT,
    SidebarSide,
};
use super::{layout, window};

fn right(input: Input) -> Layout {
    layout(Input {
        sidebar_side: SidebarSide::Right,
        ..input
    })
}

fn terminal(layout: &Layout) -> Rect {
    layout
        .terminal
        .rect()
        .unwrap_or_else(|| panic!("{:?}", layout.terminal))
}

#[test]
fn issue_1731_the_sidebar_and_the_rail_stand_at_the_right_edge() {
    let wide = window(1376.0, 1032.0);
    let out = right(wide);
    assert_eq!((out.sidebar.x, out.sidebar.width), (1076.0, 300.0));
    assert_eq!((out.tab_row.x, out.tab_row.width), (0.0, 1075.0));
    assert_eq!((terminal(&out).x, terminal(&out).width), (0.0, 1075.0));
    let rail = right(Input {
        sidebar_rail: true,
        ..wide
    });
    assert_eq!((rail.sidebar.x, rail.sidebar.width), (1304.0, 72.0));
    assert_eq!((terminal(&rail).x, terminal(&rail).width), (0.0, 1303.0));

    let left = layout(wide);
    assert_eq!((left.sidebar.x, left.sidebar.width), (0.0, 300.0));
    assert_eq!((left.tab_row.x, left.tab_row.width), (301.0, 1075.0));
    assert_eq!((terminal(&left).x, terminal(&left).width), (301.0, 1075.0));
}

/// Every width, with side insets and the right dock: only x changes, nothing
/// overlaps, and the two columns still fill the window.
#[test]
fn issue_1731_the_mirrored_window_gives_each_part_the_same_size() {
    for width in [353.0, 352.0, 605.0, 900.0, 1210.0, 1376.0] {
        for sidebar_rail in [false, true] {
            let input = Input {
                sidebar_rail,
                insets: Insets {
                    safe_left: 10.0,
                    safe_right: 20.0,
                    ..Insets::default()
                },
                regions: Regions {
                    m2: ModSlot::Wants(320.0),
                    ..Regions::default()
                },
                ..window(width + 30.0, 834.0)
            };
            let (a, b) = (layout(input), right(input));
            assert_eq!(a.sidebar.size(), b.sidebar.size(), "{width}");
            assert_eq!(a.tab_row.size(), b.tab_row.size(), "{width}");
            assert_eq!(terminal(&a).size(), terminal(&b).size(), "{width}");
            assert_eq!(a.m2.map(Rect::size), b.m2.map(Rect::size), "{width}");
            assert_eq!(b.tab_row.x, 10.0, "{width}");
            assert_eq!(b.sidebar.x, b.tab_row.right() + RULE, "{width}");
            assert_eq!(b.sidebar.right(), width + 10.0, "{width}");
            if let Some(dock) = b.m2 {
                assert!(!dock.overlaps(terminal(&b)) && !dock.overlaps(b.sidebar));
            }
        }
    }
}

#[test]
fn issue_1731_the_tab_row_clears_window_controls_over_it() {
    let with = |left, right_reach, status_icons| {
        right(Input {
            insets: Insets {
                window_controls: ControlsReach {
                    left,
                    right: right_reach,
                },
                status_icons,
                ..Insets::default()
            },
            ..window(1210.0, 834.0)
        })
    };
    let sides = |out: &Layout| {
        (
            out.right_sidebar.tab_row_leading,
            out.right_sidebar.header_trailing,
            out.controls.rail_top,
            out.controls.tab_row_trailing,
        )
    };
    assert_eq!(sides(&with(66.0, 9.5, 0.0)), (66.0, 0.0, 0.0, 0.0));
    // The status bar's icons are over the sidebar now, not the tab row.
    let icons = with(66.0, 9.5, 121.0);
    assert_eq!(sides(&icons), (66.0, 121.0, SIDEBAR_HEADER_HEIGHT, 0.0));
    let rtl = with(9.0, 66.0, 0.0);
    assert_eq!(sides(&rtl), (0.0, 66.0, SIDEBAR_HEADER_HEIGHT, 0.0));
    assert_eq!(sides(&with(9.5, 9.0, 0.0)), (0.0, 0.0, 0.0, 0.0));
}
