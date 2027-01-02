//! The drawn tab strip over several frames: it stays where it is while
//! nothing changed, a tab keeps its place when the selection or a status
//! changes, and the selected tab is on screen unless the user moved away.
use super::{super::Smoke, swipe};
use crate::{
    core::{
        Command as CoreCommand, Session,
        herdr_doc_sync::{DocPlan, DocSource},
    },
    shell::search::tests::terminal,
};
use gpui::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, point, px, size};
use sheprd_client::protocol::{AgentStatus, ClientShellSnapshot};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not painted"))
}

/// Changes the drawn Herdr 1 snapshot and draws again.
fn change(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    change: impl FnOnce(&mut ClientShellSnapshot),
) {
    view.update(cx, |this, cx| {
        let snapshot = this
            .terminal
            .live
            .snapshot
            .as_mut()
            .unwrap_or_else(|| panic!("snapshot"));
        change(Arc::make_mut(snapshot));
        cx.notify();
    });
    cx.run_until_parked();
}

/// The focused space holds `count` tabs, `active` focused.
fn tabs(view: &Entity<Smoke>, cx: &mut VisualTestContext, count: usize, active: usize) {
    change(view, cx, |snapshot| {
        let first = snapshot.tabs[0].clone();
        snapshot.tabs = (0..count)
            .map(|n| {
                let mut tab = first.clone();
                tab.tab_id = format!("tab-{n}");
                tab.number = n + 1;
                tab.focused = n == active;
                tab
            })
            .collect();
    });
}

fn focus(view: &Entity<Smoke>, cx: &mut VisualTestContext, active: usize) {
    change(view, cx, |snapshot| {
        for (n, tab) in snapshot.tabs.iter_mut().enumerate() {
            tab.focused = n == active;
        }
    });
}

fn rename(view: &Entity<Smoke>, cx: &mut VisualTestContext, tab: usize, label: &str) {
    change(view, cx, |snapshot| {
        snapshot.tabs[tab].custom_label = true;
        snapshot.tabs[tab].label = label.into();
    });
}

fn inside(tab: Bounds<Pixels>, strip: Bounds<Pixels>) -> bool {
    let slack = px(0.5);
    tab.left() >= strip.left() - slack && tab.right() <= strip.right() + slack
}

/// Forty tabs in a narrow window: the row takes one layout and keeps it.
#[gpui::test]
fn issue_2144_a_crowded_tab_row_keeps_one_layout(cx: &mut TestAppContext) {
    let host = crate::core_mock::Host::default();
    let live = (1..=40).map(|n| format!("t{n}")).collect::<Vec<_>>();
    host.set_live(&live.iter().map(String::as_str).collect::<Vec<_>>());
    let doc_tabs = live
        .iter()
        .enumerate()
        .map(|(n, terminal)| {
            let id = format!("tb{n}");
            serde_json::json!({"id": id, "name": format!("job {n}"), "root": {
            "id": id, "type": "row", "children": [
                {"id": format!("p{n}"), "type": "block", "content": {"terminal": terminal}}
            ]}})
        })
        .collect::<Vec<_>>();
    host.doc().set_silent(serde_json::json!({"spaces": [
        {"id": "sp1", "name": "Build", "folder": "", "tabs": doc_tabs}]}));
    let (backend, _receipts) = host
        .recorded(false)
        .unwrap_or_else(|error| panic!("mock core: {error}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(550.), px(1000.)));
    view.update(cx, |this, _| {
        this.select_host("strip-2144");
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        this.terminal.open = true;
        this.terminal.core = Some(
            Session::start_doc(
                "strip-2144".into(),
                generation,
                this.terminal.link.inbox.clone(),
                move || Ok(backend),
                None,
                crate::shell::single_pane::Mailbox::detached(),
                DocPlan {
                    source: DocSource::Core,
                    period: Duration::from_secs(60),
                },
            )
            .unwrap_or_else(|error| panic!("start: {error}")),
        );
    });
    let wait = |cx: &mut VisualTestContext, what: &str, done: &dyn Fn(&Smoke) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            done(this)
        }) {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    wait(cx, "forty tabs", &|this| this.core_tabs().len() == 40);
    view.update(cx, |this, _| {
        this.try_core_command(CoreCommand::SelectTab("tb20".into()))
            .unwrap_or_else(|error| panic!("select: {error}"));
    });
    wait(cx, "tab 20 selected", &|this| {
        this.core_tabs()
            .iter()
            .any(|tab| tab.id == "tb20" && tab.active)
    });
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let measure = |cx: &mut VisualTestContext| {
        [
            "shell-tab-strip",
            "shell-new-tab",
            "shell-tab-pinned",
            "shell-tab-20",
        ]
        .map(|selector| bounds(cx, selector))
    };
    let first = measure(cx);
    assert!(first[0].size.width >= px(44.), "strip {:?}", first[0]);
    assert!(inside(first[3], first[0]), "the active tab is on screen");
    for frame in 1..6 {
        cx.executor().advance_clock(Duration::from_millis(500));
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(measure(cx), first, "frame {frame}");
    }
    view.update(cx, |this, _| {
        this.terminal.core.take();
    });
}

/// A sideways swipe at either end stays where the finger left it: a title
/// or a status that changes afterwards does not pull the strip back.
#[gpui::test]
fn issue_2113_a_swipe_at_either_end_is_not_pulled_back(cx: &mut TestAppContext) {
    for (active, x) in [(0, -80.), (30, 80.)] {
        let (view, _receipts, cx) = terminal(cx);
        tabs(&view, cx, 31, active);
        if active != 0 {
            // The far end, wherever the strip started.
            let at = bounds(cx, "shell-tab-strip").center();
            swipe(cx, at, -20_000., 0.);
        }
        let strip = bounds(cx, "shell-tab-strip");
        let selected = if active == 0 {
            "shell-tab-0"
        } else {
            "shell-tab-30"
        };
        assert!(
            inside(bounds(cx, selected), strip),
            "tab {active} starts in view"
        );
        let before = bounds(cx, "shell-tab-0").left();
        swipe(cx, strip.center(), x, 6.);
        let moved = bounds(cx, "shell-tab-0").left();
        assert_ne!(moved, before, "tab {active}: the swipe moves the strip");
        for (label, status) in [
            ("a longer title now", AgentStatus::Blocked),
            ("short", AgentStatus::Working),
        ] {
            rename(&view, cx, 0, label);
            change(&view, cx, |snapshot| {
                snapshot.tabs[0].agent_status = status;
            });
            assert_eq!(
                bounds(cx, "shell-tab-0").left(),
                moved,
                "tab {active}: {label}"
            );
        }
        view.read_with(cx, |this, _| {
            let tabs = this.row_tabs();
            assert_eq!(tabs.iter().position(|tab| tab.2), Some(active));
            assert!(this.terminal.navigating.is_none(), "no tab focus request");
        });
    }
}

/// Selecting a tab, or a status that changes, moves no tab and no button.
#[gpui::test]
fn issue_1872_tabs_keep_their_places_when_selection_or_status_changes(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    view.read_with(cx, |this, _| {
        assert!(!this.chrome_state().sidebar_hidden, "the sidebar is shown");
    });
    tabs(&view, cx, 3, 0);
    for (n, label) in ["build", "deploy", "logs"].into_iter().enumerate() {
        rename(&view, cx, n, label);
    }
    let edges = |cx: &mut VisualTestContext| {
        ["shell-tab-0", "shell-tab-1", "shell-tab-2", "shell-new-tab"].map(|selector| {
            let bounds = bounds(cx, selector);
            (bounds.left(), bounds.right())
        })
    };
    let first = edges(cx);
    assert!(cx.debug_bounds("shell-selected-tab-status-dot").is_some());
    focus(&view, cx, 1);
    assert_eq!(edges(cx), first, "tab 1 selected");
    for status in [AgentStatus::Working, AgentStatus::Blocked] {
        change(&view, cx, |snapshot| {
            snapshot.tabs[1].agent_status = status;
        });
        assert_eq!(edges(cx), first, "tab 1 is {status:?}");
    }
}

/// The host tests' font, with a semibold wider than the regular as on iPad.
struct WideBold;

impl WideBold {
    const BOLD: gpui::FontId = gpui::FontId(2);
}

impl gpui::PlatformTextSystem for WideBold {
    fn add_fonts(&self, fonts: Vec<std::borrow::Cow<'static, [u8]>>) -> gpui::Result<()> {
        gpui::NoopTextSystem.add_fonts(fonts)
    }
    fn all_font_names(&self) -> Vec<String> {
        gpui::NoopTextSystem.all_font_names()
    }
    fn font_id(&self, font: &gpui::Font) -> gpui::Result<gpui::FontId> {
        if font.weight.0 >= crate::shell::style::weight::SEMIBOLD.0 {
            return Ok(Self::BOLD);
        }
        gpui::NoopTextSystem.font_id(font)
    }
    fn font_metrics(&self, font: gpui::FontId) -> gpui::FontMetrics {
        gpui::NoopTextSystem.font_metrics(font)
    }
    fn typographic_bounds(
        &self,
        font: gpui::FontId,
        glyph: gpui::GlyphId,
    ) -> gpui::Result<Bounds<f32>> {
        gpui::NoopTextSystem.typographic_bounds(font, glyph)
    }
    fn advance(&self, font: gpui::FontId, glyph: gpui::GlyphId) -> gpui::Result<gpui::Size<f32>> {
        gpui::NoopTextSystem.advance(font, glyph)
    }
    fn glyph_for_char(&self, font: gpui::FontId, ch: char) -> Option<gpui::GlyphId> {
        gpui::NoopTextSystem.glyph_for_char(font, ch)
    }
    fn glyph_raster_bounds(
        &self,
        params: &gpui::RenderGlyphParams,
    ) -> gpui::Result<Bounds<gpui::DevicePixels>> {
        gpui::NoopTextSystem.glyph_raster_bounds(params)
    }
    fn rasterize_glyph(
        &self,
        params: &gpui::RenderGlyphParams,
        bounds: Bounds<gpui::DevicePixels>,
    ) -> gpui::Result<(gpui::Size<gpui::DevicePixels>, Vec<u8>)> {
        gpui::NoopTextSystem.rasterize_glyph(params, bounds)
    }
    fn layout_line(&self, text: &str, size: Pixels, runs: &[gpui::FontRun]) -> gpui::LineLayout {
        let mut line = gpui::NoopTextSystem.layout_line(text, size, runs);
        if runs.iter().any(|run| run.font_id == Self::BOLD) {
            line.width *= 1.25;
        }
        line
    }
    fn recommended_rendering_mode(
        &self,
        font: gpui::FontId,
        size: Pixels,
    ) -> gpui::TextRenderingMode {
        gpui::NoopTextSystem.recommended_rendering_mode(font, size)
    }
}

/// A name takes its semibold room whether its tab is selected or not.
#[test]
fn issue_1872_a_bold_name_is_no_wider_than_its_tab() {
    let mut app = gpui::TestApp::with_text_system(Arc::new(WideBold));
    let mut window = app.open_window(|_, cx| Smoke::new(cx));
    let mut select = |selected: usize| {
        window.update(|this, _, cx| {
            let mut snapshot: ClientShellSnapshot =
                serde_json::from_str(crate::mock_peer::SNAPSHOT)
                    .unwrap_or_else(|error| panic!("snapshot: {error}"));
            let first = snapshot.tabs[0].clone();
            snapshot.tabs = ["build", "deploy", "logs"]
                .into_iter()
                .enumerate()
                .map(|(n, label)| {
                    let mut tab = first.clone();
                    tab.tab_id = format!("tab-{n}");
                    tab.custom_label = true;
                    tab.label = label.into();
                    tab.focused = n == selected;
                    tab
                })
                .collect();
            this.select_host("bold");
            this.terminal.open = true;
            this.terminal.live.connected = true;
            this.terminal.live.snapshot = Some(Arc::new(snapshot));
            cx.notify();
        });
        window.draw();
        window.read(|this, _| {
            let strip = this.shell.tab_strip.handle();
            [0, 1, 2].map(|n| {
                strip
                    .bounds_for_item(n)
                    .unwrap_or_else(|| panic!("tab {n} is not laid out"))
            })
        })
    };
    let first = select(0);
    assert!(first[2].right() > first[0].left());
    assert_eq!(select(1), first);
    assert_eq!(select(2), first);
}

/// The selected tab is on screen, however many tabs come before it, when it
/// is selected and when an earlier tab gets a longer name.
#[gpui::test]
fn issue_1779_the_selected_tab_of_125_is_on_screen(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    tabs(&view, cx, 125, 0);
    let shown = |cx: &mut VisualTestContext, tab: &'static str, what: &str| {
        let (tab, strip) = (bounds(cx, tab), bounds(cx, "shell-tab-strip"));
        assert!(inside(tab, strip), "{what}: {tab:?} in {strip:?}");
    };
    focus(&view, cx, 124);
    shown(cx, "shell-tab-124", "the last tab selected");
    rename(&view, cx, 0, &"n".repeat(40));
    shown(cx, "shell-tab-124", "an earlier tab renamed");
    focus(&view, cx, 60);
    shown(cx, "shell-tab-60", "a tab before the view selected");
    rename(&view, cx, 0, "n");
    shown(cx, "shell-tab-60", "an earlier tab renamed again");
    // The same tab at another place, and another width of the row.
    change(&view, cx, |snapshot| {
        let tab = snapshot.tabs.remove(60);
        snapshot.tabs.insert(1, tab);
    });
    shown(
        cx,
        "shell-tab-1",
        "the selected tab moved to the second place",
    );
    focus(&view, cx, 7);
    cx.simulate_resize(size(px(800.), px(1000.)));
    cx.run_until_parked();
    shown(cx, "shell-tab-7", "a narrower window");
    view.read_with(cx, |this, _| assert_eq!(this.row_tabs().len(), 125));
}

/// A strip drawn for the first time with a tab far along already shows it.
#[gpui::test]
fn issue_1779_the_selected_tab_is_on_screen_in_the_first_strip(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    view.update(cx, |this, _| this.shell.tab_strip = Default::default());
    tabs(&view, cx, 125, 60);
    let (tab, strip) = (bounds(cx, "shell-tab-60"), bounds(cx, "shell-tab-strip"));
    assert!(inside(tab, strip), "{tab:?} in {strip:?}");
}

/// The compact tab list opens at the selected tab.
#[gpui::test]
fn issue_1779_the_compact_tab_list_opens_at_the_selected_tab(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    tabs(&view, cx, 125, 60);
    cx.simulate_resize(size(px(340.), px(700.)));
    cx.run_until_parked();
    let switcher = bounds(cx, "shell-compact-tab-switcher").center();
    for (active, row) in [(60, "shell-compact-tab-60"), (124, "shell-compact-tab-124")] {
        focus(&view, cx, active);
        cx.simulate_click(switcher, gpui::Modifiers::none());
        cx.run_until_parked();
        let (row, list) = (bounds(cx, row), bounds(cx, "shell-compact-tabs"));
        assert!(
            row.top() >= list.top() && row.bottom() <= list.bottom(),
            "{active}: {row:?} in {list:?}"
        );
        assert!(list.contains(&point(row.center().x, row.center().y)));
        cx.simulate_click(switcher, gpui::Modifiers::none());
        cx.run_until_parked();
    }
}
