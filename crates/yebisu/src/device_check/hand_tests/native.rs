//! What UIKit and iPadOS themselves put between the hand and yebisu: the Edit menu of the
//! menu bar, the menu of a long press, a picture of the screen, and this iPad's key.
use super::ipad::{Ipad, Moment};
use crate::{
    device_check::{
        auto::key::tests::key_line,
        recorder::{pretend, says},
    },
    edit_menu::{self, Availability, EditAction, MenuPresenter, MenuToken},
    observation::Observation,
    settings::key_ops::{Failure, Owner, Provider},
};
use gpui::{
    AnyWindowHandle, ClipboardItem, Image, ImageFormat, KeyUpEvent, Keystroke, Pixels,
    PlatformInput, Point,
};
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
    mpsc::sync_channel,
};

/// The menu of a long press. It stands until yebisu takes it away or opens another.
#[derive(Default)]
struct LongPress(u64);

impl MenuPresenter for LongPress {
    fn publish(&mut self, _: AnyWindowHandle, _: Option<Availability>) {}
    fn present(&mut self, _: AnyWindowHandle, _: Point<Pixels>) -> Option<MenuToken> {
        self.0 += 1;
        Some(MenuToken::Recorded(self.0))
    }
    fn dismiss(&mut self, _: AnyWindowHandle, _: MenuToken) {}
    fn revoked(&self, _: AnyWindowHandle, token: MenuToken) -> Option<String> {
        (token != MenuToken::Recorded(self.0)).then(|| "Unknown".into())
    }
}

/// The key of this iPad. Its number says which one it is.
pub(super) struct OwnKey(AtomicU8);

impl OwnKey {
    /// The key is another one from now on.
    pub(super) fn replace(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

impl Provider for OwnKey {
    fn injected(&self) -> bool {
        true
    }
    fn supported(&self) -> bool {
        true
    }
    fn read_or_initialize(&self) -> Result<String, Failure> {
        let line = key_line(self.0.load(Ordering::SeqCst), "herdr-ipad");
        Ok(format!("restrict {line}"))
    }
    fn replace(&self) -> Result<String, Failure> {
        OwnKey::replace(self);
        self.read_or_initialize()
    }
}

thread_local! {
    /// The key that the settings show, for a fault that changes it.
    static KEY: std::cell::RefCell<Option<Arc<OwnKey>>> = const { std::cell::RefCell::new(None) };
}

/// The key that [`Ipad::has_a_key`] gave the iPad.
pub(super) fn own_key() -> Option<Arc<OwnKey>> {
    KEY.with_borrow(Clone::clone)
}

impl Ipad<'_> {
    /// UIKit shows its menu on a long press from now on.
    pub(super) fn has_edit_menus(&mut self) {
        self.app(|this, _, _| this.edit_menu.presenter = Box::<LongPress>::default());
    }

    /// What Copy and Paste look like in the Edit menu: UIKit dims what yebisu does not
    /// allow.
    pub(super) fn sees_the_edit_menu(&mut self) -> &'static str {
        self.bend(Moment::Looking);
        self.wait(33);
        self.edit_looks()
    }

    fn edit_looks(&mut self) -> &'static str {
        let allowed = self.app(|this, window, _| this.native_edit_availability(window));
        let allowed = allowed.unwrap_or_default();
        match (allowed.copy, allowed.paste) {
            (true, true) => "both_dark",
            (false, true) => "copy_dim",
            (true, false) => "paste_dim",
            (false, false) => "both_dim",
        }
    }

    /// A finger picks Copy or Paste in the menu bar's Edit.
    pub(super) fn picks_in_the_menu_bar(&mut self, action: EditAction) {
        self.picks(action, None);
    }

    /// A finger picks it in the menu of a long press. Whether that is there.
    pub(super) fn picks_in_the_long_press(&mut self, action: EditAction) -> bool {
        let token = self.app(|this, _, _| this.edit_menu.ticket.as_ref().map(|one| one.token));
        if token.is_some() {
            self.picks(action, token);
        }
        token.is_some()
    }

    /// UIKit calls nobody for a dimmed entry. Of another one herdr-uikit makes a key, down
    /// and up in one call and with no press behind it.
    fn picks(&mut self, action: EditAction, token: Option<MenuToken>) {
        self.moves();
        let (key, dims): (&str, [&str; 2]) = match action {
            EditAction::Copy => ("cmd-c", ["copy_dim", "both_dim"]),
            _ => ("cmd-v", ["paste_dim", "both_dim"]),
        };
        if dims.contains(&self.edit_looks()) {
            return;
        }
        uikit_makes(Some((action, token)));
        self.bend(Moment::Picking(action.entry()));
        let keystroke = Keystroke::parse(key).unwrap_or_else(|error| panic!("{error}"));
        self.key_down(&keystroke, false);
        self.dispatch(PlatformInput::KeyUp(KeyUpEvent { keystroke }));
        uikit_makes(None);
        self.bend(Moment::Picked(action.entry()));
        self.wait(100);
    }

    /// The top button and a volume button.
    pub(super) fn takes_a_picture(&mut self) {
        self.moves();
        says::screenshot();
        self.wait(300);
    }

    /// iPadOS opens the picture over the app, and the hand picks 「コピーして削除」.
    pub(super) fn copies_the_picture(&mut self) {
        let screen = self.app(|_, window, _| window.viewport_size());
        let (width, height) = (f32::from(screen.width), f32::from(screen.height));
        says::screen(width, height);
        let (width, height) = (width.round() as u32, height.round() as u32);
        self.away_for_a_moment(|ipad| {
            ipad.puts_an_image(width, height);
            says::copied_an_image();
            ipad.wait(1500);
        });
    }

    /// An image is on the pasteboard, and no text.
    pub(super) fn puts_an_image(&mut self, width: u32, height: u32) {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(width, height)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap_or_else(|error| panic!("{error}"));
        let image = Image::from_bytes(ImageFormat::Png, png.into_inner());
        self.app(|_, _, cx| cx.write_to_clipboard(ClipboardItem::new_image(&image)));
    }

    /// The settings have read the key, and its buttons can be used.
    pub(super) fn shows_its_key(&mut self) -> bool {
        self.app(|this, _, _| {
            let settings = this.settings.as_ref();
            settings.is_some_and(|settings| settings.keys.line().is_some())
        })
    }

    /// The Keychain holds a key, and the settings can show its public half.
    pub(super) fn has_a_key(&mut self) {
        let key = Arc::new(OwnKey(AtomicU8::new(1)));
        KEY.set(Some(key.clone()));
        let (record, records) = sync_channel(256);
        // A test may only see a key that is watched.
        std::thread::spawn(move || records.iter().for_each(drop));
        self.app(|this, _, _| {
            this.observation = Observation::injected(record);
            if let Some(settings) = &mut this.settings {
                settings.keys = Owner::new(key);
            }
        });
    }
}

/// yebisu does not notice that the running key is UIKit's command, and takes it for the
/// chord that it looks like.
pub(super) fn is_taken_for_a_chord(_: &mut Ipad<'_>) {
    #[cfg(not(target_os = "ios"))]
    edit_menu::PICKED.set(None);
}

/// The next key is the one that herdr-uikit makes of this command, or none.
#[cfg(not(target_os = "ios"))]
fn uikit_makes(command: Option<(EditAction, Option<MenuToken>)>) {
    edit_menu::PICKED.set(command);
    pretend::native_edit(command.is_some());
}
/// On iPadOS UIKit says so itself. These tests only compile there.
#[cfg(target_os = "ios")]
fn uikit_makes(_: Option<(EditAction, Option<MenuToken>)>) {
    let _ = (edit_menu::native_edit(), pretend::get());
}
