//! Commands and sheets of yebisu that the app runs by itself for a gesture, and
//! taking away what one left open. Each is recorded as a synthetic key with the
//! command's name, so nothing it causes can count as the hand's.
use super::{
    acts::{Copying, Turn},
    acts_fill, recorder, tap,
};
use crate::{
    Error, Result,
    app::Smoke,
    palette::Entry,
    settings_pages::Page,
    shell::{add_host::SheetMode, footer::FooterItem},
};
use gpui::{
    AnyWindowHandle, App, Context, KeyUpEvent, Keystroke, OperatingSystem, PlatformInput, Window,
    WindowHandle,
};
use std::{sync::mpsc::sync_channel, time::Duration};
use yebisu_check::event::{Event, KeyPhase, Origin, Outcome};

/// What has no name in yebisu's command catalog.
const OWN: [&str; 20] = [
    // keep-sorted start
    "add_host",
    "close_hosts",
    "close_search",
    "edit_host",
    "focus_pane_1",
    "focus_pane_2",
    "focus_pane_3",
    "focus_pane_4",
    "focus_terminal",
    "hide_keyboard",
    "hosts",
    "hosts_screen",
    "link_card",
    "paste_image",
    "release_focus",
    "select_text_off",
    "select_text_on",
    "settings",
    "settings_end",
    "toggle_split_direction",
    // keep-sorted end
];

/// `key:ctrl-enter` sends this key through yebisu's own key handling.
const KEY: &str = "key:";
/// `open_from_sheet:h1b` opens a practice host while the Hosts sheet is over the
/// terminal on the screen.
const SHEET: &str = "open_from_sheet:";

/// `show_host:h1b` puts a host in front that is there already, connected or not, as
/// a tap on its row does, and dials nothing.
const SHOW: &str = "show_host:";
/// `settings:input` opens the settings at a page, or turns the page while they are
/// open.
const PAGE: &str = "settings:";

fn page(name: &str) -> Option<Page> {
    Page::ALL.into_iter().find(|page| page.id() == name)
}

/// Whether yebisu has a command or a sheet of this name that runs without a
/// hand.
pub(super) fn known(command: &str) -> bool {
    if let Some(key) = command.strip_prefix(KEY) {
        return keystroke(key).is_ok();
    }
    if let Some(host) = command.strip_prefix(SHEET) {
        return super::acts::kind(host).is_ok();
    }
    if let Some(host) = command.strip_prefix(SHOW) {
        return super::acts::kind(host).is_ok();
    }
    if let Some(name) = command.strip_prefix(PAGE) {
        return page(name).is_some();
    }
    OWN.contains(&command) || named(command).is_some()
}

fn named(command: &str) -> Option<sheprd_commands::Command> {
    let info = sheprd_commands::COMMANDS
        .iter()
        .find(|info| info.name == command)?;
    crate::actions::supported(info.command).then_some(info.command)
}

/// The owner's setting that `command` changes, as the settings file names it.
pub(super) fn sets(command: &str) -> Option<&'static str> {
    use sheprd_commands::Command::*;
    match named(command)? {
        ToggleSidebar => Some("board_hidden"),
        IncreaseFontSize | DecreaseFontSize | ResetFontSize => Some("text_scale_percent"),
        _ => None,
    }
}

/// Runs `command` after `after_ms`, unless the attempt has ended by then. The
/// answer comes once it ran; a command that yebisu refuses is an error, because
/// the gesture would look at something else.
pub(super) fn start(command: &str, after_ms: u64, turn: &Turn, cx: &mut Context<Smoke>) -> Copying {
    if command == "link_card" {
        return acts_fill::link_card(after_ms, turn, cx);
    }
    let (sender, ran) = sync_channel(1);
    let (command, turn) = (command.to_owned(), turn.clone());
    cx.spawn(async move |_, cx| {
        if after_ms > 0 {
            let wait = Duration::from_millis(after_ms);
            cx.background_executor().timer(wait).await;
        }
        cx.update(|cx| {
            if turn.over() {
                return;
            }
            let refused = || Err(Error::DeviceCheck("yebisu has no window".into()));
            if let Some(key) = command.strip_prefix(KEY) {
                let _ = sender.try_send(
                    window(cx).map_or_else(refused, |window| press(window.into(), key, cx)),
                );
                return;
            }
            let done = window(cx).map_or_else(refused, |window| {
                let done =
                    window.update(cx, |app, window, cx| run(app, &command, &turn, window, cx));
                done.map_err(|error| Error::DeviceCheck(error.to_string()))?
            });
            let _ = sender.try_send(done);
        });
    })
    .detach();
    ran
}

/// Selects a printed text ([`acts_fill::select`]), which needs the window.
pub(super) fn select(host: &str, text: &str, turn: &Turn, cx: &mut Context<Smoke>) -> Copying {
    let (sender, done) = sync_channel(1);
    let (host, text, turn) = (host.to_owned(), text.to_owned(), turn.clone());
    cx.defer(move |cx| {
        if turn.over() {
            return;
        }
        said("select");
        let selected = window(cx).map(|window| {
            let select = window.update(cx, |app, window, cx| {
                acts_fill::select(app, &host, &text, window, cx)
            });
            select.map_err(|error| Error::DeviceCheck(error.to_string()))?
        });
        let none = || Err(Error::DeviceCheck("yebisu has no window".into()));
        let _ = sender.try_send(selected.unwrap_or_else(none));
    });
    done
}

/// Sends a key that no hand pressed, down and up, the way a key event of UIKit
/// comes in. The recorder marks it as synthetic.
fn press(window: AnyWindowHandle, key: &str, cx: &mut App) -> Result<()> {
    let keystroke = keystroke(key)?;
    let sent = window.update(cx, |_, window, cx| {
        recorder::by_the_app(|| {
            window.dispatch_keystroke(keystroke.clone(), cx);
        });
        recorder::by_the_app(|| {
            let up = PlatformInput::KeyUp(KeyUpEvent { keystroke });
            window.dispatch_event(up, cx);
        });
    });
    sent.map_err(|error| Error::DeviceCheck(error.to_string()))
}

fn keystroke(key: &str) -> Result<Keystroke> {
    let parsed = Keystroke::parse_with_os(key, OperatingSystem::Ios)
        .map_err(|error| Error::DeviceCheck(error.to_string()))?;
    if parsed.key.is_empty() {
        return Err(Error::DeviceCheck("a key without a name".into()));
    }
    Ok(parsed)
}

/// yebisu's window; it has one (docs/device-session.md).
pub(super) fn window(cx: &App) -> Option<WindowHandle<Smoke>> {
    let mut windows = cx.windows().into_iter();
    windows.find_map(|window| window.downcast::<Smoke>())
}

/// The app itself does `command` now.
pub(super) fn said(command: &str) {
    tap::record(|| Event::Key {
        phase: KeyPhase::Down,
        chord: "run".into(),
        origin: Origin::Synthetic,
        outcome: Outcome::Command(command.to_owned()),
        usage: None,
        characters: None,
    });
}

/// Takes what iPadOS or yebisu's own field holds the input with away, so that a
/// gesture finds the terminal as after a launch.
fn close_search(app: &mut Smoke) -> Result<bool> {
    app.dismiss_search()
        .map_err(|error| Error::DeviceCheck(error.reason().into()))
}

/// Does what the … menu's entry does, and only when it has to.
fn select_text(app: &mut Smoke, on: bool) -> bool {
    if app.handoff.select_mode != on {
        app.toggle_selection();
    }
    app.handoff.select_mode == on
}

fn show_host(app: &mut Smoke, host: &str) -> Result<bool> {
    let kind = super::acts::kind(host)?;
    let address = super::practice::address(host);
    if app.terminal_for(&address, kind).is_none() {
        return Err(Error::DeviceCheck(format!("{host} was not opened yet")));
    }
    app.select_host_kind(&address, kind);
    app.shell.sidebar.reveal_host(&address);
    Ok(app.terminal.open && app.terminal.reconnect.target == address)
}

fn settings_page(
    app: &mut Smoke,
    name: &str,
    window: &mut Window,
    cx: &mut Context<Smoke>,
) -> bool {
    let Some(page) = page(name) else {
        return false;
    };
    if !app.settings_modal {
        app.begin_settings_modal(window, cx);
    }
    app.show_settings_page(page, cx);
    app.settings_modal && app.settings_page == page
}

fn run(
    app: &mut Smoke,
    command: &str,
    turn: &Turn,
    window: &mut Window,
    cx: &mut Context<Smoke>,
) -> Result<()> {
    said(command);
    let opened = match command {
        "settings" => {
            app.begin_settings_modal(window, cx);
            app.settings_modal
        }
        "add_host" => {
            app.hosts_open_add(SheetMode::Add, "", cx);
            app.shell.hosts_sheet.add.is_some()
        }
        "edit_host" => {
            let host = app.terminal.reconnect.target.clone();
            app.hosts_open_add(SheetMode::Edit, &host, cx);
            app.shell.hosts_sheet.add.is_some()
        }
        "hosts" => {
            app.footer_tap(FooterItem::Hosts, window, cx);
            app.shell.hosts_sheet.list_open
        }
        "close_hosts" => {
            app.hosts_close(cx);
            !app.shell.hosts_sheet.visible()
        }
        "close_search" => close_search(app)?,
        "hosts_screen" => {
            app.return_to_keys_and_hosts(window, cx);
            !app.terminal.open
        }
        "hide_keyboard" => {
            // Afterwards the terminal still has yebisu's focus, as when the
            // keyboard's own key hides it.
            window.dismiss_virtual_keyboard();
            cx.notify();
            return Ok(());
        }
        "paste_image" => {
            app.start_paste(true, cx);
            true
        }
        "select_text_on" => select_text(app, true),
        "select_text_off" => select_text(app, false),
        "settings_end" => {
            let page = app.shell.indicators.settings_content.handle();
            page.scroll_to_bottom();
            app.settings_modal
        }
        "toggle_split_direction" => {
            app.try_core_command(crate::core::Command::Orientation)?;
            true
        }
        "release_focus" => {
            window.blur(cx);
            true
        }
        "focus_terminal" => {
            app.terminal_focus.focus(window, cx);
            app.terminal.open
        }
        command if command.starts_with(SHOW) => {
            show_host(app, command.strip_prefix(SHOW).unwrap_or_default())?
        }
        command if command.starts_with(PAGE) => {
            let name = command.strip_prefix(PAGE).unwrap_or_default();
            settings_page(app, name, window, cx)
        }
        command if command.starts_with(SHEET) => {
            let host = command.strip_prefix(SHEET).unwrap_or_default();
            open_from_sheet(app, host, turn, cx)?;
            true
        }
        command => match (named(command), command.strip_prefix("focus_pane_")) {
            (Some(sheprd_commands::Command::Find), _) => {
                app.open_find(window, cx);
                app.find.is_some()
            }
            (Some(sheprd_commands::Command::Palette), _) => {
                app.toggle_palette_from(window, cx, Entry::Overflow)?;
                true
            }
            (Some(command), _) => {
                app.run_command(command, cx)?;
                true
            }
            (None, number) => {
                let pane = number.and_then(|number| number.parse::<usize>().ok());
                focus_pane(app, pane.unwrap_or_default())?;
                true
            }
        },
    };
    window.notify_text_input_changed(&app.terminal_focus);
    cx.notify();
    if !opened {
        return Err(Error::DeviceCheck(format!("{command} did not open")));
    }
    Ok(())
}

/// The Hosts sheet comes up over the terminal, which takes its text input away,
/// and the host is opened from there. The sheet's own button signs in over SSH,
/// which a practice host has not, and dials every saved host with it.
fn open_from_sheet(
    app: &mut Smoke,
    host: &str,
    turn: &Turn,
    cx: &mut Context<Smoke>,
) -> Result<()> {
    if !app.terminal.open {
        return Err(Error::DeviceCheck("no terminal is under the sheet".into()));
    }
    app.open_hosts(cx);
    super::acts::open(app, host, turn, cx)
}

/// Focuses a pane of a Herdr 2 tab by its number; on Herdr 1 another controller
/// does that (`focus_pane`).
fn focus_pane(app: &mut Smoke, number: usize) -> Result<()> {
    let tabs = app.core_tabs();
    let panes = tabs
        .iter()
        .find(|tab| tab.active)
        .map(|tab| tab.panes.len());
    let index = number.checked_sub(1);
    let index = index.filter(|index| panes.is_some_and(|panes| *index < panes));
    let index = index.ok_or_else(|| Error::DeviceCheck(format!("no pane {number} here")))?;
    app.try_core_command(crate::core::Command::Focus(index))
}

/// Text input that stayed paused, because the gesture before threw a composition away or
/// closed a field under the hand, goes on as after a tap on the terminal. Only for the
/// beginning of a gesture: whether yebisu itself lets it go on is what others look at.
pub(super) fn resume(cx: &mut Context<Smoke>) {
    cx.defer(|cx| {
        let Some(window) = window(cx) else {
            return;
        };
        let _ = window.update(cx, |app, window, cx| {
            let input = &app.terminal.input;
            if app.terminal.open && (input.requires_gesture() || input.held_until_tap().is_some()) {
                app.terminal.input.fresh_gesture();
                window.request_virtual_keyboard();
                cx.notify();
            }
        });
    });
}

/// Gives the terminal the focus that a gesture took from it, as a switch to its
/// host does.
pub(super) fn refocus(cx: &mut Context<Smoke>) {
    cx.defer(|cx| {
        let Some(window) = window(cx) else {
            return;
        };
        let _ = window.update(cx, |app, window, cx| {
            if app.terminal.open && !app.terminal_focus.is_focused(window) {
                app.terminal.needs_focus = true;
                app.terminal.restore_keys = true;
                cx.notify();
            }
        });
    });
}

/// Closes what a gesture left open over the terminal, once the app has time for
/// it, iPadOS's own edit menu and search field among it.
pub(super) fn tidy(cx: &mut Context<Smoke>) {
    cx.defer(|cx| {
        let Some(window) = window(cx) else {
            return;
        };
        let _ = window.update(cx, |app, window, cx| {
            app.dismiss_edit_menu(window);
            if app.search_open()
                && let Err(error) = close_search(app)
            {
                tracing::warn!(%error, "the search panel stays");
            }
            app.end_settings_modal(window, cx);
            app.shell.hosts_sheet.close();
            if app.forward_sheet_open() {
                app.close_forward_sheet(window, cx);
            }
            if app.new_space_open() {
                app.close_new_space(window, cx);
            }
            app.shell.sidebar.close_menus();
            app.dismiss_rail_menu();
            app.url_card_key("escape", cx);
            if app.actions.palette.is_open() {
                app.close_palette(window, cx);
            }
            if app.find.is_some() {
                app.close_find(window, cx);
            }
            if app.rename_open() {
                app.dismiss_rename("");
            }
            let panes = &mut app.shell.panes;
            (panes.close, panes.resize, panes.drag) = (None, None, None);
            if app.handoff.select_mode {
                app.toggle_selection();
            }
            cx.notify();
        });
    });
}

#[cfg(test)]
#[path = "acts_run_tests.rs"]
pub(super) mod tests;
