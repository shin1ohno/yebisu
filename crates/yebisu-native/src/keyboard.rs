//! Which keyboards the person has, and the one that is in use.
use crate::{Error, Result, photos::controller};
use objc2::{AnyThread, MainThreadMarker, rc::Retained};
use objc2_foundation::{NSLocale, NSString};
use objc2_ui_kit::{UITextInputMode, UIView};
use raw_window_handle::HasWindowHandle;

/// The most views that are looked at for the field with the focus.
const VIEWS: usize = 512;
/// The most keyboards that are read.
const KEYBOARDS: usize = 32;

/// The languages of the keyboards, as the tags that UIKit gives. A keyboard
/// for emoji has one too, which names no language.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keyboards {
    /// The one that the field with the focus uses.
    pub current: Option<String>,
    /// All that are turned on, in the person's order.
    pub all: Vec<String>,
}

/// Reads the keyboards; only on the main thread.
pub fn keyboards(window: &impl HasWindowHandle) -> Result<Keyboards> {
    let main = MainThreadMarker::new().ok_or(Error::NoWindow)?;
    let root = controller(window)?.view().ok_or(Error::NoWindow)?;
    let window = root.window();
    let current = focused(window.map_or(root, Retained::into_super))
        .and_then(|view| view.textInputMode())
        .and_then(|mode| language(&mode));
    let all = UITextInputMode::activeInputModes(main)
        .iter()
        .take(KEYBOARDS)
        .filter_map(|mode| language(&mode))
        .collect();
    Ok(Keyboards { current, all })
}

/// The English name of a language, such as "Japanese (Japan)".
pub fn name(language: &str) -> String {
    let english = NSLocale::initWithLocaleIdentifier(NSLocale::alloc(), &NSString::from_str("en"));
    english
        .localizedStringForLocaleIdentifier(&NSString::from_str(language))
        .to_string()
}

fn language(mode: &UITextInputMode) -> Option<String> {
    mode.primaryLanguage().map(|name| name.to_string())
}

/// UIKit has no call for the view with the focus.
fn focused(root: Retained<UIView>) -> Option<Retained<UIView>> {
    let mut left = vec![root];
    for _ in 0..VIEWS {
        let view = left.pop()?;
        if view.isFirstResponder() {
            return Some(view);
        }
        left.extend(view.subviews().iter().take(VIEWS));
    }
    None
}
