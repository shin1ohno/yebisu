//! What the record says was painted, against what yebisu believes.
use super::{
    native::{NativeField, NativeKey, Sample, pretend},
    rig::{FIELD, Rig, h1, judge},
    *,
};
use crate::device_check::practice;
use gpui::{Bounds, TestAppContext, TouchEvent, TouchId, TouchPhase as Phase, point, px, size};
use serde_json::{Value, json};
use sheprd_client::protocol::{
    PaneSurfaceFrame, PaneSurfacePane, PaneSurfaceScrollMetrics, SurfaceRect,
};
use std::sync::Arc;
use yebisu_check::{
    checks::{Check, Verdict},
    event::{By, Cell, Cells, Over, TouchPhase, WITHHELD},
};

const REAL: &str = "me@harbor.example";

/// The last event of `part`: its text, its rectangle and whether it is covered.
fn part<'a>(events: &'a [Event], name: &str) -> Option<&'a Event> {
    events
        .iter()
        .rev()
        .find(|event| matches!(event, Event::Drawn { part, .. } if part == name))
}

/// The terminal's own caret; the palette has one too.
fn terminals_caret(events: &[Event]) -> Option<&Event> {
    events.iter().rev().find(|event| {
        matches!(event, Event::Drawn { part, field, .. }
            if part == "caret" && *field == Some(FIELD))
    })
}

fn place(event: Option<&Event>) -> Option<Rect> {
    match event {
        Some(Event::Drawn { rect, .. }) => *rect,
        _ => None,
    }
}

fn said(event: Option<&Event>) -> Option<&str> {
    match event {
        Some(Event::Drawn { text, .. }) => text.as_deref(),
        _ => None,
    }
}

fn is_covered(event: Option<&Event>) -> bool {
    matches!(event, Some(Event::Drawn { covered: true, .. }))
}

fn fact(events: &[Event], name: &str) -> Option<Value> {
    events.iter().rev().find_map(|event| match event {
        Event::Screen { key, value } if key == name => Some(value.clone()),
        _ => None,
    })
}

fn frames(events: &[Event]) -> Vec<(u64, bool, Vec<String>)> {
    let frames = events.iter().filter_map(|event| match event {
        Event::Frame {
            generation,
            kept,
            marks,
            ..
        } => Some((*generation, *kept, marks.clone())),
        _ => None,
    });
    frames.collect()
}

fn as_marked() -> Check {
    Check::PaintedAsMarked {
        field: FIELD,
        gone_after: None,
    }
}

#[gpui::test]
fn the_composition_is_read_from_the_painter(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    rig.mark("kyouha", 0..4);
    rig.commit("kyouha");
    let right = rig.events();
    assert_eq!(said(part(&right, "composition")), None, "gone: {right:?}");
    assert_eq!(judge(&as_marked(), &right), Verdict::Pass, "{right:?}");
    // The input method set one text and yebisu paints another.
    rig.ui(|this, window, cx| {
        use gpui::EntityInputHandler as _;
        this.replace_and_mark_text_in_range(None, "kyou", Some(0..4), window, cx);
        this.terminal.input.composition.text = "kyo".into();
        cx.notify();
    });
    let wrong = rig.events();
    assert_eq!(said(part(&wrong, "composition")), Some("kyo"));
    assert!(matches!(judge(&as_marked(), &wrong), Verdict::Fail { .. }));
}

/// A palette holds more than its composition, and only the marked part is one.
#[gpui::test]
fn a_fields_composition_is_its_marked_part(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.down("cmd-shift-p", false);
    rig.frame();
    let session = rig.view.update(rig.cx, |this, _| {
        let session = this.actions.palette.session.as_ref();
        session.map(|session| session.field.clone())
    });
    let field = session.unwrap_or_else(|| panic!("the palette is closed"));
    rig.cx.update(|window, cx| {
        use gpui::EntityInputHandler as _;
        field.update(cx, |field, cx| {
            field.replace_text_in_range(None, "split ", window, cx);
            field.replace_and_mark_text_in_range(None, "dow", None, window, cx);
        });
    });
    rig.frame();
    let events = rig.events();
    let composition = part(&events, "composition");
    assert_eq!(said(composition), Some("dow"), "{events:?}");
    let (own, all) = (place(composition), place(part(&events, "palette.field")));
    let (own, all) = own.zip(all).unwrap_or_else(|| panic!("{events:?}"));
    assert!(
        all.holds(&own, 0.5) && own.x > all.x + 5.0,
        "{own:?} {all:?}"
    );
    assert_eq!(said(part(&events, "palette.field")), Some("split dow"));
    assert_eq!(fact(&events, "palette.marked"), Some("dow".into()));
}

#[gpui::test]
fn a_highlight_is_what_the_painter_filled(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    rig.select_first_word();
    let events = rig.events();
    let Some(Event::Drawn { cells, whole, .. }) = part(&events, "highlight") else {
        panic!("{events:?}");
    };
    assert_eq!((cells.as_slice(), *whole), (&[Cells(0, 0, 4)][..], true));
    // yebisu still has a selection, of a row that no frame has.
    rig.ui(|this, _, cx| {
        let selection = this.handoff.selection.as_mut();
        let selection = selection.unwrap_or_else(|| panic!("no selection"));
        (selection.anchor.1, selection.end.1) = (400, 400);
        cx.notify();
    });
    rig.frame();
    let events = rig.events();
    assert!(part(&events, "highlight").is_some(), "{events:?}");
    assert_eq!(place(part(&events, "highlight")), None, "{events:?}");
}

/// The host is at another pane, and the screen still shows nothing of it.
#[gpui::test]
fn the_layout_is_the_painted_one(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.tape = tap::Tape::start();
    rig.frame();
    let first = rig.events();
    assert_eq!(fact(&first, "layout.pane"), Some("w1:p1".into()));
    assert_eq!(fact(&first, "layout.input"), Some("w1:p1".into()));
    assert_eq!(fact(&first, "layout.tab"), Some("w1:t1".into()));
    assert_eq!(fact(&first, "layout.popup"), Some(Value::Null));
    let panes = fact(&first, "layout.panes").unwrap_or_default();
    let rect: Rect =
        serde_json::from_value(panes[0]["rect"].clone()).unwrap_or_else(|e| panic!("{e}"));
    let terminal = first.iter().find_map(|event| match event {
        Event::Geometry { terminal, .. } if !terminal.is_empty() => Some(*terminal),
        _ => None,
    });
    let terminal = terminal.unwrap_or_else(|| panic!("{first:?}"));
    assert!(terminal.holds(&rect, 1.0) && rect.w > 300.0, "{rect:?}");
    rig.ui(|this, _, cx| {
        let live = &mut this.terminal.live;
        let mut ahead = live
            .snapshot
            .as_deref()
            .cloned()
            .unwrap_or_else(|| panic!("no snapshot"));
        ahead.revision += 1;
        ahead.focused_pane_id = Some("w1:p2".into());
        live.snapshot = Some(Arc::new(ahead));
        cx.notify();
    });
    rig.frame();
    let events = rig.events();
    assert_eq!(fact(&events, "pane"), Some("w1:p2".into()), "its belief");
    assert_eq!(
        fact(&events, "layout.pane"),
        Some(Value::Null),
        "{events:?}"
    );
}

#[gpui::test]
fn a_surface_of_the_link_before_stays_that_links(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.tape = tap::Tape::start();
    rig.frame();
    let first = frames(&rig.events());
    let [(generation, false, _)] = first[..] else {
        panic!("one frame expected: {first:?}");
    };
    // yebisu takes the old picture for one of its new link.
    rig.ui(|this, _, cx| {
        this.terminal.link.generation += 1_000_000;
        cx.notify();
    });
    rig.frame();
    let events = rig.events();
    let linked = events
        .iter()
        .any(|event| matches!(event, Event::Link { generation: now, .. } if *now > generation));
    assert!(linked, "its belief: {events:?}");
    assert_eq!(frames(&events), [], "the same old picture");
    // The veil over the retained frame.
    rig.ui(|this, _, cx| {
        this.terminal.retain_frame(this.board.selection);
        this.terminal.live.surface = None;
        cx.notify();
    });
    rig.frame();
    assert_eq!(frames(&rig.events()), [(generation, true, vec![])]);
}

/// A copy of the shown surface, changed by `change`, is shown from now on.
fn repaint(rig: &mut Rig<'_>, change: impl FnOnce(&mut PaneSurfaceFrame)) -> Vec<Event> {
    rig.ui(|this, _, cx| {
        let live = &mut this.terminal.live;
        let mut surface = live
            .surface
            .as_deref()
            .cloned()
            .unwrap_or_else(|| panic!("no surface"));
        change(&mut surface);
        live.surface = Some(Arc::new(surface));
        cx.notify();
    });
    rig.frame();
    // What came within 33 ms of the last step is recorded by the poll.
    rig.cx
        .executor()
        .advance_clock(std::time::Duration::from_millis(34));
    std::thread::sleep(std::time::Duration::from_millis(40));
    with(|state| state.settle_history(tap::now()));
    rig.events()
}

fn write(surface: &mut PaneSurfaceFrame, row: usize, column: usize, text: &str) {
    let start = row * usize::from(surface.frame.width) + column;
    for (cell, letter) in surface.frame.cells[start..].iter_mut().zip(text.chars()) {
        cell.symbol = letter.to_string();
        cell.skip = false;
    }
}

#[gpui::test]
fn a_marker_line_is_readable_from_end_to_end_or_not_at_all(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    looks_for(vec!["TAB-TWO".into(), "TAB-SIX".into()]);
    let width = rig.view.read_with(rig.cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref();
        surface.map_or(0, |surface| usize::from(surface.frame.width))
    });
    let marks = |events: &[Event]| frames(events).pop().map(|(.., marks)| marks);
    let events = repaint(&mut rig, |surface| write(surface, 2, 4, "  TAB-TWO  "));
    assert_eq!(marks(&events), Some(vec!["TAB-TWO".into()]), "{events:?}");
    let cut = repaint(&mut rig, |surface| {
        write(surface, 2, 4, "  TAB-T O  ");
        // The other one runs into the edge and goes on in the next row.
        write(surface, 3, width - 4, "TAB-SIX");
    });
    assert_eq!(marks(&cut), Some(vec![]), "{cut:?}");
}

#[gpui::test]
fn the_history_moves_when_another_row_comes_first(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    let scrolled = |offset: u64, lines: u64| {
        move |surface: &mut PaneSurfaceFrame| {
            let (width, height) = (surface.frame.width, surface.frame.height);
            let all = SurfaceRect {
                x: 0,
                y: 0,
                width,
                height,
            };
            surface.panes = vec![PaneSurfacePane {
                pane_id: "w1:p1".into(),
                content_revision: 1,
                rect: all,
                inner_rect: all,
                scrollbar_rect: None,
                scroll: Some(PaneSurfaceScrollMetrics {
                    offset_from_bottom: offset,
                    max_offset_from_bottom: lines,
                    viewport_rows: u64::from(height),
                }),
                focused: true,
                mouse_reporting: false,
                sgr_pixel_mouse: false,
                alternate_screen_active: false,
                pixel_width: 0,
                pixel_height: 0,
            }];
        }
    };
    let tops = |events: Vec<Event>| -> Vec<f64> {
        let tops = events.into_iter().filter_map(|event| match event {
            Event::Scrolled {
                by: By::App,
                top,
                at,
                ..
            } => {
                assert_eq!((at.host.as_str(), at.pane.as_str()), ("h1", "w1:p1"));
                top
            }
            _ => None,
        });
        tops.collect()
    };
    assert_eq!(tops(repaint(&mut rig, scrolled(0, 100))), [100.0]);
    assert_eq!(tops(repaint(&mut rig, scrolled(7, 100))), [93.0]);
    // Two lines are printed while the picture stands still.
    assert_eq!(tops(repaint(&mut rig, scrolled(9, 102))), [0.0; 0]);
    assert_eq!(tops(repaint(&mut rig, scrolled(0, 102))), [102.0]);
}

/// A dialog's veil dims what lies under it, its panel hides it.
#[gpui::test]
fn what_a_panel_lies_over_is_covered(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.tape = tap::Tape::start();
    rig.frame();
    let before = rig.events();
    for name in ["caret", "status_line", "sidebar", "row:h1"] {
        let found = part(&before, name);
        assert!(
            place(found).is_some() && !is_covered(found),
            "{name}: {before:?}"
        );
    }
    rig.down("cmd-shift-p", false);
    rig.frame();
    let open = rig.events();
    let (panel, caret) = (place(part(&open, "palette")), terminals_caret(&open));
    let (panel, under) = panel
        .zip(place(caret))
        .unwrap_or_else(|| panic!("{open:?}"));
    assert!(panel.holds(&under, 0.0), "{panel:?} {under:?}");
    assert!(is_covered(caret), "{open:?}");
    assert!(part(&open, "status_line").is_none(), "it is as it was");
    for own in ["palette.field", "palette.footer", "palette.close"] {
        assert!(
            !is_covered(part(&open, own)) && part(&open, own).is_some(),
            "{own}"
        );
    }
    let rows = open.iter().filter(
        |event| matches!(event, Event::Drawn { part, .. } if part.starts_with("palette.row:")),
    );
    // The list is longer than the panel: what scrolled out has no size.
    let (seen, out): (Vec<_>, Vec<_>) =
        rows.partition(|row| place(Some(row)).is_some_and(|rect| !rect.is_empty()));
    assert!(
        seen.len() > 3 && !out.is_empty(),
        "{} {}",
        seen.len(),
        out.len()
    );
    rig.down("escape", false);
    rig.frame();
    let closed = rig.events();
    let caret = terminals_caret(&closed);
    assert!(caret.is_some() && !is_covered(caret), "{closed:?}");
    assert_eq!(place(part(&closed, "palette")), None);
}

#[gpui::test]
fn a_saved_hosts_parts_are_neither_named_nor_read(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, REAL);
    rig.view
        .update(rig.cx, |this, _| this.setup.hosts = vec![REAL.into(), h1()]);
    rig.tape = tap::Tape::start();
    rig.frame();
    rig.mark("secret", 0..6);
    rig.frame();
    rig.select_first_word();
    let events = rig.events();
    for name in ["composition", "caret", "highlight"] {
        assert!(part(&events, name).is_none(), "{name}: {events:?}");
    }
    let record = format!("{events:?}");
    for word in ["harbor", "secret"] {
        assert!(!record.contains(word), "{record}");
    }
    assert_eq!(said(part(&events, "status_line")), Some(WITHHELD));
    let rows = events.iter().filter_map(|event| match event {
        Event::Drawn { part, .. } if part.starts_with("row:") => Some(part.as_str()),
        _ => None,
    });
    assert_eq!(rows.collect::<Vec<_>>(), ["row:h1"], "{record}");
    assert_eq!(fact(&events, "layout.pane"), Some(WITHHELD.into()));
    let hosts = events.iter().filter_map(|event| match event {
        Event::Frame { host, .. } => Some(host.as_str()),
        _ => None,
    });
    assert_eq!(hosts.collect::<Vec<_>>(), ["saved"]);
}

fn touch(rig: &mut Rig<'_>, phase: Phase, at: gpui::Point<gpui::Pixels>) {
    rig.cx.simulate_event(TouchEvent {
        id: TouchId(7),
        phase,
        position: at,
        predicted_position: None,
        force: None,
    });
    rig.cx.run_until_parked();
}

#[gpui::test]
fn a_contact_names_the_cell_only_where_the_terminal_is_free(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    let cells = |rig: &mut Rig<'_>, at| {
        touch(rig, Phase::Started, at);
        touch(rig, Phase::Ended, at);
        let events = rig.acts().into_iter();
        let cells = events.filter_map(|event| match event {
            Event::Touch {
                phase: TouchPhase::Began,
                cell,
                on,
                ..
            } => Some((cell, on)),
            _ => None,
        });
        cells.collect::<Vec<_>>()
    };
    let (grid, cell) = rig.view.read_with(rig.cx, |this, _| {
        let geometry = &this.terminal.geometry;
        (geometry.grid, (geometry.cell_width, geometry.cell_height))
    });
    let at = grid.origin + point(px(cell.0 * 9.5), px(cell.1 * 12.5));
    let there = Cell {
        pane: "w1:p1".into(),
        row: 12,
        column: 9,
    };
    assert_eq!(cells(&mut rig, at), [(Some(there), None)]);
    assert_eq!(cells(&mut rig, point(px(30.), px(300.))), [(None, None)]);
    rig.ui(|this, _, cx| {
        this.shell.frame.overflow_open = true;
        cx.notify();
    });
    rig.frame();
    let menu = place(part(&rig.events(), "menu:overflow"));
    let menu = menu.unwrap_or_else(|| panic!("no menu"));
    let on_it = point(px(menu.x + menu.w / 2.0), px(menu.bottom() - 4.0));
    assert!(grid.contains(&on_it), "{menu:?} {grid:?}");
    assert_eq!(cells(&mut rig, on_it), [(None, None)]);
}

/// The card is the session's, so what it lies over is painted for all to see.
#[gpui::test]
fn the_sessions_card_covers_nothing(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.tape = tap::Tape::start();
    rig.frame();
    rig.events();
    let all = Bounds::new(point(px(0.), px(0.)), size(px(1200.), px(1000.)));
    rig.ui(|_, window, cx| {
        window.defer(cx, |_, _| ());
        cx.notify();
    });
    card(all);
    let at = point(px(600.), px(500.));
    touch(&mut rig, Phase::Started, at);
    touch(&mut rig, Phase::Ended, at);
    let events = rig.events();
    let on: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Event::Touch { on, cell, .. } => Some((*on, cell.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(on[0], (Some(Over::Card), None), "{events:?}");
    assert!(
        !events.iter().any(|event| is_covered(Some(event))),
        "{events:?}"
    );
    // Where the card lies over the middle, another place of the part tells.
    let rect = |x: f32, w: f32| Rect {
        x,
        y: 100.0,
        w,
        h: 40.0,
    };
    let (part, half) = (rect(0.0, 100.0), rect(0.0, 60.0));
    assert_eq!(parts::sample(&part, None), Some((50.0, 120.0)));
    let beside = parts::sample(&part, Some(&half));
    assert!(beside.is_some_and(|(x, y)| part.contains(x, y) && !half.contains(x, y)));
    assert_eq!(parts::sample(&part, Some(&part)), None);
}

/// UIKit's own views come from UIKit, without a frame of yebisu's.
#[gpui::test]
fn native_views_are_recorded_where_uikit_has_them(cx: &mut TestAppContext) {
    let rect = |y: f32, h: f32| Rect {
        x: 0.0,
        y,
        w: 1200.0,
        h,
    };
    let key = |on| NativeKey {
        title: None,
        id: "key-bar-ctrl".into(),
        on,
        place: Rect {
            w: 60.0,
            ..rect(640.0, 44.0)
        },
    };
    let sample = |keys: Option<Vec<NativeKey>>| Sample {
        key_row: keys.map(|keys| (rect(640.0, 48.0), keys)),
        ..Sample::default()
    };
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    let look = |rig: &mut Rig<'_>, sample: Sample| {
        pretend::uikit(Some(sample));
        let window = rig.cx.update(|window, _| window.window_handle());
        native::look(window, true);
        with(|state| state.settle_parts(tap::now()));
        rig.events()
    };
    let shown = look(&mut rig, sample(Some(vec![key(false)])));
    assert_eq!(place(part(&shown, "key_row")), Some(rect(640.0, 48.0)));
    let latched = look(&mut rig, sample(Some(vec![key(true)])));
    let Some(Event::Drawn { on, .. }) = part(&latched, "key_row:ctrl") else {
        panic!("{latched:?}");
    };
    assert_eq!((latched.len(), *on), (1, Some(true)), "{latched:?}");
    for fits in [true, false] {
        let titled = NativeKey {
            title: Some(("ctrl".into(), fits)),
            ..key(true)
        };
        let titled = look(&mut rig, sample(Some(vec![titled])));
        let Some(Event::Drawn { text, whole, .. }) = part(&titled, "key_row:ctrl") else {
            panic!("{titled:?}");
        };
        assert_eq!(
            (text.as_deref(), *whole),
            (Some("ctrl"), fits),
            "a word that was cut"
        );
    }
    let gone = look(&mut rig, sample(None));
    let gone: Vec<Event> = gone
        .into_iter()
        .filter(|event| matches!(event, Event::Drawn { .. }))
        .collect();
    assert_eq!(gone.len(), 2, "{gone:?}");
    assert_eq!(place(part(&gone, "key_row")), None);
    let searching = Sample {
        search: Some(NativeField {
            text: "sp".into(),
            marked: Some(("p".into(), 1)),
            selected: Some((2, 2)),
            place: rect(100.0, 36.0),
        }),
        ..Sample::default()
    };
    let field = look(&mut rig, searching);
    assert_eq!(said(part(&field, "search.field")), Some("sp"));
    pretend::uikit(None);
}

#[test]
fn a_part_of_a_saved_host_has_no_name() {
    let named = words::hosts_part;
    assert_eq!(
        named("row", &practice::address("h2"), "default\0s1"),
        "row:h2/s1"
    );
    assert_eq!(named("row", &h1(), ""), "row:h1");
    assert_eq!(named("row", REAL, "s1"), "");
    assert_eq!(json!(named("tab", &h1(), "w1:t2")), json!("tab:h1/w1:t2"));
}
