//! What a second reader of the recorder found, each shown once.
use super::{
    native::{NativeKey, Sample, pretend},
    rig::{Rig, h1},
    tours::turn,
    *,
};
use crate::{
    device_check::practice,
    shell::{add_host::SheetMode, tab_row::menu::TabMenu},
};
use gpui::{Bounds, EntityInputHandler, Modifiers, TestAppContext, point, px, size};
use serde_json::Value;
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use yebisu_check::event::{Cells, WITHHELD};

const REAL: &str = "me@harbor.example";
/// How often what only moves is recorded.
const STEP: Duration = Duration::from_millis(100);

fn fact(events: &[Event], name: &str) -> Option<Value> {
    events.iter().rev().find_map(|event| match event {
        Event::Screen { key, value } if key == name => Some(value.clone()),
        _ => None,
    })
}

fn drawn<'a>(events: &'a [Event], name: &str) -> Vec<&'a Event> {
    let drawn = events
        .iter()
        .filter(|event| matches!(event, Event::Drawn { part, .. } if part == name));
    drawn.collect()
}

/// More than what is recorded in `since` at one in every [`STEP`], and the last
/// one.
fn every_frame(count: usize, since: Instant) -> bool {
    count as u128 > since.elapsed().as_millis() / STEP.as_millis() + 2
}

/// Calls of the app that have to be told, and the tap that tells them. A copy
/// without one reads as another app's, because only the tap says whose it is.
const TOLD: [(&str, &str); 4] = [
    ("write_to_clipboard(", "@copying("),
    ("read_from_clipboard(", "@pasted"),
    ("handoff_clipboard::read(", "@pasted("),
    ("open_url(", "@opened("),
];

#[test]
fn every_copy_paste_and_address_is_told() {
    fn visit(dir: &Path, root: &Path, silent: &mut Vec<String>) {
        let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{e}"));
        for path in entries.flatten().map(|entry| entry.path()) {
            let name = path.strip_prefix(root).unwrap_or(&path).to_string_lossy();
            let apart = ["device_check", "test", "qa", "fixture", "native_queries"];
            // The one reader of the terminal's paste, told by who calls it.
            if apart.iter().any(|kind| name.contains(kind)) || name == "handoff_clipboard.rs" {
                continue;
            }
            if path.is_dir() {
                visit(&path, root, silent);
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let lines: Vec<&str> = text.lines().collect();
            for (at, line) in lines.iter().enumerate() {
                let near = &lines[at.saturating_sub(5)..(at + 3).min(lines.len())];
                let missed = TOLD.iter().any(|(call, tap)| {
                    line.contains(call) && !near.iter().any(|line| line.contains(tap))
                });
                if missed {
                    silent.push(format!("{name}:{}", at + 1));
                }
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut silent = Vec::new();
    visit(&root, &root, &mut silent);
    silent.sort();
    assert_eq!(silent, Vec::<String>::new());
}

/// A caret at 6 says that the owner typed six letters, whatever the text says.
#[gpui::test]
fn how_much_is_typed_for_a_saved_host_is_not_told(cx: &mut TestAppContext) {
    let _turn = turn();
    let peer = crate::find::peer::connect().unwrap_or_else(|e| panic!("peer: {e}"));
    let mut rig = Rig::with(cx, REAL, peer);
    rig.view
        .update(rig.cx, |this, _| this.setup.hosts = vec![REAL.into(), h1()]);
    rig.frame();
    rig.events();
    rig.ui(|this, window, cx| this.open_find(window, cx));
    rig.frame();
    let field = rig.view.update(rig.cx, |this, _| {
        this.find.as_ref().map(|bar| bar.field.clone())
    });
    let field = field.unwrap_or_else(|| panic!("Find is closed"));
    rig.cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_text_in_range(None, "secret", window, cx);
        });
    });
    rig.frame();
    let events = rig.events();
    assert_eq!(fact(&events, "find.query"), Some(WITHHELD.into()));
    assert_eq!(fact(&events, "find.selection"), Some(WITHHELD.into()));
    assert_eq!(drawn(&events, "caret"), Vec::<&Event>::new());
    rig.ui(|this, window, cx| this.close_find(window, cx));
    // The address of a new host, typed by the owner.
    rig.ui(|this, _, cx| this.hosts_open_add(SheetMode::Add, "", cx));
    rig.frame();
    rig.ui(|this, _, cx| {
        this.setup_input.set_text("me@cellar.example".into());
        cx.notify();
    });
    rig.frame();
    let events = rig.events();
    assert_eq!(fact(&events, "form.host.query"), Some("other".into()));
    assert_eq!(fact(&events, "form.host.selection"), Some(WITHHELD.into()));
}

/// The same in the palette, where the owner may name a host.
#[gpui::test]
fn a_hosts_name_in_the_palette_has_no_length(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.view
        .update(rig.cx, |this, _| this.setup.hosts = vec![REAL.into(), h1()]);
    rig.frame();
    rig.down("cmd-shift-p", false);
    rig.frame();
    rig.events();
    let session = rig.view.update(rig.cx, |this, _| {
        let session = this.actions.palette.session.as_ref();
        session.map(|session| session.field.clone())
    });
    let field = session.unwrap_or_else(|| panic!("the palette is closed"));
    rig.cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_text_in_range(None, "harbor", window, cx);
        });
    });
    rig.frame();
    let events = rig.events();
    assert_eq!(fact(&events, "palette.query"), Some(WITHHELD.into()));
    assert_eq!(fact(&events, "palette.selection"), Some(WITHHELD.into()));
    let carets = drawn(&events, "caret").into_iter();
    let placed = carets.filter(|event| matches!(event, Event::Drawn { rect: Some(_), .. }));
    assert_eq!(placed.count(), 0, "{events:?}");
}

/// The generation of every frame, by its host.
fn frames(events: &[Event]) -> Vec<(String, u64)> {
    let frames = events.iter().filter_map(|event| match event {
        Event::Frame {
            host, generation, ..
        } => Some((host.clone(), *generation)),
        _ => None,
    });
    frames.collect()
}

/// A host reconnects behind another one, and its old picture comes back.
#[gpui::test]
fn an_old_picture_stays_its_links_behind_another_host(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.tape = tap::Tape::start();
    rig.frame();
    let first = frames(&rig.events());
    let [(_, generation)] = first[..] else {
        panic!("one frame expected: {first:?}");
    };
    let old = rig.ui(|this, _, cx| {
        let old = this.terminal.live.surface.clone();
        this.terminal.reconnect.target = practice::address("h2");
        this.terminal.live.surface = old.as_deref().cloned().map(Arc::new);
        cx.notify();
        old
    });
    rig.frame();
    assert_eq!(frames(&rig.events()), [("h2".to_owned(), generation)]);
    rig.ui(|this, _, cx| {
        this.terminal.reconnect.target = h1();
        this.terminal.live.surface = old;
        this.terminal.link.generation += 1_000_000;
        cx.notify();
    });
    rig.frame();
    assert_eq!(frames(&rig.events()), [("h1".to_owned(), generation)]);
}

/// A page that scrolls moves in every frame.
#[gpui::test]
fn a_page_that_scrolls_is_not_recorded_in_every_frame(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.cx.simulate_resize(size(px(1200.), px(500.)));
    rig.frame();
    rig.ui(|this, window, cx| {
        this.settings_page = crate::settings_pages::Page::Input;
        this.begin_settings_modal(window, cx);
    });
    rig.frame();
    rig.frame();
    let handle = rig.view.read_with(rig.cx, |this, _| {
        this.shell.indicators.settings_content.handle().clone()
    });
    let end = handle.max_offset().y;
    assert!(end > px(40.), "the page does not scroll: {end:?}");
    handle.set_offset(point(px(0.), -end + px(30.)));
    rig.frame();
    std::thread::sleep(STEP);
    pulse();
    rig.events();
    let since = Instant::now();
    for step in 1..=30 {
        handle.set_offset(point(px(0.), -end + px(30. - step as f32)));
        rig.frame();
    }
    let events = rig.events();
    let of = |name: &str| -> usize {
        let facts = events
            .iter()
            .filter(|event| matches!(event, Event::Screen { key, .. } if key == name));
        facts.count() + drawn(&events, name).len()
    };
    for name in ["mode.settings.scroll", "settings.last"] {
        let count = of(name);
        assert!(count > 0, "{name} is silent");
        assert!(
            !every_frame(count, since),
            "{name}: {count} in {:?}",
            since.elapsed()
        );
    }
    // Where it rests is recorded, without a frame.
    std::thread::sleep(STEP);
    pulse();
    let rest = [events, rig.events()].concat();
    let at = f64::from(f32::from(end)).round();
    assert_eq!(fact(&rest, "mode.settings.scroll"), Some(at.into()));
}

/// Output that runs while Find colours its matches moves them in every frame.
#[gpui::test]
fn the_matches_of_running_output_are_not_recorded_in_every_frame(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    let clip = Bounds::new(point(px(0.), px(0.)), size(px(1200.), px(1000.)));
    let begin = tap::now();
    for row in 0..45 {
        let at = point(px(300.), px(100. + 16. * f32::from(row)));
        let place = Bounds::new(at, size(px(32.), px(16.)));
        with(|state| {
            state.parts.begin();
            state.fill("find.matches", Cells(row, 0, 3), place, clip);
            state.frame_done(begin + Duration::from_millis(8) * u32::from(row));
        });
    }
    with(|state| state.settle_parts(begin + Duration::from_secs(1)));
    let events = rig.events();
    let rows: Vec<u16> = drawn(&events, "find.matches")
        .into_iter()
        .filter_map(|event| match event {
            Event::Drawn { cells, .. } => cells.first().map(|cells| cells.0),
            _ => None,
        })
        .collect();
    assert_eq!(
        rows,
        [0, 13, 26, 39, 44],
        "every 100 ms, and where they rest"
    );
}

/// UIKit slides the key row out below the window before it takes it away.
#[gpui::test]
fn a_native_view_beyond_the_window_is_not_to_be_seen(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    let mut look = |y: f32| {
        let row = Rect {
            x: 0.0,
            y,
            w: 1200.0,
            h: 48.0,
        };
        let key = NativeKey {
            title: None,
            id: "key-bar-ctrl".into(),
            on: false,
            place: Rect { w: 60.0, ..row },
        };
        pretend::uikit(Some(Sample {
            key_row: Some((row, vec![key])),
            ..Sample::default()
        }));
        let window = rig.cx.update(|window, _| window.window_handle());
        native::look(window, true);
        with(|state| state.settle_parts(tap::now()));
        rig.events()
    };
    let half = look(976.0);
    let seen = drawn(&half, "key_row").pop();
    let Some(Event::Drawn {
        rect: Some(rect),
        whole: false,
        ..
    }) = seen
    else {
        panic!("{half:?}");
    };
    assert!((rect.y, rect.h) == (976.0, 24.0), "{rect:?}");
    let out = look(1000.0);
    for name in ["key_row", "key_row:ctrl"] {
        let Some(Event::Drawn { rect, .. }) = drawn(&out, name).pop() else {
            panic!("{name}: {out:?}");
        };
        assert!(rect.is_none_or(|rect| rect.is_empty()), "{name}: {rect:?}");
    }
    let parts = with(|state| state.parts.visible()).unwrap_or_default();
    assert!(
        !parts.iter().any(|name| name.starts_with("key_row")),
        "{parts:?}"
    );
    pretend::uikit(None);
}

/// A tab's menu is one of yebisu's own, like a row's.
#[gpui::test]
fn the_menu_of_a_tab_has_its_entries_and_an_end(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    let tab = rig.view.read_with(rig.cx, |this, _| TabMenu {
        host: h1(),
        id: "w1:t1".into(),
        boot: this.terminal.live.boot.clone().unwrap_or_default(),
        generation: this.terminal.link.generation,
        core: false,
        at: point(px(400.), px(60.)),
    });
    rig.ui(|this, _, cx| {
        this.shell.rename.tab_menu = Some(tab);
        cx.notify();
    });
    rig.frame();
    let list = rig.cx.debug_bounds("shell-tab-menu");
    let list = list.unwrap_or_else(|| panic!("no menu"));
    let second = point(list.center().x, list.bottom() - px(20.));
    rig.cx.simulate_click(second, Modifiers::none());
    rig.cx.run_until_parked();
    rig.frame();
    let menus: Vec<_> = rig
        .events()
        .into_iter()
        .filter_map(|event| match event {
            Event::Menu {
                name,
                items,
                picked,
                ended,
                ..
            } if name == "tab" => Some((items, picked, ended)),
            _ => None,
        })
        .collect();
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(
        menus,
        [
            (vec!["rename".to_owned(), "close".into()], None, None),
            (vec![], some("close"), some("picked")),
        ]
    );
}

/// A key has one name, whoever draws it. The row names its keys for UI tests, and
/// UIKit its own views inside them after the symbol they show.
#[gpui::test]
fn a_key_of_uikits_row_is_named_as_one_of_yebisus(cx: &mut TestAppContext) {
    use crate::shell::key_band::{bar::bar_id, keys::ALL};
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    let place = Rect {
        x: 0.0,
        y: 640.0,
        w: 1200.0,
        h: 48.0,
    };
    let ids = ALL.iter().map(bar_id).chain(["chevron.down".to_owned()]);
    let keys = ids.map(|id| NativeKey {
        title: None,
        id,
        on: false,
        place,
    });
    pretend::uikit(Some(Sample {
        key_row: Some((place, keys.collect())),
        ..Sample::default()
    }));
    let window = rig.cx.update(|window, _| window.window_handle());
    native::look(window, true);
    with(|state| state.settle_parts(tap::now()));
    pretend::uikit(None);
    let mut named: Vec<String> = rig
        .events()
        .into_iter()
        .filter_map(|event| match event {
            Event::Drawn { part, .. } => part.strip_prefix("key_row:").map(str::to_owned),
            _ => None,
        })
        .collect();
    named.sort();
    let mut wanted: Vec<String> = ALL.iter().map(|key| key.name.to_owned()).collect();
    wanted.sort();
    assert_eq!(named, wanted);
}

/// UIKit closes its edit menu on a touch beside it and tells nobody: the SDK's
/// delegate hears of no end, and its status stays `Current`.
#[gpui::test]
fn an_edit_menu_that_uikit_closed_is_over(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.ui(|this, _, _| this.edit_menu.presenter = Box::new(tours::EditMenu));
    rig.events();
    let at = point(px(500.), px(400.));
    let open = |rig: &mut Rig<'_>| {
        rig.ui(|this, window, cx| this.present_edit_menu(at, window, cx));
    };
    // As many views of a menu as UIKit has now, and some time later.
    let shows = |rig: &mut Rig<'_>, menus: usize| {
        pretend::uikit(Some(Sample {
            edit_menus: Some(menus),
            ..Sample::default()
        }));
        let window = rig.cx.update(|window, _| window.window_handle());
        native::look(window, true);
        with(|state| state.settle_edit_menu(tap::now()));
    };
    let later = || with(|state| state.settle_edit_menu(tap::now() + Duration::from_secs(1)));
    let ends = |rig: &mut Rig<'_>| -> Vec<(Option<String>, Option<String>)> {
        let menus = rig.events().into_iter().filter_map(|event| match event {
            Event::Menu {
                name,
                picked,
                ended: Some(ended),
                ..
            } if name == "edit" => Some((picked, Some(ended))),
            _ => None,
        });
        menus.collect()
    };
    let some = |text: &str| Some(text.to_owned());
    open(&mut rig);
    shows(&mut rig, 0);
    later();
    assert_eq!(ends(&mut rig), [], "it is not on the screen yet");
    shows(&mut rig, 3);
    later();
    assert_eq!(ends(&mut rig), [], "it shows");
    shows(&mut rig, 0);
    assert_eq!(ends(&mut rig), [], "a pick may still come");
    later();
    assert_eq!(ends(&mut rig), [(None, some("gone"))]);
    // A pick closes it too, and UIKit's views may go first.
    open(&mut rig);
    shows(&mut rig, 3);
    shows(&mut rig, 0);
    rig.ui(|this, window, cx| {
        let token = Some(crate::edit_menu::MenuToken::Recorded(1));
        let action = crate::edit_menu::EditAction::Paste;
        this.native_menu_action(action, token, window, cx);
        this.dismiss_edit_menu(window);
    });
    later();
    assert_eq!(ends(&mut rig), [(some("paste"), some("picked"))]);
    pretend::uikit(None);
}

/// What the painted frame says of a Herdr 2 host, in the names its rows and tabs
/// have in the record. Its own snapshot has one constant for each.
#[gpui::test]
fn herdr_2_is_told_like_herdr_1(cx: &mut TestAppContext) {
    use crate::{app::Smoke, core::Command};
    let _turn = turn();
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let (backend, _receipts) =
        crate::core_mock::recorded(false).unwrap_or_else(|error| panic!("core peer: {error}"));
    let host = practice::address("h2");
    view.update(cx, |this, cx| {
        this.setup.hosts = vec![host.clone()];
        this.select_host(&host);
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    let tape = tap::Tape::start();
    let mut events = Vec::new();
    // Draws until `ready` is true of what was recorded.
    let mut until = |cx: &mut gpui::VisualTestContext,
                     what: &str,
                     ready: &dyn Fn(&[Event]) -> bool| {
        let limit = Instant::now() + Duration::from_secs(20);
        loop {
            view.update(cx, |this, cx| {
                this.poll_terminal(cx);
                cx.notify();
            });
            cx.run_until_parked();
            events.extend(tape.take().into_iter().map(|(_, event)| event));
            if ready(&events) {
                return events.clone();
            }
            if Instant::now() > limit {
                let layout = events.iter().filter(
                    |event| matches!(event, Event::Screen { key, .. } if key.starts_with("layout.")),
                );
                panic!("{what}: {:#?}", layout.collect::<Vec<_>>());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let text = |events: &[Event], name: &str| -> Option<String> {
        Some(fact(events, name)?.as_str()?.to_owned())
    };
    let count = |events: &[Event], name: &str| -> usize {
        let value = fact(events, name).unwrap_or_default();
        value.as_array().map_or(0, Vec::len)
    };
    let is = |events: &[Event], name: &str, on: bool| fact(events, name) == Some(on.into());
    let events = until(cx, "a tab", &|events| {
        text(events, "layout.tab").is_some() && text(events, "layout.input").is_some()
    });
    assert!(frames(&events).iter().any(|(host, _)| host == "h2"));
    let (tab, space) = (text(&events, "layout.tab"), text(&events, "layout.space"));
    let (tab, space) = tab.zip(space).unwrap_or_else(|| panic!("no space"));
    for part in [
        "caret".into(),
        format!("row:h2/{space}"),
        format!("tab:h2/{tab}"),
    ] {
        assert!(!drawn(&events, &part).is_empty(), "{part} is not painted");
    }
    assert_eq!(fact(&events, "layout.spaces"), Some(vec![space].into()));
    assert_eq!(fact(&events, "layout.tabs"), Some(vec![tab.clone()].into()));
    let run = |cx: &mut gpui::VisualTestContext, command| {
        view.update(cx, |this, _| this.core_command(command));
    };
    run(cx, Command::Split);
    until(cx, "a split", &|events| count(events, "layout.panes") == 2);
    run(cx, Command::ToggleZoom);
    until(cx, "the zoom", &|events| {
        is(events, "layout.zoomed", true)
            && is(events, "layout.single", false)
            && count(events, "layout.panes") == 1
    });
    run(cx, Command::NewTab);
    until(cx, "another tab", &|events| {
        text(events, "layout.tab").is_some_and(|now| now != tab)
            && count(events, "layout.tabs") == 2
            && is(events, "layout.zoomed", false)
    });
}

/// yebisu takes the space `s1` for the chosen one, and the pane that is painted is
/// one of `s2`.
#[gpui::test]
fn the_space_of_a_herdr_2_picture_is_the_painted_panes(cx: &mut TestAppContext) {
    use crate::{
        actions::current_core_session,
        app::Smoke,
        core::{DocCatalog, DocRows, DocSpace},
    };
    let _turn = turn();
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let (backend, _receipts) =
        crate::core_mock::recorded(false).unwrap_or_else(|error| panic!("core peer: {error}"));
    view.update(cx, |this, cx| {
        this.select_host(&practice::address("h2"));
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    let tape = tap::Tape::start();
    let limit = Instant::now() + Duration::from_secs(20);
    let mut events: Vec<Event> = Vec::new();
    while fact(&events, "layout.space") != Some("s2".into()) {
        assert!(
            Instant::now() < limit,
            "{:?}",
            fact(&events, "layout.space")
        );
        view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            // Again each time: the worker may publish its own list.
            if let Some(mut session) = current_core_session(&this.terminal)
                && let Some(core) = &this.terminal.core
            {
                let space = |id: &str, tabs: &[crate::core::TabInfo]| DocSpace {
                    id: id.into(),
                    name: id.into(),
                    auto_name: false,
                    folder: String::new(),
                    tabs: tabs.to_vec(),
                    busy: Vec::new(),
                };
                let spaces = vec![space("s1", &[]), space("s2", &session.tabs)];
                session.doc = Some(DocCatalog {
                    state: DocRows::Readable(spaces),
                    selected: Some("s1".into()),
                    local: Vec::new(),
                    version: 1,
                });
                core.publish_sessions(this.terminal.live.input_epoch, vec![session]);
            }
            cx.notify();
        });
        cx.run_until_parked();
        events.extend(tape.take().into_iter().map(|(_, event)| event));
        std::thread::sleep(Duration::from_millis(2));
    }
    let spaces = fact(&events, "layout.spaces");
    assert_eq!(spaces, Some(vec!["s1", "s2"].into()));
}
