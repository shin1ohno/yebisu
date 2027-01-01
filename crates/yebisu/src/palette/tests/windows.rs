//! The palette in every window and with every keyboard of its device steps:
//! the height of the rows, a long reason, the selected row, the footer, the
//! close control, and the terminal behind it.
//!
//! What iPadOS does is only the input here: a window size, its insets, where
//! herdr-uikit says the keyboard is, and the app size. Each test goes through
//! the whole table before it fails, so the message names every item that is
//! wrong, each with its first window.
use super::{
    super::{
        controller::selections,
        model::{BrowseRow, browse},
    },
    watch::{Ledger, Wrong, ensure, list_viewport, selected_row_is_whole},
};
use crate::{
    actions::{availability_tests::rig::Rig, presentation::shortcut_labels},
    app::Smoke,
    shell::{
        key_band::bar::Placement,
        style::{metric, text},
    },
    text_scale::TextScale,
};
use gpui::{
    App, Bounds, Edges, EntityInputHandler, Pixels, ScrollDelta, ScrollEvent, TestAppContext,
    TextRun, WindowInsets, font, point, px, size,
};

/// The palette opens in a window with at least this height free (controller.rs).
const LOWEST: f32 = 252.;

/// The situations the steps name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Portrait,
    Landscape,
    Narrow,
    Docked,
    Floating,
    BothKeyboards,
    HardwareOnly,
}
use Group::*;

/// A window in points, without the keyboard that lies over it.
#[derive(Clone, Copy, Debug)]
struct Place {
    groups: &'static [Group],
    width: f32,
    height: f32,
    keyboard: f32,
    placement: Placement,
    /// The keyboard comes up with the palette. With it the window is too small
    /// for a terminal, and no palette opens over one that is not drawn.
    rises: bool,
}

const fn place(
    groups: &'static [Group],
    (width, height): (f32, f32),
    keyboard: f32,
    placement: Placement,
) -> Place {
    Place {
        groups,
        width,
        height,
        keyboard,
        placement,
        rises: false,
    }
}

const LARGE: (f32, f32) = (1032., 1376.);
const MINI: (f32, f32) = (744., 1133.);
const LARGE_WIDE: (f32, f32) = (1376., 1032.);
const MINI_WIDE: (f32, f32) = (1133., 744.);

const PLACES: [Place; 24] = [
    // herdr-uikit reports a split keyboard that was moved up without an inset.
    place(&[Portrait, Floating], LARGE, 0., Placement::Undocked),
    place(&[Portrait, Floating], MINI, 0., Placement::Undocked),
    place(&[Landscape], LARGE_WIDE, 0., Placement::Hidden),
    place(&[Landscape], MINI_WIDE, 0., Placement::Hidden),
    place(&[Portrait, Docked], LARGE, 456., Placement::Docked),
    place(&[Portrait, Docked], MINI, 340., Placement::Docked),
    place(&[Landscape, Docked], LARGE_WIDE, 420., Placement::Docked),
    place(&[Landscape, Docked], MINI_WIDE, 420., Placement::Docked),
    place(&[Narrow], (375., 1032.), 0., Placement::Hidden),
    place(&[Narrow], (375., 744.), 0., Placement::Hidden),
    place(&[Narrow], (340., 520.), 0., Placement::Hidden),
    place(&[Narrow], (375., 1032.), 420., Placement::Docked),
    // The lowest window in which the palette stays open.
    Place {
        rises: true,
        ..place(&[Narrow], (340., LOWEST + 420.), 420., Placement::Docked)
    },
    // A floating keyboard with the key row's inset, and a split one that is
    // near the bottom edge with its own.
    place(&[Floating], LARGE, 48., Placement::Floating),
    place(&[Floating], LARGE, 347., Placement::Undocked),
    place(&[Floating], MINI, 48., Placement::Floating),
    place(&[Floating], MINI, 347., Placement::Undocked),
    place(&[BothKeyboards], LARGE, 456., Placement::Docked),
    place(&[BothKeyboards], LARGE_WIDE, 420., Placement::Docked),
    place(&[BothKeyboards], MINI_WIDE, 420., Placement::Docked),
    place(&[HardwareOnly], LARGE, 0., Placement::Hidden),
    place(&[HardwareOnly], MINI, 55., Placement::Docked),
    place(&[HardwareOnly], LARGE_WIDE, 55., Placement::Docked),
    place(&[HardwareOnly], MINI_WIDE, 0., Placement::Hidden),
];

impl Place {
    fn hardware(&self) -> bool {
        self.groups.contains(&BothKeyboards) || self.groups.contains(&HardwareOnly)
    }

    /// The safe area's top and bottom: a Stage Manager window has none.
    fn safe(&self) -> (f32, f32) {
        if self.groups.contains(&Narrow) {
            (0., 0.)
        } else {
            (24., 20.)
        }
    }

    /// Shows this window at the app size `percent`, and returns the scale in
    /// force: what the app asks for in one frame, UIKit puts in force in the
    /// next, and a window too small for the size gets less.
    fn show(&self, rig: &mut Rig, percent: u64) -> f32 {
        rig.view.update(rig.cx, |this, _| {
            this.text_scale.chosen =
                TextScale::from_percent(percent).unwrap_or_else(|| panic!("no app size {percent}"));
            this.shell.fit.hardware_keyboard_attached = self.hardware();
        });
        loop {
            let asked = |this: &Smoke, _: &App| this.text_scale.requested.unwrap_or(1.);
            let shown = rig.view.read_with(rig.cx, asked);
            self.keyboard_at(rig, shown, !self.rises);
            rig.cx
                .simulate_resize(size(px(self.width / shown), px(self.height / shown)));
            rig.draw();
            if rig.view.read_with(rig.cx, asked) == shown {
                return shown;
            }
        }
    }

    /// What UIKit reports about this window and its keyboard at `scale`.
    fn keyboard_at(&self, rig: &mut Rig, scale: f32, up: bool) {
        let (top, bottom) = self.safe();
        let keyboard = if up { self.keyboard } else { 0. };
        rig.view.update(rig.cx, |this, _| {
            this.text_scale.platform = scale;
            this.shell.fit.keyboard_placement = if up {
                self.placement
            } else {
                Placement::Hidden
            };
            this.shell.fit.insets = Some(WindowInsets {
                safe_area: Edges {
                    top: px(top / scale),
                    bottom: px(bottom / scale),
                    ..Edges::default()
                },
                ime: Edges {
                    bottom: px(keyboard / scale),
                    ..Edges::default()
                },
                ..WindowInsets::default()
            });
        });
    }

    /// Whether the palette opens here at `scale`.
    fn holds_palette(&self, scale: f32) -> bool {
        let (top, bottom) = self.safe();
        (self.height - top - bottom.max(self.keyboard)) / scale >= LOWEST
    }

    /// Where the keyboard begins, or the window ends.
    fn floor(&self, scale: f32) -> Pixels {
        px((self.height - self.keyboard) / scale)
    }
}

type Items = fn(Group) -> Option<&'static str>;

/// Opens the palette in every window of the table that has one of `items`, and
/// lets `check` look at it: on Herdr 1 at 100 % app size, and on Herdr 2, whose
/// reasons are longer, at 200 %, or at 100 % where the palette would not fit.
fn in_every_window(
    cx: &mut TestAppContext,
    items: Items,
    mut check: impl FnMut(&mut Rig, &Place, f32) -> Result<(), String>,
) {
    let mut wrong = Wrong::default();
    for herdr2 in [false, true] {
        let mut rig = Rig::on(cx, herdr2);
        for place in PLACES {
            let named: Vec<_> = place.groups.iter().copied().filter_map(items).collect();
            if named.is_empty() {
                continue;
            }
            let mut scale = place.show(&mut rig, if herdr2 { 200 } else { 100 });
            if !place.holds_palette(scale) {
                scale = place.show(&mut rig, 100);
            }
            settle(&mut rig);
            let case = format!("Herdr 2: {herdr2}, {place:?}, {scale} points a pixel");
            rig.open_palette(&format!("{named:?}: {case}"));
            if place.rises {
                place.keyboard_at(&mut rig, scale, true);
                rig.draw();
                rig.assert_palette(true, &format!("{named:?}: {case}"));
            }
            let found = check(&mut rig, &place, scale);
            wrong.note(&named, &case, found);
            if rig.painted("action-palette").is_some() {
                rig.close_palette();
            }
        }
    }
    wrong.end();
}

/// Gives the palette's field `query` in place of what it holds, at once.
fn ask(rig: &mut Rig, query: &str) {
    rig.cx.update(|window, cx| {
        let this = rig.view.read(cx);
        let session = this.actions.palette.session.as_ref();
        let field = session.map(|session| session.field.clone());
        let field = field.unwrap_or_else(|| panic!("the palette is closed"));
        field.update(cx, |field, cx| {
            let all = 0..field.input.text.encode_utf16().count();
            field.replace_text_in_range(Some(all), query, window, cx);
        });
    });
    rig.draw();
}

/// Whether `inner` lies inside `outer`, but for rounding.
fn inside(inner: Bounds<Pixels>, outer: Bounds<Pixels>) -> bool {
    let slack = px(0.1);
    inner.left() >= outer.left() - slack
        && inner.right() <= outer.right() + slack
        && inner.top() >= outer.top() - slack
        && inner.bottom() <= outer.bottom() + slack
}

fn painted(rig: &mut Rig, selector: &str) -> Result<Bounds<Pixels>, String> {
    rig.painted(selector)
        .filter(|at| at.size.width > px(0.) && at.size.height > px(0.))
        .ok_or_else(|| format!("{selector} is not painted"))
}

/// The selectors of the rows that the open palette lists, in order.
fn rows(rig: &mut Rig) -> Vec<String> {
    rig.view.read_with(rig.cx, |this, cx| {
        let session = this.actions.palette.session.as_ref();
        let query = session.and_then(|session| session.field.read(cx).query());
        let count = browse(&this.palette_catalog())
            .into_iter()
            .find_map(|(_, row)| match row {
                BrowseRow::MissingTabs { count, .. } => Some(count),
                BrowseRow::Command(_) => None,
            });
        let listed = this.palette_listed(query).into_iter();
        listed
            .map(|name| match count.filter(|_| name == "missing_tabs") {
                Some(count) => format!("palette-missing-tabs-Only {count} tabs here"),
                None => format!("palette-row-{name}"),
            })
            .collect()
    })
}

fn rows_are_tall_enough(rig: &mut Rig, query: &str, least: usize) -> Result<(), String> {
    let rows = rows(rig);
    ensure(rows.len() >= least, || format!("{query:?} lists {rows:?}"))?;
    let mut above = None::<Pixels>;
    for name in rows {
        let row = painted(rig, &name)?;
        ensure(row.size.height >= px(44.), || {
            format!("{query:?}: {name} is {} high", row.size.height)
        })?;
        ensure(
            above.is_none_or(|above| row.top() >= above - px(0.1)),
            || format!("{query:?}: {name} at {row:?} lies over the row before"),
        )?;
        above = Some(row.bottom());
    }
    Ok(())
}

#[gpui::test]
fn every_row_is_44_points_in_every_window(cx: &mut TestAppContext) {
    let items: Items = |group| {
        Some(match group {
            Portrait => "pal/7.4",
            Landscape => "pal/7.10",
            Narrow => "pal/7.16",
            Docked => "pal/7.22",
            Floating => "pal/7.28",
            BothKeyboards => "pal/7.34",
            HardwareOnly => "pal/7.40",
        })
    };
    in_every_window(cx, items, |rig, _, _| {
        rows_are_tall_enough(rig, "", 25)?;
        ensure(
            rows(rig).iter().any(|row| row.contains("missing-tabs")),
            || "no row stands for the missing tabs".into(),
        )?;
        for (query, least) in [("tab", 12), ("pane", 6)] {
            ask(rig, query);
            rows_are_tall_enough(rig, query, least)?;
        }
        Ok(())
    });
}

/// A finger pans the list by `by`; more than 0 towards its end.
fn pan(rig: &mut Rig, by: Pixels) {
    let list = list_viewport(rig);
    rig.cx.simulate_event(ScrollEvent {
        position: list.center(),
        delta: ScrollDelta::Pixels(point(px(0.), -by)),
        ..Default::default()
    });
    rig.draw();
}

fn selection_stays_whole(rig: &mut Rig, place: &Place, scale: f32) -> Result<(), String> {
    let floor = place.floor(scale);
    let whole = |rig: &mut Rig, step: String| {
        let row = selected_row_is_whole(rig).map_err(|problem| format!("{step}: {problem}"))?;
        let panel = painted(rig, "action-palette")?;
        ensure(row.bottom() <= floor && inside(row, panel), || {
            format!("{step}: {row:?} leaves the panel {panel:?} above {floor}")
        })
    };
    let count = rows(rig).len();
    whole(rig, "opened".into())?;
    // Down through every row and past the end; Up past the start and on until
    // the list had to scroll back. At the larger size only across both ends.
    let edge = (list_viewport(rig).size.height / px(metric::TOUCH)) as usize + 4;
    let walk = if scale == 1. || place.groups.contains(&Narrow) {
        [("down", count + 1), ("up", edge)]
    } else {
        [("up", edge), ("down", edge)]
    };
    for (key, steps) in walk {
        for step in 1..=steps {
            rig.key_down(key, false);
            whole(rig, format!("{key} {step} of {count}"))?;
        }
    }
    let moved = rig.view.read_with(rig.cx, |this, _| {
        let session = this.actions.palette.session.as_ref();
        session.map_or(px(0.), |session| session.scroll.max_offset().y)
    });
    ensure(moved > px(0.), || "every row fits, nothing scrolls".into())?;
    if place.hardware() {
        return Ok(());
    }
    // Without a hardware keyboard only a query moves the selection. `e` keeps
    // more rows than fit, so the list does not return to its top by itself.
    pan(rig, px(9999.));
    ensure(selected_row_is_whole(rig).is_err(), || {
        "the pan leaves the selected row in sight".into()
    })?;
    rig.cx.simulate_input("e");
    rig.draw();
    whole(rig, "`e` typed at the end of the list".into())?;
    pan(rig, px(9999.));
    ensure(selected_row_is_whole(rig).is_err(), || {
        "the pan leaves the first result in sight".into()
    })?;
    rig.press_keys("backspace");
    whole(rig, "`e` deleted at the end of the results".into())
}

#[gpui::test]
fn the_selected_row_is_whole_inside_the_list_in_every_window(cx: &mut TestAppContext) {
    let items: Items = |group| match group {
        Portrait => Some("pal/7.6"),
        Landscape => Some("pal/7.12"),
        Narrow => None,
        Docked => Some("pal/7.24"),
        Floating => Some("pal/7.30"),
        BothKeyboards => Some("pal/7.36"),
        HardwareOnly => Some("pal/7.42"),
    };
    in_every_window(cx, items, selection_stays_whole);
}

#[gpui::test]
fn the_selected_row_is_whole_in_a_narrow_window(cx: &mut TestAppContext) {
    in_every_window(
        cx,
        |group| (group == Narrow).then_some("pal/7.18"),
        selection_stays_whole,
    );
}

/// Down once per row, from the first to the last.
fn down_through_the_list(rig: &mut Rig) -> Result<(), String> {
    let list = |rig: &mut Rig| {
        rig.view.read_with(rig.cx, |this, _| {
            let session = this.actions.palette.session.as_ref();
            let session = session.unwrap_or_else(|| panic!("the palette is closed"));
            let scroll = &session.scroll;
            (session.selected, scroll.offset().y, scroll.max_offset().y)
        })
    };
    ensure(list(rig).2 > px(0.), || "every row fits".into())?;
    let rows = rig
        .view
        .read_with(rig.cx, |this, _| selections(&this.palette_catalog(), ""));
    for (step, row) in rows.iter().enumerate() {
        if step > 0 {
            rig.press_keys("down");
        }
        let selected = list(rig).0;
        ensure(selected == Some(*row), || {
            format!("press {step} selects {selected:?}, not {row:?}")
        })?;
        selected_row_is_whole(rig)
            .map_err(|problem| format!("press {step}, {row:?}: {problem}"))?;
    }
    ensure(list(rig).1 < px(0.), || "the list stood still".into())
}

#[gpui::test]
fn down_keeps_the_selected_row_inside_the_list(cx: &mut TestAppContext) {
    let mut wrong = Wrong::default();
    for (item, herdr2, prefix) in [
        ("pal/3.3", false, false),
        ("pal/3.8", false, true),
        ("pal/3.13", true, false),
        ("pal/3.18", true, true),
    ] {
        let case = format!("Herdr 2: {herdr2}, style Herdr prefix: {prefix}");
        let mut rig = Rig::on(cx, herdr2);
        rig.view
            .update(rig.cx, |this, _| this.actions.herdr_prefix = prefix);
        let mut host = Ledger::default();
        host.until(&mut rig, "before");
        rig.open_palette(&format!("{item}: {case}"));
        wrong.note(&[item], &case, down_through_the_list(&mut rig));
        rig.close_palette();
        rig.ready();
        let (got, _) = host.until(&mut rig, "after");
        let silent = ensure(got.is_empty(), || format!("the host got {got:?}"));
        wrong.note(&[item], &case, silent);
    }
    wrong.end();
}

/// `reason` is drawn in `row` as many lines high as its text needs there, and
/// clear of the keys. Returns the height of one line.
fn reason_is_whole(
    rig: &mut Rig,
    text: &str,
    row: Bounds<Pixels>,
    reason: Bounds<Pixels>,
    keys: Bounds<Pixels>,
) -> Result<Pixels, String> {
    let core = rig
        .view
        .read_with(rig.cx, |this, _| this.terminal.core_mode);
    let host = if core { 2 } else { 1 };
    // The name of the host is one line of the same text.
    let line = painted(rig, &format!("palette-host-Herdr {host}"))?
        .size
        .height;
    let full = rig.cx.update(|window, _| {
        let run = TextRun {
            len: text.len(),
            font: font(".SystemUIFont"),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let text = gpui::SharedString::from(text.to_owned());
        let system = window.text_system();
        system.shape_line(text, px(text::BASE), &[run], None).width
    });
    let padding = Bounds::new(
        row.origin + point(px(16.), px(8.)),
        row.size - size(px(32.), px(16.)),
    );
    ensure(inside(reason, padding), || {
        format!("{text:?} at {reason:?} runs out of its row {row:?}")
    })?;
    ensure(reason.right() <= keys.left(), || {
        format!("{text:?} at {reason:?} runs into the keys at {keys:?}")
    })?;
    let lines = (full / reason.size.width).ceil().max(1.);
    ensure(reason.size.height >= line * lines - px(0.1), || {
        format!("{text:?} needs {lines} lines of {line}: {reason:?}")
    })?;
    Ok(line)
}

/// Every reason that the open palette draws is whole in its row, and a finger
/// brings its last line into the list: today's, the longest included, and one
/// of 160 characters, as today's fit on one line in the wide windows.
fn reasons_can_be_read(rig: &mut Rig, place: &Place, scale: f32) -> Result<(), String> {
    let text = "The host refuses this command and says why at length. ".repeat(3);
    let text: String = text.trim_end().chars().take(160).collect();
    rig.view.update(rig.cx, |this, _| {
        this.actions.palette.long_reason = Some(("resize_mode", text));
    });
    rig.draw();
    let mut off: Vec<_> = rig.view.read_with(rig.cx, |this, _| {
        let listed = this.palette_listed(Some(""));
        let rows = this.palette_catalog().into_iter();
        rows.filter(|row| listed.contains(&row.info.name))
            .filter_map(|row| {
                let keys = shortcut_labels(&this.terminal, &this.actions, &row).join(" / ");
                let keys = if keys.is_empty() { "—".into() } else { keys };
                Some((row.info.name, keys, row.reason.clone()?))
            })
            .collect()
    });
    // One row of each reason.
    off.sort_by(|a, b| a.2.cmp(&b.2));
    off.dedup_by(|a, b| a.2 == b.2);
    let longest = off.iter().map(|(.., text)| text.len()).max();
    ensure(off.len() >= 3 && longest == Some(160), || {
        format!("only {off:?} cannot run")
    })?;
    for (name, keys, text) in off {
        let reason = format!("palette-reason-{name}");
        let list = list_viewport(rig);
        // The end of the reason to the end of the list, as far as it goes.
        let by = painted(rig, &reason)?.bottom() - list.bottom();
        pan(rig, by);
        let at = painted(rig, &reason)?;
        let row = painted(rig, &format!("palette-row-{name}"))?;
        let keys = painted(rig, &format!("palette-keycap-{name}-{keys}"))?;
        let line = reason_is_whole(rig, &text, row, at, keys)
            .map_err(|problem| format!("{name}: {problem}"))?;
        ensure(
            at.bottom() <= list.bottom() + px(0.1)
                && at.bottom() - line >= list.top() - px(0.1)
                && list.bottom() <= place.floor(scale),
            || format!("{name}: the last line of {at:?} is not inside {list:?}"),
        )?;
    }
    Ok(())
}

#[gpui::test]
fn a_long_reason_ends_inside_its_row_in_every_window(cx: &mut TestAppContext) {
    let items: Items = |group| {
        Some(match group {
            Portrait => "pal/7.5",
            Landscape => "pal/7.11",
            Narrow => "pal/7.17",
            Docked => "pal/7.23",
            Floating => "pal/7.29",
            BothKeyboards => "pal/7.35",
            HardwareOnly => "pal/7.41",
        })
    };
    in_every_window(cx, items, reasons_can_be_read);
}

/// Both lines of the footer, and every text in them, lie whole inside the
/// panel, below the list and above the keyboard. `spare`: so much of the
/// link's tap area, which is empty below its text, may need a scroll.
fn footer_is_whole(rig: &mut Rig, place: &Place, scale: f32, spare: Pixels) -> Result<(), String> {
    let floor = place.floor(scale);
    let panel = painted(rig, "action-palette")?;
    let (width, settings) = rig.cx.update(|window, cx| {
        let this = rig.view.read(cx);
        let mut texts = vec![this.shortcuts_settings_line()];
        if this.actions.herdr_prefix {
            let server = this.actions.use_server_keybindings;
            let notice = this
                .actions
                .host_keys
                .shortcut_notice(&this.terminal, server);
            texts.extend(notice.map(str::to_owned));
        }
        (window.viewport_size().width, texts)
    });
    ensure(
        inside(panel, Bounds::new(Default::default(), size(width, floor))),
        || format!("the panel {panel:?} leaves the window above {floor}"),
    )?;
    let counts = rig.view.read_with(rig.cx, |this, _| {
        let (ready, all) = super::super::model::counts(&this.palette_catalog());
        let kind = if this.terminal.core_mode { 2 } else { 1 };
        format!("palette-counts-{ready} / {all} commands available on Herdr {kind}")
    });
    let notice = "palette-notice-↑ ↓ move · Return runs · Esc closes";
    let keys = [notice, &counts, "palette-touch-hint"].map(str::to_owned);
    let mut link: Vec<_> = settings
        .iter()
        .map(|text| format!("palette-footer-{text}"))
        .collect();
    link.push("palette-settings".into());
    let mut above = list_viewport(rig).bottom();
    for (line, parts) in [
        ("palette-footer-keys", keys.as_slice()),
        ("palette-footer-settings", &link),
    ] {
        let at = painted(rig, line)?;
        let end = Bounds::new(panel.origin, panel.size + size(px(0.), spare));
        ensure(inside(at, end), || {
            format!("{line} {at:?} is cut off by the panel {panel:?}")
        })?;
        ensure(at.top() >= above - px(0.1), || {
            format!("{line} {at:?} is covered: what is above it ends at {above}")
        })?;
        above = at.bottom();
        for part in parts {
            let text = painted(rig, part)?;
            ensure(inside(text, at), || {
                format!("{part} {text:?} runs out of {line} {at:?}")
            })?;
        }
    }
    Ok(())
}

#[gpui::test]
fn footer_and_close_are_whole_and_work_in_both_orientations(cx: &mut TestAppContext) {
    let footer: Items = |group| match group {
        Portrait => Some("pal/7.2"),
        Landscape => Some("pal/7.8"),
        _ => None,
    };
    in_every_window(cx, footer, |rig, place, scale| {
        footer_is_whole(rig, place, scale, px(0.))?;
        // The other style's line is the longest: it also says which keys hold.
        let prefix = |rig: &mut Rig, on: bool| {
            rig.view
                .update(rig.cx, |this, _| this.actions.herdr_prefix = on);
            rig.draw();
        };
        prefix(rig, true);
        let spare = px(if scale > 1. { metric::TOUCH - 24. } else { 0. });
        let other = footer_is_whole(rig, place, scale, spare);
        prefix(rig, false);
        other.map_err(|problem| format!("style Herdr prefix: {problem}"))?;
        rig.click_on("palette-settings");
        let opened = rig.view.read_with(rig.cx, |this, _| this.settings_modal);
        rig.press_keys("escape");
        ensure(opened, || "a tap on its link opens no Settings".into())
    });
    let close: Items = |group| match group {
        Portrait => Some("pal/7.3"),
        Landscape => Some("pal/7.9"),
        _ => None,
    };
    in_every_window(cx, close, |rig, place, scale| {
        let at = painted(rig, "palette-close")?;
        let panel = painted(rig, "action-palette")?;
        ensure(
            at.size.width >= px(44.) && at.size.height >= px(44.) && inside(at, panel),
            || format!("the close control is {at:?} in {panel:?}"),
        )?;
        ensure(at.bottom() <= place.floor(scale), || {
            format!("the close control {at:?} is under the keyboard")
        })?;
        rig.click(at.center());
        let open = rig.painted("action-palette").is_some();
        let (session, focused) = rig.cx.update(|window, cx| {
            let this = rig.view.read(cx);
            (
                this.actions.palette.is_open(),
                this.terminal_focus.is_focused(window),
            )
        });
        rig.uikit_retires();
        ensure(!open && !session && focused, || {
            format!("after the tap: panel {open}, session {session}, terminal focus {focused}")
        })
    });
}

/// Where the terminal is drawn and how many cells it asked the host for.
#[derive(Debug, PartialEq)]
struct Terminal {
    at: Bounds<Pixels>,
    cells: Option<(u16, u16)>,
    pager: bool,
}

fn terminal(rig: &mut Rig) -> Terminal {
    Terminal {
        at: painted(rig, "terminal-input").unwrap_or_default(),
        cells: rig.view.read_with(rig.cx, |this, _| {
            let asked = this.terminal.size.map(|asked| asked.surface_size);
            asked.map(|cells| (cells.cols, cells.rows))
        }),
        pager: rig.painted("shell-pane-pager").is_some(),
    }
}

/// The host has drawn the size it was asked for, and the terminal takes input.
fn settled(this: &mut Smoke) -> bool {
    this.refresh_terminal_input();
    let drawn = this.terminal.live.surface.as_ref();
    let drawn = drawn.map(|surface| (surface.frame.width, surface.frame.height));
    let asked = this.terminal.size.map(|asked| asked.surface_size);
    drawn.is_some()
        && drawn == asked.map(|cells| (cells.cols, cells.rows))
        && this.terminal.navigating.is_none()
        && this.terminal.input.ready
}

fn settle(rig: &mut Rig) {
    rig.uikit_retires();
    loop {
        rig.pump("the host draws the size it was asked for", settled);
        // The frame that this drew can have asked for another size.
        if rig.view.update(rig.cx, |this, _| settled(this)) {
            return;
        }
    }
}

fn the_terminal_stays(rig: &mut Rig, case: &str) -> Result<(), String> {
    let mut host = Ledger::default();
    host.until(rig, "1");
    let before = terminal(rig);
    ensure(
        before.at.size.height > px(0.) && before.cells.is_some(),
        || format!("no terminal is drawn: {before:?}"),
    )?;
    let same = |rig: &mut Rig, step: &str| {
        let now = terminal(rig);
        ensure(now == before, || {
            format!("{step}: {now:?}, it was {before:?}")
        })
    };
    rig.open_palette(case);
    same(rig, "opened")?;
    rig.cx.simulate_input("tab");
    for frame in ["typed", "one frame later", "two frames later"] {
        rig.draw();
        same(rig, frame)?;
    }
    rig.click_on("palette-close");
    same(rig, "closed")?;
    rig.uikit_retires();
    for frame in ["retired", "a frame after"] {
        rig.draw();
        same(rig, frame)?;
    }
    let (typed, requests) = host.until(rig, "2");
    ensure(typed.is_empty() && requests.is_empty(), || {
        format!("the host received {typed:?} and {requests:?}")
    })
}

#[gpui::test]
fn the_palette_never_moves_the_terminal_under_a_keyboard(cx: &mut TestAppContext) {
    let items: Items = |group| match group {
        Docked => Some("pal/7.43"),
        Floating => Some("pal/7.44"),
        BothKeyboards => Some("pal/7.45"),
        HardwareOnly => Some("pal/7.46"),
        _ => None,
    };
    let mut wrong = Wrong::default();
    for (herdr2, panes) in [(false, 1), (false, 2), (true, 1), (true, 2)] {
        let mut rig = Rig::on(cx, herdr2);
        let rig = &mut rig;
        // The first tab of Herdr 1 has two panes and a new one has one.
        match (herdr2, panes) {
            (false, 1) => rig.press_shortcut("new_tab"),
            (true, 2) => rig.press_shortcut("split_right"),
            _ => {}
        }
        rig.pump("the panes of the tab", |this| {
            crate::board::snapshot(&this.terminal.live).is_some_and(|shown| {
                let panes_here = shown.panes.iter();
                let tab = shown.focused_tab_id.as_ref();
                panes_here.filter(|pane| Some(&pane.tab_id) == tab).count() == panes
            })
        });
        let mut pagers = 0;
        for place in PLACES {
            let named: Vec<_> = place.groups.iter().copied().filter_map(items).collect();
            if named.is_empty() {
                continue;
            }
            place.show(rig, 100);
            settle(rig);
            pagers += usize::from(terminal(rig).pager);
            let case = format!("Herdr 2: {herdr2}, {panes} panes, {place:?}");
            let found = the_terminal_stays(rig, &format!("{named:?}: {case}"));
            wrong.note(&named, &case, found);
            if rig.painted("action-palette").is_some() {
                rig.close_palette();
            }
        }
        // The band above a docked keyboard is a part of the frame.
        assert_eq!(pagers > 0, panes == 2, "the pager, Herdr 2: {herdr2}");
    }
    wrong.end();
}
