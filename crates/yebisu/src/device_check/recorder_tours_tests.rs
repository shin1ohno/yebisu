//! Every tap is missed when it is silent. A tour drives the real view past a
//! group of taps; it is then repeated once for each of them with that one tap
//! switched off, and the record must differ. A tap without a tour fails
//! [`every_file_with_taps_has_a_tour`].
use super::{
    super::tap::Tape,
    rig::{Rig, h1},
};
use crate::{
    edit_menu::{Availability, EditAction, MenuPresenter, MenuToken},
    native_menus::NativeCommand,
    shell::key_band::{Action, bar::Placement},
    terminal_input::GeneratedInput,
};
use gpui::{
    AnyWindowHandle, Bounds, EntityInputHandler, Pixels, Point, TestAppContext, VisualTestContext,
    point, px, size,
};
use sheprd_client::protocol::ClientPaneInputEvent;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::Duration,
};
use yebisu_check::event::{Event, Rect, TouchPhase};

pub(crate) use super::super::tap::tests::turn;

type Site = (&'static str, u32);

thread_local! {
    static SILENT: Cell<Option<Site>> = const { Cell::new(None) };
    static MET: RefCell<BTreeSet<Site>> = const { RefCell::new(BTreeSet::new()) };
}

/// `check_tap!` asks this at every tap in a test build.
pub(crate) fn works(file: &'static str, line: u32) -> bool {
    let site = (file, line);
    MET.with_borrow_mut(|met| met.insert(site));
    SILENT.get() != Some(site)
}

fn source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

/// The whole macro call that begins in `line` of `text`.
fn call(text: &str, line: u32) -> String {
    let mut whole = String::new();
    for part in text.lines().skip(line as usize - 1) {
        whole.push_str(part.trim());
        let from = whole.find("check_").unwrap_or(0);
        let count = |c| whole[from..].matches(c).count();
        if count('(') <= count(')') {
            break;
        }
    }
    whole
}

/// The lines of `file` (below `src/`) with a tap.
fn taps(file: &str) -> Vec<u32> {
    let text =
        std::fs::read_to_string(source().join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
    (1..)
        .zip(text.lines())
        .filter(|(_, line)| line.contains("check_tap!(@") || line.contains("check_part!("))
        .map(|(number, _)| number)
        .collect()
}

/// Links are numbered in one row for the whole process and copies for the
/// thread, and no two runs have the same time of day.
fn steady(events: Vec<Event>) -> Vec<Event> {
    let mut first = None;
    let mut copies = None;
    let mut rows: BTreeMap<String, Event> = BTreeMap::new();
    events
        .into_iter()
        .filter(|event| !matches!(event, Event::Screen { key, .. } if key == "generation"))
        // A pointer that only passes is recorded every 100 ms.
        .filter(|event| !matches!(event, Event::Touch { phase, .. } if *phase == TouchPhase::Hover))
        // So is a row that only moves: what it is counts here, not where.
        .filter_map(|event| {
            let Event::Drawn {
                part,
                field,
                text,
                on,
                rect,
                covered,
                ..
            } = &event
            else {
                return Some(event);
            };
            if !["palette.row:", "row:", "setting:", "tab:"]
                .iter()
                .any(|kind| part.starts_with(kind))
            {
                return Some(event);
            }
            let row = Event::Drawn {
                part: part.clone(),
                field: *field,
                text: text.clone(),
                on: *on,
                rect: rect.map(|_| Rect::default()),
                whole: true,
                covered: *covered,
                cells: Vec::new(),
            };
            let old = rows.insert(part.clone(), row.clone());
            (old.as_ref() != Some(&row)).then_some(row)
        })
        .map(|event| match event {
            Event::Link {
                host,
                state,
                generation,
            } => Event::Link {
                host,
                state,
                generation: generation - *first.get_or_insert(generation),
            },
            Event::Frame {
                host,
                generation,
                columns,
                rows,
                kept,
                marks,
            } => Event::Frame {
                host,
                generation: generation - *first.get_or_insert(generation),
                columns,
                rows,
                kept,
                marks,
            },
            Event::Clipboard {
                change,
                text,
                types,
                own,
                put,
            } => Event::Clipboard {
                change: change - *copies.get_or_insert(change),
                text,
                types,
                own,
                put,
            },
            Event::Lifecycle { phase, utc } => Event::Lifecycle {
                phase,
                utc: utc.map(|_| 0),
            },
            event => event,
        })
        .collect()
}

/// Runs `tour`, then again for each tap of `files` it met with that tap
/// silent. The tour must meet every tap of `files` except those in `elsewhere`,
/// which another tour meets; `file@tap` asks for one tap of a file only.
#[track_caller]
pub(crate) fn prove(
    files: &[&str],
    elsewhere: &[(&str, &str)],
    mut tour: impl FnMut() -> Vec<Event>,
) {
    let mut run = || steady(tour());
    MET.take();
    let whole = run();
    let met = MET.take();
    let again = run();
    let first = again.iter().zip(&whole).take_while(|(a, b)| a == b).count();
    let near = |events: &[Event]| -> Vec<Event> {
        let from = events.iter().skip(first.saturating_sub(3));
        from.take(7).cloned().collect()
    };
    assert!(
        again == whole,
        "the tour does not repeat itself at {first}:\n{:?}\nthen\n{:?}",
        near(&whole),
        near(&again)
    );
    for file in files {
        let (file, only) = file.split_once('@').unwrap_or((file, ""));
        let path = format!("crates/yebisu/src/{file}");
        let text =
            std::fs::read_to_string(source().join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        for line in taps(file) {
            let source = call(&text, line);
            let known = |(at, tap): &(&str, &str)| *at == file && source.contains(tap);
            if elsewhere.iter().any(known) || !source.contains(only) {
                continue;
            }
            let Some(site) = met.iter().find(|met| **met == (path.as_str(), line)) else {
                panic!("{file}:{line} was not met: {}", source.trim());
            };
            SILENT.set(Some(*site));
            let silent = run();
            SILENT.set(None);
            assert!(
                silent != whole,
                "nobody misses {file}:{line} {}",
                source.trim()
            );
        }
    }
}

/// Draws once more, takes what was recorded and closes the tour's window, so
/// that its app cannot tap into the next one's tape.
pub(crate) fn leave(cx: &mut VisualTestContext, tape: &Tape) -> Vec<Event> {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let events = tape.take().into_iter().map(|(_, event)| event);
    let events = events
        .filter(|event| !matches!(event, Event::Stall { .. }))
        .collect();
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    events
}

impl Rig<'_> {
    pub(crate) fn leave(self) -> Vec<Event> {
        leave(self.cx, &self.tape)
    }
}

/// Stands in for UIKit's edit menu, which stays until yebisu closes it.
pub(super) struct EditMenu;
impl MenuPresenter for EditMenu {
    fn publish(&mut self, _: AnyWindowHandle, _: Option<Availability>) {}
    fn present(&mut self, _: AnyWindowHandle, _: Point<Pixels>) -> Option<MenuToken> {
        Some(MenuToken::Recorded(1))
    }
    fn dismiss(&mut self, _: AnyWindowHandle, _: MenuToken) {}
    fn revoked(&self, _: AnyWindowHandle, _: MenuToken) -> Option<String> {
        None
    }
}

const ROMAJI: &str = "kyouhanihongowo";

/// The files each tour answers for.
const TOURED: &[&str] = &[
    // keep-sorted start
    "app.rs",
    "core_view.rs",
    "diagnostics.rs",
    "edit_menu.rs",
    "edit_menu_gestures.rs",
    "find/field.rs",
    "find_view.rs",
    "handoff_view.rs",
    "input.rs",
    "input_retirement.rs",
    "native_menus.rs",
    "notification_view.rs",
    "p15_settings_view.rs",
    "p15_settings_view/field.rs",
    "palette/controller.rs",
    "palette/field.rs",
    "palette/field_input.rs",
    "palette/field_view.rs",
    "palette/view.rs",
    "reconnect.rs",
    "settings_sheet.rs",
    "settings_sheet/view.rs",
    "settings_view.rs",
    "shell/compact/pager.rs",
    "shell/compact/panels.rs",
    "shell/edit_bar.rs",
    "shell/fit.rs",
    "shell/footer.rs",
    "shell/forward_sheet.rs",
    "shell/forward_sheet/field.rs",
    "shell/forward_sheet/view.rs",
    "shell/frame.rs",
    "shell/hosts_sheet/jump_lines_view.rs",
    "shell/hosts_sheet/name_field.rs",
    "shell/hosts_sheet/options_field.rs",
    "shell/hosts_sheet/view.rs",
    "shell/key_band/mod.rs",
    "shell/overflow_menu.rs",
    "shell/pane_controls.rs",
    "shell/rail/menu.rs",
    "shell/rail/view.rs",
    "shell/rename.rs",
    "shell/search.rs",
    "shell/sidebar/agent_menu.rs",
    "shell/sidebar/forward_row.rs",
    "shell/sidebar/icons.rs",
    "shell/sidebar/long_press.rs",
    "shell/sidebar/view.rs",
    "shell/space_close.rs",
    "shell/status_bar.rs",
    "shell/status_detail.rs",
    "shell/tab_row.rs",
    "shell/tab_row/menu.rs",
    "terminal_controls.rs",
    "terminal_input.rs",
    "terminal_jump.rs",
    "terminal_links/menu.rs",
    "terminal_links/open.rs",
    "terminal_view.rs",
    "text_scale.rs",
    "upstream/terminal_painter.rs",
    // keep-sorted end
];

#[test]
fn every_file_with_taps_has_a_tour() {
    fn visit(dir: &Path, found: &mut Vec<String>) {
        let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{e}"));
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path
                .strip_prefix(source())
                .unwrap_or_else(|e| panic!("{e}"));
            if path.is_dir() {
                visit(&path, found);
            } else if name.extension().is_some_and(|x| x == "rs")
                && !name.starts_with("device_check")
                && name != Path::new("main.rs")
                && !taps(&name.to_string_lossy()).is_empty()
            {
                found.push(name.to_string_lossy().into_owned());
            }
        }
    }
    let mut found = Vec::new();
    visit(&source(), &mut found);
    found.sort();
    assert_eq!(found, TOURED);
}

#[gpui::test]
fn the_taps_around_text_are_missed(cx: &mut TestAppContext) {
    let _turn = turn();
    let files = [
        "app.rs",
        "handoff_view.rs",
        "input.rs",
        "reconnect.rs",
        "terminal_input.rs",
        "terminal_view.rs",
    ];
    let elsewhere = [
        ("app.rs", "@pulse"),
        ("input.rs", "@asked_line"),
        ("terminal_view.rs", "@surface"),
    ];
    prove(&files, &elsewhere, || {
        let mut rig = Rig::in_turn(cx, &h1());
        rig.events();
        // A clause, asked for before it is painted, and its commit.
        rig.ui(|this, window, cx| {
            this.replace_and_mark_text_in_range(None, ROMAJI, Some(4..6), window, cx);
            this.bounds_for_range(4..6, Bounds::default(), window, cx);
        });
        rig.commit(ROMAJI);
        // Every way a composition ends without one.
        let compose = |rig: &mut Rig| {
            rig.ui(|this, window, cx| {
                this.terminal.input.fresh_gesture();
                this.terminal_focus.focus(window, cx);
            });
            rig.mark("にほん", 0..3);
        };
        compose(&mut rig);
        rig.commit(""); // the input method takes it back
        compose(&mut rig);
        rig.ui(|this, window, cx| this.unmark_text(window, cx));
        rig.commit("late");
        compose(&mut rig);
        rig.down("ctrl-c", false);
        compose(&mut rig);
        rig.ui(|this, window, cx| {
            window.blur(cx);
            this.replace_and_mark_text_in_range(None, "かな", None, window, cx);
        });
        compose(&mut rig);
        rig.cx
            .write_to_clipboard(gpui::ClipboardItem::new_string("pasted".into()));
        rig.ui(|this, _, cx| this.start_paste(false, cx));
        rig.until("the paste", |this| {
            !this.handoff.preparing && this.handoff.workers == 0
        });
        compose(&mut rig);
        rig.ui(|this, _, _| this.terminal.input.hold_until_tap("closed"));
        compose(&mut rig);
        rig.ui(|this, _, _| this.terminal.input.detach());
        compose(&mut rig);
        rig.switch_pane("w1:p2");
        // Typed behind a paste, and refused behind it.
        rig.ui(|this, window, cx| {
            this.terminal.input.fresh_gesture();
            this.handoff.preparing = true;
            this.replace_text_in_range(None, "behind", window, cx);
            this.handoff.refused_tail = true;
            this.replace_text_in_range(None, "refused", window, cx);
        });
        rig.down("ctrl-a", false);
        rig.ui(|this, _, _| this.handoff.cancel());
        // Copies of yebisu and of the program in the terminal.
        rig.select_first_word();
        rig.ui(|this, _, cx| this.copy_selection(cx));
        rig.ui(|this, _, _| this.handoff.selection = None);
        rig.view.update(rig.cx, |this, _| {
            let mut live = this
                .terminal
                .link
                .inbox
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            live.clipboard.push_back("from the program".into());
            live.dirty = true;
        });
        rig.until("the program's copy", |_| true);
        // The window and the app change.
        rig.cx.simulate_resize(size(px(1000.), px(1200.)));
        rig.frame();
        rig.settle();
        rig.ui(|this, _, cx| {
            this.lifecycle(gpui::AppLifecyclePhase::Inactive, cx);
            this.lifecycle(gpui::AppLifecyclePhase::Active, cx);
        });
        rig.leave()
    });
}

#[gpui::test]
fn the_taps_around_keys_and_menus_are_missed(cx: &mut TestAppContext) {
    let _turn = turn();
    let files = [
        "edit_menu.rs",
        "native_menus.rs",
        "settings_sheet.rs",
        "shell/edit_bar.rs",
        "shell/key_band/mod.rs",
        "shell/overflow_menu.rs",
        "shell/sidebar/long_press.rs",
        "terminal_controls.rs",
        "text_scale.rs",
    ];
    let elsewhere = [
        ("edit_menu.rs", "@picked"),
        ("shell/edit_bar.rs", "\"edit_bar\", none()"),
        ("shell/edit_bar.rs", "@picked"),
        ("shell/key_band/mod.rs", "check_part!"),
        ("shell/overflow_menu.rs", "&label"),
        ("shell/overflow_menu.rs", "@picked"),
        ("shell/overflow_menu.rs", "check_part!"),
        ("shell/sidebar/long_press.rs", "@picked"),
        ("shell/sidebar/long_press.rs", "check_part!"),
        ("terminal_controls.rs", "close_link_card"),
    ];
    prove(&files, &elsewhere, || {
        let mut rig = Rig::in_turn(cx, &h1());
        rig.events();
        rig.ui(|this, _, _| {
            this.edit_menu.presenter = Box::new(EditMenu);
            // On Linux too, Command-Option-Left moves and Command-D splits.
            this.terminal.ipad_keys = true;
            // The bar keeps its latch while a software keyboard shows it.
            this.shell.fit.keyboard_placement = Placement::Floating;
        });
        // Menus: UIKit's edit menu and yebisu's own.
        rig.ui(|this, window, cx| {
            this.present_edit_menu(point(px(400.), px(400.)), window, cx);
        });
        rig.ui(|this, window, _| this.dismiss_edit_menu(window));
        rig.ui(|this, window, cx| {
            // UIKit's Copy arrives as a key.
            super::band_key(
                super::whose(this),
                &gpui::Keystroke::parse("cmd-c").unwrap_or_default(),
            );
            this.native_menu_action(EditAction::Copy, None, window, cx);
        });
        rig.ui(|this, _, cx| {
            this.shell.frame.overflow_open = true;
            cx.notify();
        });
        rig.frame();
        rig.ui(|this, _, cx| {
            this.shell.frame.overflow_open = false;
            let row = crate::shell::sidebar::long_press::PressedRow::Host(h1());
            this.sidebar_long_press(row, point(px(40.), px(200.)));
            cx.notify();
        });
        rig.frame();
        rig.ui(|this, _, cx| {
            this.shell.sidebar.long_press = None;
            cx.notify();
        });
        rig.select_first_word();
        rig.frame();
        // Input made while a selection holds typing.
        rig.ui(|this, _, _| {
            let destination = this.terminal.input.destination.clone();
            super::band_key(
                super::whose(this),
                &gpui::Keystroke::parse("ctrl-e").unwrap_or_default(),
            );
            this.send_terminal(GeneratedInput {
                destination: destination.unwrap_or_else(|| panic!("destination")),
                event: ClientPaneInputEvent::TextCommit("held".into()),
            });
        });
        rig.ui(|this, _, _| this.toggle_selection());
        rig.ui(|this, _, _| this.toggle_selection());
        // Keys for the terminal, refused ones and commands.
        rig.down("ctrl-a", false);
        rig.ui(|this, _, _| this.terminal.input.hold_for_size(true));
        rig.down("ctrl-a", false);
        rig.ui(|this, _, _| this.terminal.input.hold_for_size(false));
        rig.ui(|this, _, _| this.terminal.input.hold_until_tap("closed"));
        rig.down("enter", false);
        rig.ui(|this, _, _| this.terminal.input.fresh_gesture());
        rig.down("cmd-v", false);
        rig.until("the paste", |this| {
            !this.handoff.preparing && this.handoff.workers == 0
        });
        rig.down("cmd-=", false);
        rig.settle();
        rig.down("cmd-0", false);
        rig.settle();
        rig.down("cmd-alt-left", false);
        // No pane takes input, and the bar no latch, before the host's answer.
        rig.answered();
        for _ in 0..2 {
            rig.down("cmd-shift-p", false);
            rig.up("p");
        }
        rig.down("cmd-,", false);
        // UIKit's part in giving the terminal its text input back.
        let resume = |rig: &mut Rig| {
            rig.ui(|this, window, cx| {
                this.end_settings_modal(window, cx);
                this.actions.palette.retiring = None;
                this.retirement.reason = None;
                this.terminal.input.fresh_gesture();
                this.terminal_focus.focus(window, cx);
            });
        };
        resume(&mut rig);
        // The bar: a key with its release, a text, and each latch.
        let band = |rig: &mut Rig, action| {
            rig.ui(|this, window, cx| this.press_key_band(action, window, cx));
        };
        rig.ui(|this, _, _| this.terminal.input.report_all = true);
        band(&mut rig, Action::Key("up"));
        rig.ui(|this, window, cx| {
            this.terminal.live.keyboard_report_all = true;
            if let Ok(mut live) = this.terminal.link.inbox.lock() {
                live.keyboard_report_all = true;
            }
            this.press_key_band(Action::Key("down"), window, cx);
        });
        band(&mut rig, Action::Text("|"));
        band(&mut rig, Action::Control);
        rig.commit("c");
        band(&mut rig, Action::Command);
        rig.commit("d");
        rig.answered();
        // The Herdr prefix, from a key, from text and under the latch.
        rig.ui(|this, _, _| this.actions.herdr_prefix = true);
        rig.down("ctrl-b", false);
        rig.down("escape", false);
        // A window behind another one refuses a command.
        rig.cx.deactivate_window();
        rig.down("ctrl-b", false);
        rig.down("c", false);
        rig.cx.update(|window, _| window.activate_window());
        rig.frame();
        rig.commit("\u{2}");
        rig.commit("\u{1b}");
        band(&mut rig, Action::Control);
        rig.commit("b");
        rig.commit("z");
        rig.ui(|_, window, cx| window.blur(cx));
        rig.down("cmd-,", false);
        resume(&mut rig);
        rig.ui(|this, _, _| this.actions.herdr_prefix = false);
        // Picks in the menu bar, one of them refused.
        for name in ["split_right", "no_such_command"] {
            rig.ui(|this, window, cx| {
                this.native_command_action(&NativeCommand::named(name), window, cx);
            });
        }
        rig.leave()
    });
}

#[gpui::test]
fn the_taps_around_the_palettes_field_are_missed(cx: &mut TestAppContext) {
    let _turn = turn();
    let files = [
        "palette/field.rs",
        "palette/field_input.rs",
        "palette/field_view.rs",
        "palette/view.rs",
    ];
    prove(&files, &[], || {
        let mut rig = Rig::in_turn(cx, &h1());
        rig.events();
        rig.down("cmd-shift-p", false);
        rig.frame();
        let session = rig.view.update(rig.cx, |this, _| {
            let session = this.actions.palette.session.as_ref();
            session.map(|session| session.field.clone())
        });
        let field = session.unwrap_or_else(|| panic!("the palette is closed"));
        rig.edit_field(&field, false);
        rig.mark_in(&field, "x");
        rig.down("escape", false);
        rig.mark_in(&field, "x");
        rig.ui(|this, window, cx| this.close_palette(window, cx));
        rig.leave()
    });
}

#[gpui::test]
fn the_taps_around_the_find_field_are_missed(cx: &mut TestAppContext) {
    let _turn = turn();
    let elsewhere = [("find_view.rs", "@closing")];
    prove(&["find/field.rs", "find_view.rs"], &elsewhere, || {
        let peer = crate::find::peer::connect().unwrap_or_else(|e| panic!("peer: {e}"));
        let mut rig = Rig::with(cx, &h1(), peer);
        rig.events();
        rig.ui(|this, window, cx| this.open_find(window, cx));
        rig.frame();
        let field = rig.view.update(rig.cx, |this, _| {
            this.find.as_ref().map(|bar| bar.field.clone())
        });
        let field = field.unwrap_or_else(|| panic!("Find is closed"));
        rig.edit_field(&field, false);
        rig.mark_in(&field, "x");
        rig.down("escape", false);
        rig.mark_in(&field, "x");
        rig.ui(|this, window, cx| this.close_find(window, cx));
        rig.leave()
    });
}

impl Rig<'_> {
    /// UIKit sets marked text in `field`.
    pub(crate) fn mark_in<F: EntityInputHandler>(&mut self, field: &gpui::Entity<F>, text: &str) {
        self.cx.update(|window, cx| {
            field.update(cx, |field, cx| {
                field.replace_and_mark_text_in_range(None, text, None, window, cx);
            });
        });
        self.cx.run_until_parked();
    }

    /// A composition with a clause, its commit, a paste and a copy in `field`,
    /// which has the focus.
    /// `again`: UIKit asks for the clause once more after the paint, as it must
    /// for a field that answers only from what it painted.
    pub(crate) fn edit_field<F: EntityInputHandler>(
        &mut self,
        field: &gpui::Entity<F>,
        again: bool,
    ) {
        self.cx.update(|window, cx| {
            field.update(cx, |field, cx| {
                field.replace_and_mark_text_in_range(None, ROMAJI, Some(4..6), window, cx);
                field.bounds_for_range(4..6, Bounds::default(), window, cx);
            });
        });
        self.cx.run_until_parked();
        self.frame();
        self.cx.update(|window, cx| {
            field.update(cx, |field, cx| {
                if again {
                    field.bounds_for_range(4..6, Bounds::default(), window, cx);
                }
                field.replace_text_in_range(None, ROMAJI, window, cx);
            });
        });
        self.cx.run_until_parked();
        super::shows(ROMAJI);
        self.down("cmd-a", false);
        self.down("cmd-c", false);
        self.frame();
        self.down("cmd-v", false);
        self.frame();
    }
}

/// [`super::pulse`] alone sees a main thread that did not run.
#[gpui::test]
fn a_held_up_main_thread_is_a_stall(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    let stalls = |rig: &mut Rig| -> Vec<u64> {
        let taken = rig.tape.take().into_iter();
        taken
            .filter_map(|(_, event)| match event {
                Event::Stall { ms } => Some(ms),
                _ => None,
            })
            .collect()
    };
    let tick = |rig: &mut Rig| {
        rig.cx.executor().advance_clock(Duration::from_millis(34));
        rig.cx.run_until_parked();
    };
    tick(&mut rig);
    stalls(&mut rig);
    std::thread::sleep(Duration::from_millis(250));
    tick(&mut rig);
    let held = stalls(&mut rig);
    assert!(held.iter().any(|ms| *ms >= 200), "{held:?}");
    // The time the app was not on the screen is no stall.
    rig.ui(|this, _, cx| this.lifecycle(gpui::AppLifecyclePhase::Background, cx));
    std::thread::sleep(Duration::from_millis(250));
    tick(&mut rig);
    let away = stalls(&mut rig);
    assert!(away.iter().all(|ms| *ms < 200), "{away:?}");
}
