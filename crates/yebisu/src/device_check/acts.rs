//! What the app does itself for a gesture: opening a practice host, setting
//! an option, filling the pasteboard, running a check or one of its commands
//! (`acts_run`). Everything a practice host does belongs to `practice`.
//!
//! The owner's hosts and settings are only borrowed. A practice host is an
//! entry of the list in memory, never of the saved hosts' file; the options
//! are given back when the session ends or the app starts without it.
use super::{acts_fill, acts_run, guard, practice};
use crate::{
    Error, Result,
    actions::current_core_session,
    app::Smoke,
    core::DocRows,
    notifications::Route,
    settings::{Values, input_options::FIELDS},
    shell::HerdrKind,
    terminal_view::TerminalView,
};
use gpui::{ClipboardItem, Context, Image, ImageFormat};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    sync::{
        Arc, Weak,
        mpsc::{Receiver, sync_channel},
    },
    time::SystemTime,
};
use yebisu_check::catalog::Act;

/// Why the owner's own host takes no keys after a session: the hand may still
/// type, and a page lies over it.
const HELD: &str = "Tap the terminal to type";
/// Every option at once.
pub(super) const ALL: &str = "all";
/// Where a notification goes, as Settings names it.
const ROUTES: [(Route, &str); 3] = [
    (Route::Off, "off"),
    (Route::Toast, "toast"),
    (Route::System, "system"),
];
/// The largest side of a generated image.
const MAX_SIDE: u32 = 8192;

/// The attempt an act belongs to. Its checks and copies run on their own; one
/// that ends after the session moved on must not speak in a later attempt.
#[derive(Clone)]
pub(super) struct Turn {
    /// When the owner's turn began.
    pub(super) since: SystemTime,
    alive: Weak<()>,
    /// Where the attempt stands in the session's files; none in a test of a
    /// single act.
    pub(super) place: Option<Arc<super::auto::Place>>,
}

impl Turn {
    pub(super) fn new(since: SystemTime, alive: &Arc<()>) -> Self {
        Self {
            since,
            alive: Arc::downgrade(alive),
            place: None,
        }
    }
    pub(super) fn at(self, place: Option<Arc<super::auto::Place>>) -> Self {
        Self { place, ..self }
    }
    pub(super) fn over(&self) -> bool {
        self.alive.strong_count() == 0
    }
}

/// Answers once a picture is on the pasteboard, a command of yebisu ran, or iPadOS said
/// whether it does its part.
pub(super) type Copying = Receiver<Result<()>>;

/// The Herdr a practice host speaks, from its name (`h1`, `h1b`, `h2`, `h2b`).
pub(super) fn kind(host: &str) -> Result<HerdrKind> {
    if host.starts_with("h1") {
        Ok(HerdrKind::Herdr1)
    } else if host.starts_with("h2") {
        Ok(HerdrKind::Herdr2)
    } else {
        Err(Error::DeviceCheck(format!("no practice host {host}")))
    }
}

/// Why this build cannot do `act`, whatever the app's state. The vocabulary of
/// the catalog may be ahead of the app; such an act must never be skipped, or
/// what was seen would be right for the wrong reason.
pub(super) fn unable(act: &Act) -> Option<Error> {
    let what = match act {
        Act::Run { command, .. } if !acts_run::known(command) => {
            format!("yebisu has no command {command} to run by itself")
        }
        Act::CallBack { after_ms } if !(1000..=guard::LONGEST_CALL).contains(after_ms) => {
            format!("nobody is called back after {after_ms} ms")
        }
        Act::Fill { .. } | Act::CallBack { .. } | Act::StayHere => return None,
        Act::Select { host, .. } => return kind(host).err(),
        // The pixels of another size would fit, and the app would refuse it.
        Act::CopyImage { width, height, .. } if !is_size(*width, *height) => {
            format!("no image {width} x {height}")
        }
        host => return practice::unable(host).map(Error::from),
    };
    Some(Error::DeviceCheck(what))
}

fn is_size(width: u32, height: u32) -> bool {
    (1..=MAX_SIDE).contains(&width) && (1..=MAX_SIDE).contains(&height)
}

/// Does `act`, or says why it cannot. An act of a practice host that came
/// back here is one the host does not know.
pub(super) fn perform(
    app: &mut Smoke,
    act: &Act,
    turn: &Turn,
    cx: &mut Context<Smoke>,
) -> Result<Option<Copying>> {
    if let Some(error) = unable(act) {
        return Err(error);
    }
    match act {
        Act::Open { host, .. } => {
            open(app, host, turn, cx)?;
            acts_run::resume(cx);
        }
        Act::Set { option, value } => {
            let mut values = app.settings_values();
            set(&mut values, option, value)?;
            app.notifications.policy = values.notifications.clone();
            app.apply_settings(values.clone(), cx);
            if app.settings_values() != values {
                return Err(Error::DeviceCheck(format!("{option} was not applied")));
            }
        }
        Act::CopyText { text } => {
            super::recorder::shows(text);
            let item = ClipboardItem::new_string(text.clone());
            super::recorder::puts_on_the_pasteboard(|| cx.write_to_clipboard(item));
        }
        Act::CopyImage {
            width,
            height,
            noise,
            text,
        } => {
            if let Some(text) = text {
                super::recorder::shows(text);
            }
            let picture = Picture {
                width: *width,
                height: *height,
                noise: *noise,
            };
            return Ok(Some(copy_image(picture, text.clone(), turn.clone(), cx)));
        }
        Act::Run { command, after_ms } => {
            return Ok(Some(acts_run::start(command, *after_ms, turn, cx)));
        }
        Act::Auto { name } => super::auto::start(app, name, turn, cx)?,
        Act::Fill { field, text } => {
            return Ok(Some(acts_fill::fill(*field, text, turn, cx)?));
        }
        Act::Select { host, text } => {
            return Ok(Some(acts_fill::select(host, text, turn, cx)));
        }
        Act::CallBack { after_ms } => return Ok(Some(guard::call_back(*after_ms))),
        Act::StayHere => guard::stay(),
        other => return Err(Error::DeviceCheck(format!("no host did {}", name(other)))),
    }
    Ok(None)
}

/// What the app could not do, for the owner.
pub(super) fn undone(act: &Act) -> &'static str {
    match act {
        Act::Open { .. } => "練習用のホストを開けませんでした",
        Act::Set { .. } => "設定を変えられませんでした",
        Act::CopyText { .. } | Act::CopyImage { .. } => "クリップボードに入れられませんでした",
        Act::Auto { .. } => "アプリだけの確認を始められませんでした",
        Act::Run { .. } => "アプリの画面やコマンドを自動で開けませんでした",
        Act::Fill { .. } => "入力欄に文字を入れられませんでした",
        Act::Select { .. } => "端末の文字を自動で選べませんでした",
        Act::CallBack { .. } => {
            "通知で呼び戻せません。iPad の設定で yebisu の通知を許可してください"
        }
        _ => "練習用のホストが動きませんでした",
    }
}

/// The act as the catalog names it, without its arguments.
pub(super) fn name(act: &Act) -> String {
    serde_json::to_value(act)
        .ok()
        .and_then(|value| value["do"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Shows the host the way a tap on its row and Reconnect do, but dials it
/// alone: Reconnect would also dial the owner's own hosts. What the host's view then
/// asks of the owner, such as a tap before he types, stays.
pub(super) fn open(
    app: &mut Smoke,
    host: &str,
    turn: &Turn,
    cx: &mut Context<Smoke>,
) -> Result<()> {
    let kind = kind(host)?;
    let address = practice::address(host);
    list(app, &address);
    app.shell.hosts_sheet.close();
    acts_run::tidy(cx);
    acts_run::refocus(cx);
    // Its panes and its boot have the same names in every gesture, so an agent
    // would be pinned that nobody pinned.
    app.forget_sidebar_host(&address, cx);
    // Its config may name another prefix than the last time.
    app.actions.host_keys.read_again();
    // The app never dials a Herdr 1 again that spoke another version. A gesture
    // after one about that must not find the host as it was left there.
    let view = app.terminal_for(&address, kind);
    let stopped = view.is_some_and(|view| view.link.stop_reason.get().is_some());
    // A host that hangs, and one that yebisu must never have been connected to.
    let strange = practice::was_silent(host) || practice::is_away(host);
    if stopped || strange || kind == HerdrKind::Herdr2 && !at_start(app, host) {
        forget_view(app, &address, kind);
    }
    if kind == HerdrKind::Herdr2 && app.terminal_for(&address, kind).is_none() {
        open_anew(app, address, turn, cx);
        return Ok(());
    }
    let connected = app
        .terminal_for(&address, kind)
        .is_some_and(|view| view.live.connected);
    app.select_host_kind(&address, kind);
    if !connected {
        app.reset_redials();
        app.start_host_connection(address, cx);
    }
    cx.notify();
    Ok(())
}

/// Whether the app shows what a Herdr 2 host starts with. Which tab and pane is
/// in front is the app's own, so the host cannot give it back; and a core that
/// starts again, as after every document with another space, ends the
/// connection.
fn at_start(app: &Smoke, host: &str) -> bool {
    let view = app.terminal_for(&practice::address(host), HerdrKind::Herdr2);
    let session = view
        .filter(|view| view.live.connected)
        .and_then(current_core_session);
    let first = session.as_ref().and_then(|session| session.tabs.first());
    !practice::starts_again(host)
        && first.is_some_and(|tab| {
            // The direction of the next split is the app's own too.
            tab.active && tab.focused_pane == 0 && !tab.zoomed && !tab.vertical
        })
}

/// Dials a Herdr 2 host as for the first time: what the app saved of its tabs
/// goes first, off the UI thread.
fn open_anew(app: &mut Smoke, address: String, turn: &Turn, cx: &mut Context<Smoke>) {
    let (host, root) = (address.clone(), crate::core::workspace_root());
    let forget = cx
        .background_executor()
        .spawn(async move { crate::core::forget_host_layouts(root.as_deref(), &host) });
    let turn = turn.clone();
    app.reset_redials();
    cx.spawn(async move |weak, cx| {
        if let Err(error) = forget.await {
            tracing::warn!(%error, "a practice host's layout stays");
        }
        let _ = weak.update(cx, |app, cx| {
            if !turn.over() {
                app.select_host_kind(&address, HerdrKind::Herdr2);
                app.start_host_connection(address, cx);
                cx.notify();
            }
        });
    })
    .detach();
}

/// Takes the pins of practice agents out of the sidebar and its file.
pub(super) fn forget_pins(app: &mut Smoke, cx: &mut Context<Smoke>) {
    for address in practice::addresses() {
        app.forget_sidebar_host(&address, cx);
    }
}

/// Takes the tabs of Herdr 2 practice hosts that the app wrote down away again.
pub(super) fn forget_layouts(cx: &mut Context<Smoke>) {
    let root = crate::core::workspace_root();
    let forget = cx.background_executor().spawn(async move {
        for address in practice::addresses() {
            crate::core::forget_host_layouts(root.as_deref(), &address)?;
        }
        Ok::<_, Error>(())
    });
    cx.spawn(async move |_, _| {
        if let Err(error) = forget.await {
            tracing::warn!(%error, "a practice host's layout stays");
        }
    })
    .detach();
}

/// Gives a host a view of its own, as after a launch. Its link ends with the
/// old one.
fn forget_view(app: &mut Smoke, address: &str, kind: HerdrKind) {
    app.input_transition(|app| {
        if app.terminal.reconnect.target == address && app.terminal.herdr_kind() == kind {
            drop_shown(app);
        } else {
            match kind {
                HerdrKind::Herdr1 => app.board.hidden.remove(address),
                HerdrKind::Herdr2 => app.board.hidden_core.remove(address),
            };
        }
    });
}

/// Takes the terminal on the screen away; its link ends with it.
fn drop_shown(app: &mut Smoke) {
    app.handoff.cancel();
    app.handoff.selection = None;
    app.terminal.input.detach();
    let mut next = TerminalView::default();
    app.carry_terminal_settings(&mut next);
    app.terminal = next;
    app.board.selection = app.board.selection.wrapping_add(1);
}

/// Whether the host opened last is on the screen, or has refused this
/// version of the app, which is an answer too.
pub(super) fn shown(app: &Smoke, host: &str) -> bool {
    let live = &app.terminal.live;
    let refused = live.version_mismatch.get().is_some()
        || app
            .terminal
            .core
            .as_ref()
            .is_some_and(|core| core.ended() == Some(crate::core_redial::INCOMPATIBLE));
    let kind = app.terminal.herdr_kind();
    let current = practice::is_current(host, |mark| is_new(app, &app.terminal, kind, mark));
    // Until its config is read, a prefix of its own would be a plain key.
    let keys = &app.actions.host_keys;
    let keys_known = !app.actions.herdr_prefix || keys.is_read(&app.terminal);
    let here = app.terminal.open && app.terminal.reconnect.target == practice::address(host);
    if practice::is_away(host) {
        // Nobody answered, and the app says so.
        return here && !live.connected && super::recorder::gave_up(&app.terminal);
    }
    here && (live.connected && live.surface.is_some() && current && keys_known || refused)
}

/// The board of a Herdr 1 host: as it is drawn, or as the sidebar has it while
/// another host is on the screen, when no surface comes that could draw it.
fn board_of<'a>(
    app: &Smoke,
    view: &'a TerminalView,
) -> Option<&'a sheprd_client::protocol::ClientShellSnapshot> {
    if std::ptr::eq(view, &app.terminal) {
        view.live.snapshot.as_deref()
    } else {
        crate::board::snapshot(&view.live)
    }
}

/// Whether `view` has the state `mark` of its host or a later one, not what was
/// there before.
fn is_new(
    app: &Smoke,
    view: &TerminalView,
    kind: HerdrKind,
    (boot, version): &practice::Mark,
) -> bool {
    if kind == HerdrKind::Herdr1 {
        let board = board_of(app, view);
        return board.is_some_and(|board| board.boot_id == *boot && board.revision >= *version);
    }
    let doc = current_core_session(view).and_then(|session| session.doc);
    doc.is_some_and(|doc| doc.version >= *version)
}

/// Whether the app shows the spaces, tabs and panes that `act` arranged on a
/// host it is connected to. Any other act has nothing to wait for.
pub(super) fn arranged(app: &Smoke, act: &Act) -> bool {
    let Act::Arrange {
        host,
        spaces,
        tabs,
        panes,
        ..
    } = act
    else {
        return true;
    };
    let Ok(kind) = kind(host) else {
        return false;
    };
    let Some(view) = app.terminal_for(&practice::address(host), kind) else {
        // It shows once it is opened.
        return true;
    };
    if !practice::is_current(host, |mark| is_new(app, view, kind, mark)) {
        return false;
    }
    let wanted = [*spaces, *tabs, *panes].map(usize::from);
    let found = if kind == HerdrKind::Herdr1 {
        board_of(app, view).map(|board| {
            let space = board.focused_workspace_id.as_ref();
            let tab = board.focused_tab_id.as_ref();
            let tabs = board.tabs.iter();
            let panes = board.panes.iter();
            [
                board.workspaces.len(),
                tabs.filter(|one| Some(&one.workspace_id) == space).count(),
                panes.filter(|one| Some(&one.tab_id) == tab).count(),
            ]
        })
    } else {
        current_core_session(view).and_then(|session| {
            let tab = session.tabs.iter().find(|tab| tab.active)?;
            let spaces = match &session.doc.as_ref()?.state {
                DocRows::Readable(spaces) => spaces.len(),
                DocRows::Unreadable => return None,
            };
            Some([spaces, session.tabs.len(), tab.panes.len()])
        })
    };
    found == Some(wanted)
}

/// Puts a practice host into the host list, in memory. A reload of the saved
/// hosts drops it, so every poll asks again.
pub(super) fn list(app: &mut Smoke, address: &str) {
    if !app.setup.hosts.iter().any(|saved| saved == address) {
        app.setup.hosts.push(address.to_owned());
    }
}

/// The host the owner looks at, unless it is a practice host.
pub(super) fn owners_view(app: &Smoke) -> Option<(String, HerdrKind)> {
    let target = &app.terminal.reconnect.target;
    (app.terminal.open && practice::name(target).is_none())
        .then(|| (target.clone(), app.terminal.herdr_kind()))
}

/// The owner's host stays on the screen until a gesture opens another one. What
/// is typed on the setup page, to try the keyboard, is not meant for it.
pub(super) fn hold(app: &mut Smoke) {
    if app.terminal.open {
        app.input_transition(|app| app.terminal.input.hold_until_tap(HELD));
    }
}

/// Takes the practice hosts out of the app again and shows the owner's host
/// that was on the screen before, or the host list. It takes no input before a
/// tap.
pub(super) fn leave(
    app: &mut Smoke,
    owners: Option<&(String, HerdrKind)>,
    cx: &mut Context<Smoke>,
) {
    app.setup
        .hosts
        .retain(|host| practice::name(host).is_none());
    acts_run::tidy(cx);
    app.input_transition(|app| {
        if practice::name(&app.terminal.reconnect.target).is_some() {
            drop_shown(app);
        }
        app.board
            .hidden
            .retain(|host, _| practice::name(host).is_none());
        app.board
            .hidden_core
            .retain(|host, _| practice::name(host).is_none());
        if let Some((host, kind)) = owners
            && !app.terminal.open
            && app.terminal_for(host, *kind).is_some()
        {
            app.select_host_kind(host, *kind);
        }
        if app.terminal.open {
            app.terminal.input.hold_until_tap(HELD);
        }
    });
    for address in practice::addresses() {
        app.shell.herdr2.forget_host(&address);
    }
    forget_pins(app, cx);
    // After the views, whose workers would write them again.
    forget_layouts(cx);
    cx.notify();
}

/// Gives the owner's settings back, through the same path a change takes.
pub(super) fn restore(app: &mut Smoke, values: &Values, cx: &mut Context<Smoke>) {
    app.notifications.policy = values.notifications.clone();
    app.apply_settings(values.clone(), cx);
}

/// Sets one option by its name in the settings file, to a value as the file
/// writes it.
pub(super) fn set(values: &mut Values, option: &str, value: &Value) -> Result<()> {
    let refuse = || Error::DeviceCheck(format!("{option} cannot be {value}"));
    let flag = || value.as_bool().ok_or_else(refuse);
    match option {
        "board_hidden" => values.board_hidden = flag()?,
        "compact" => values.compact = flag()?,
        "copy_on_select" => values.copy_on_select = flag()?,
        "drag_select" => values.drag_select = flag()?,
        "terminal_priority" => values.terminal_priority = flag()?,
        "terminal_font_size" => {
            values.font.size = match value {
                Value::Null => None,
                size => Some(size.as_f64().ok_or_else(refuse)? as f32),
            }
        }
        "terminal_font_family" => {
            values.font.family = value.as_str().ok_or_else(refuse)?.to_owned();
        }
        "text_scale_percent" => {
            values.text_scale = value
                .as_u64()
                .and_then(crate::text_scale::TextScale::from_percent)
                .ok_or_else(refuse)?;
        }
        "notification_delivery" => {
            let named = |(_, name): &&(Route, &str)| value.as_str() == Some(name);
            let (route, _) = ROUTES.iter().find(named).ok_or_else(refuse)?;
            values.notifications.route = *route;
        }
        // What an app without a settings file starts with.
        ALL => {
            if value != "default" {
                return Err(refuse());
            }
            *values = Values::default();
        }
        "theme" => {
            let key = value.as_str().ok_or_else(refuse)?;
            values.theme = crate::theme_picker::Palette::from_key(key).map_err(|_| refuse())?;
        }
        _ => {
            let field = FIELDS
                .iter()
                .find(|field| field.key == option)
                .ok_or_else(|| Error::DeviceCheck(format!("no option {option}")))?;
            let on = match value.as_str() {
                Some(name) if name == field.on => true,
                Some(name) if name == field.off => false,
                _ => return Err(refuse()),
            };
            (field.set)(values, on);
        }
    }
    values.font.validate()
}

/// An option's value as [`set`] takes it.
pub(super) fn get(values: &Values, option: &str) -> Option<Value> {
    Some(match option {
        "board_hidden" => values.board_hidden.into(),
        "compact" => values.compact.into(),
        "copy_on_select" => values.copy_on_select.into(),
        "drag_select" => values.drag_select.into(),
        "terminal_priority" => values.terminal_priority.into(),
        "terminal_font_size" => values.font.size.into(),
        "terminal_font_family" => values.font.family.clone().into(),
        "text_scale_percent" => values.text_scale.percent().into(),
        "notification_delivery" => {
            let now = values.notifications.route;
            ROUTES.iter().find(|(route, _)| *route == now)?.1.into()
        }
        "theme" => values.theme.key().into(),
        _ => {
            let field = FIELDS.iter().find(|field| field.key == option)?;
            let on = (field.get)(values);
            if on { field.on } else { field.off }.into()
        }
    })
}

/// Gives these options their values from `owner` again.
pub(super) fn revert(
    app: &mut Smoke,
    options: &BTreeSet<String>,
    owner: &Values,
    cx: &mut Context<Smoke>,
) -> Result<()> {
    if options.contains(ALL) {
        restore(app, owner, cx);
        return Ok(());
    }
    let mut values = app.settings_values();
    for option in options {
        if let Some(value) = get(owner, option) {
            set(&mut values, option, &value)?;
        }
    }
    app.notifications.policy = values.notifications.clone();
    app.apply_settings(values, cx);
    Ok(())
}

/// A generated picture.
#[derive(Clone, Copy)]
pub(super) struct Picture {
    pub(super) width: u32,
    pub(super) height: u32,
    /// Random pixels, which no encoder makes smaller.
    pub(super) noise: bool,
}

/// Encodes the image off the UI thread; the pasteboard itself is UIKit's. A
/// text beside it is another form of the same copy.
fn copy_image(
    picture: Picture,
    text: Option<String>,
    turn: Turn,
    cx: &mut Context<Smoke>,
) -> Copying {
    let (sender, copying) = sync_channel(1);
    let work = cx
        .background_executor()
        .spawn(async move { encode(picture) });
    cx.spawn(async move |weak, cx| {
        let encoded = work.await;
        let _ = weak.update(cx, |_, cx| {
            if turn.over() {
                return;
            }
            let copied = encoded.map(|bytes| {
                let image = Image::from_bytes(ImageFormat::Png, bytes);
                let mut item = ClipboardItem::new_image(&image);
                let text = text.map(ClipboardItem::new_string);
                item.entries
                    .extend(text.into_iter().flat_map(|text| text.entries));
                super::recorder::puts_on_the_pasteboard(|| cx.write_to_clipboard(item));
            });
            let _ = sender.try_send(copied);
        });
    })
    .detach();
    copying
}

/// Stripes of three colours, so a picture that arrives turned, cut or empty
/// looks wrong; or noise, which is the same in every session.
pub(super) fn encode(picture: Picture) -> Result<Vec<u8>> {
    let Picture {
        width,
        height,
        noise,
    } = picture;
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let pixels = image::RgbImage::from_fn(width, height, |x, y| {
        if noise {
            // xorshift64
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let [red, green, blue, ..] = state.to_le_bytes();
            return image::Rgb([red, green, blue]);
        }
        image::Rgb(match (x * 3 / width, y * 2 / height) {
            (0, _) => [0xbf, 0x61, 0x6a],
            (1, 0) => [0xeb, 0xcb, 0x8b],
            (1, _) => [0x2e, 0x34, 0x40],
            _ => [0x88, 0xc0, 0xd0],
        })
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    pixels
        .write_to(&mut bytes, image::ImageFormat::Png)
        .map_err(|error| Error::DeviceCheck(format!("no picture: {error}")))?;
    Ok(bytes.into_inner())
}

#[cfg(test)]
#[path = "acts_tests.rs"]
pub(super) mod tests;
