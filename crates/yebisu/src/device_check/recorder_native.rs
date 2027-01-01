//! What only UIKit knows: who has the keys, the input language, where the
//! software keyboard, the terminal keys above it and the native fields are, how
//! many of its edit menus are on the screen, and what is attached.
//!
//! Everything comes from public properties of the app's own views, read on the
//! main thread; nothing is set. herdr-uikit hands a device build the text
//! client, its edit menu's status and the window's sizes, and only a Simulator
//! build the rest, so yebisu reads the rest from the views itself. No Linux test
//! shows that UIKit answers like this: docs/device-session.md lists what the
//! first run on a Simulator or an iPad has to confirm.
use super::{State, parts, tap, with};
use gpui::AnyWindowHandle;
use serde_json::json;
use std::time::{Duration, Instant};
use yebisu_check::event::{Rect, Size};

/// The language key and an attached mouse draw no frame, so they are looked for
/// this often.
const AGAIN: Duration = Duration::from_millis(100);

/// A native text field of herdr-uikit.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct NativeField {
    pub(crate) text: String,
    /// The marked text and where it begins in the field, in UTF-16.
    pub(crate) marked: Option<(String, usize)>,
    pub(crate) selected: Option<(usize, usize)>,
    /// In the window, in points.
    pub(crate) place: Rect,
}

/// A terminal key above the software keyboard.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct NativeKey {
    pub(crate) id: String,
    /// The word it shows, and whether UIKit had room for all of it; none on a
    /// key with a symbol.
    pub(crate) title: Option<(String, bool)>,
    /// Drawn latched.
    pub(crate) on: bool,
    pub(crate) place: Rect,
}

/// One look at UIKit. What it did not answer is missing.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Sample {
    pub(crate) screen: Option<Size>,
    /// The class of the first responder, if there is one.
    pub(crate) responder: Option<String>,
    pub(crate) client: Option<u64>,
    pub(crate) language: Option<String>,
    /// From the keyboard layout guide, which follows an undocked and a floating
    /// keyboard too.
    pub(crate) keyboard: Option<Rect>,
    pub(crate) edit_menus: Option<usize>,
    pub(crate) pointer: Option<bool>,
    pub(crate) search: Option<NativeField>,
    pub(crate) inline: Option<NativeField>,
    /// The key row, with its views that have an identifier.
    pub(crate) key_row: Option<(Rect, Vec<NativeKey>)>,
    /// What the text input puts into the keyboard's own shortcuts bar
    /// (`inputAssistantItem`): its groups, and the items in them.
    pub(crate) assistant: Option<(usize, usize)>,
    /// The corner that UIKit keeps free for iPadOS's window buttons.
    pub(crate) controls: Option<Rect>,
    /// The buttons of the search panel, by their part's name.
    pub(crate) buttons: Vec<(&'static str, Rect)>,
    /// How UIKit shows the panel that lies over the app, and whether it goes. The search
    /// panel is one, and the field that renames a tab.
    pub(crate) panel: Option<(&'static str, bool)>,
}

/// What the identifier of a key begins with (`key_band::bar::bar_id`).
const KEYS: &str = "key-bar-";

/// yebisu's name for the class of a view.
pub(super) fn named(class: &str) -> &'static str {
    const NAMES: [(&str, &str); 4] = [
        ("GPUITextInputView", "text"),
        ("GPUIView", "drawing"),
        ("NativeSearchField", "search"),
        ("NativeInlineField", "inline"),
    ];
    NAMES
        .iter()
        .find(|(part, _)| class.contains(part))
        .map_or("other", |(_, name)| name)
}

/// A `UIModalPresentationStyle` by its name.
#[cfg(any(test, target_os = "ios"))]
pub(super) fn style(style: isize) -> &'static str {
    match style {
        0 | 5 => "full_screen",
        1 => "page_sheet",
        2 => "form_sheet",
        7 => "popover",
        _ => "other",
    }
}

/// Whether a view of this class is part of UIKit's edit menu. The Simulator's QA
/// has the same test (`edit_menu_trace`), which no build for an iPad has.
#[cfg(any(test, target_os = "ios"))]
pub(super) fn is_edit_menu(class: &str) -> bool {
    class.starts_with("_UIEditMenu")
}

#[derive(Default)]
pub(super) struct Native {
    pub(super) last: Sample,
    at: Option<Instant>,
}

impl Native {
    pub(super) fn responder(&self) -> Option<&'static str> {
        self.last.responder.as_deref().map(named)
    }
}

/// Looks at UIKit, at most every [`AGAIN`] between frames and at every frame.
/// Outside `with`, because UIKit may call back into the app.
pub(super) fn look(window: AnyWindowHandle, frame: bool) {
    let now = tap::now();
    let due = with(|state| {
        let at = state.native.at;
        // While a finger is down a menu of UIKit's must not come and go unseen.
        frame || state.touches() || at.is_none_or(|at| now.duration_since(at) >= AGAIN)
    });
    if due != Some(true) {
        return;
    }
    let Some(sample) = read(window) else { return };
    with(|state| {
        state.native.at = Some(now);
        if state.native.last != sample {
            state.native.last = sample;
            state.place_native_parts();
            state.native_facts();
        }
    });
}

impl State {
    /// What of it lasts, at once: UIKit changes it without a frame of yebisu's.
    pub(super) fn native_facts(&mut self) {
        let sample = &self.native.last;
        let (groups, items) = sample.assistant.unzip();
        let panel = sample.panel.filter(|_| sample.search.is_some());
        let (style, going) = panel.unzip();
        let keys = sample.key_row.as_ref().map(|(_, keys)| {
            let keys = keys.iter().filter(|key| key.id.starts_with(KEYS));
            keys.count()
        });
        let facts = [
            ("mode.key_row", json!(keys)),
            ("mode.native_menus", json!(sample.edit_menus)),
            ("mode.assistant.groups", json!(groups)),
            ("mode.assistant.items", json!(items)),
            ("search.style", json!(style)),
            ("search.going", json!(going)),
        ];
        self.facts(facts.map(|(name, fact)| (name.to_owned(), fact)).into());
    }

    fn place_native_parts(&mut self) {
        let sample = self.native.last.clone();
        let of = |name: &str, words, rect| parts::Found {
            name: name.to_owned(),
            words,
            on: None,
            rect,
            fits: true,
        };
        let mut found = Vec::new();
        if let Some(field) = &sample.search {
            let text = parts::words::typed(yebisu_check::event::Field::Search, &field.text);
            found.push(of("search.field", text, field.place));
        }
        if let Some(corner) = sample.controls {
            found.push(of("window_controls", parts::words::none(), corner));
        }
        for (name, rect) in &sample.buttons {
            found.push(of(name, parts::words::none(), *rect));
        }
        if let Some((row, keys)) = &sample.key_row {
            for key in keys {
                // UIKit's own views inside a key have names too, such as the
                // one of the symbol they show.
                let Some(name) = key.id.strip_prefix(KEYS) else {
                    continue;
                };
                let (title, fits) = key.title.clone().unzip();
                found.push(parts::Found {
                    on: Some(key.on),
                    fits: fits.unwrap_or(true),
                    ..of(
                        &format!("key_row:{name}"),
                        title.map_or_else(parts::words::none, parts::words::own),
                        key.place,
                    )
                });
            }
            found.push(of("key_row", parts::words::none(), *row));
        }
        self.native_parts(found);
    }
}

#[cfg(target_os = "ios")]
pub(super) use uikit::point;
#[cfg(target_os = "ios")]
use uikit::read;

/// Off iOS a test says what UIKit would answer.
#[cfg(not(target_os = "ios"))]
fn read(_: AnyWindowHandle) -> Option<Sample> {
    #[cfg(test)]
    return pretend::get();
    #[cfg(not(test))]
    None
}

#[cfg(all(test, not(target_os = "ios")))]
pub(crate) mod pretend {
    use super::Sample;
    use std::cell::RefCell;

    thread_local! {
        static SAMPLE: RefCell<Option<Sample>> = const { RefCell::new(None) };
    }

    pub(super) fn get() -> Option<Sample> {
        SAMPLE.with_borrow(Clone::clone)
    }

    /// What UIKit answers from now on.
    pub(crate) fn uikit(sample: Option<Sample>) {
        SAMPLE.set(sample);
    }
}

#[cfg(target_os = "ios")]
mod uikit {
    #![allow(
        unsafe_code,
        reason = "reads public UIKit properties through Objective-C on the main thread"
    )]
    use super::{super::observer, NativeField, NativeKey, Sample};
    use gpui::AnyWindowHandle;
    use objc2::{
        MainThreadMarker, Message, class, msg_send,
        rc::Retained,
        runtime::{AnyClass, AnyObject},
        sel,
    };
    use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString};
    use yebisu_check::event::{Rect, Size};

    /// More views than any of yebisu's windows has.
    const MOST: usize = 4000;

    type View = Retained<AnyObject>;

    /// `view` and all below it, with their class names.
    fn collect(view: &AnyObject, found: &mut Vec<(String, View)>) {
        if found.len() >= MOST {
            return;
        }
        let name = view.class().name().to_string_lossy().into_owned();
        found.push((name, view.retain()));
        // SAFETY: every object here is a UIView; `subviews` is an NSArray of
        // UIViews, read on the main thread.
        let below: Retained<NSArray<AnyObject>> = unsafe { msg_send![view, subviews] };
        for view in below {
            collect(&view, found);
        }
    }

    fn rect(rect: NSRect) -> Rect {
        Rect {
            x: rect.origin.x as f32,
            y: rect.origin.y as f32,
            w: rect.size.width as f32,
            h: rect.size.height as f32,
        }
    }

    /// The coordinates of the screen that `canvas` is on.
    fn space(canvas: &AnyObject) -> Option<View> {
        // SAFETY: nullable getters of UIView and UIWindow and one of UIScreen, on the
        // main thread.
        unsafe {
            let home: Option<View> = msg_send![canvas, window];
            let screen: Option<View> = msg_send![&*home?, screen];
            Some(msg_send![&*screen?, coordinateSpace])
        }
    }

    /// The point `at` of `view`, in the points of `canvas`, on the same way as
    /// [`place`]: between two views UIKit converts only inside one window.
    pub(in super::super) fn point(
        view: &AnyObject,
        canvas: &AnyObject,
        at: NSPoint,
    ) -> Option<NSPoint> {
        let space = space(canvas)?;
        // SAFETY: both are UIViews on the main thread, and UIKit's conversion takes a
        // point and a coordinate space.
        unsafe {
            let on_screen: NSPoint = msg_send![view, convertPoint: at, toCoordinateSpace: &*space];
            Some(msg_send![canvas, convertPoint: on_screen, fromCoordinateSpace: &*space])
        }
    }

    /// Where `view` is, in the points of `canvas`, which fills the app's
    /// window. Through the screen, because the keyboard's views are in a window
    /// of their own. `None` for a view that is in no window or hidden.
    fn place(view: &AnyObject, canvas: &AnyObject) -> Option<Rect> {
        // SAFETY: both are UIViews on the main thread; `window`, `screen` and
        // `coordinateSpace` are plain getters, and UIKit's conversion takes a
        // rectangle and that coordinate space.
        unsafe {
            let window: Option<View> = msg_send![view, window];
            window?;
            let hidden: bool = msg_send![view, isHidden];
            if hidden {
                return None;
            }
            let space = space(canvas)?;
            let bounds: NSRect = msg_send![view, bounds];
            let on_screen: NSRect =
                msg_send![view, convertRect: bounds, toCoordinateSpace: &*space];
            let here: NSRect =
                msg_send![canvas, convertRect: on_screen, fromCoordinateSpace: &*space];
            Some(rect(here)).filter(|rect| !rect.is_empty())
        }
    }

    fn text(object: Option<Retained<NSString>>) -> Option<String> {
        object.map(|text| text.to_string())
    }

    /// A UITextField's text, marked text and selection.
    fn field(view: &AnyObject, canvas: &AnyObject) -> Option<NativeField> {
        let place = place(view, canvas)?;
        // SAFETY: the caller found a UITextField subclass, which adopts
        // UITextInput. Ranges and positions are the field's own, used at once.
        unsafe {
            let start: View = msg_send![view, beginningOfDocument];
            let from_start = |position: &AnyObject| -> usize {
                let offset: isize =
                    msg_send![view, offsetFromPosition: &*start, toPosition: position];
                usize::try_from(offset).unwrap_or(0)
            };
            let ends = |range: &AnyObject| -> (usize, usize) {
                let (from, to): (View, View) = (msg_send![range, start], msg_send![range, end]);
                (from_start(&from), from_start(&to))
            };
            let marked: Option<View> = msg_send![view, markedTextRange];
            let marked = marked.and_then(|range| {
                let inside: Option<Retained<NSString>> = msg_send![view, textInRange: &*range];
                let inside = text(inside).filter(|text| !text.is_empty())?;
                Some((inside, ends(&range).0))
            });
            let selected: Option<View> = msg_send![view, selectedTextRange];
            Some(NativeField {
                text: text(msg_send![view, text]).unwrap_or_default(),
                marked,
                selected: selected.map(|range| ends(&range)),
                place,
            })
        }
    }

    /// The word on a key, and whether its label is as wide as the word needs.
    fn title(key: &AnyObject) -> Option<(String, bool)> {
        let mut views = Vec::new();
        collect(key, &mut views);
        let (_, label) = views.iter().find(|(name, _)| name.contains("Label"))?;
        // SAFETY: a UILabel's nullable text, and two sizes of every UIView, read
        // on the main thread.
        unsafe {
            let text = text(msg_send![&**label, text]).filter(|text| !text.is_empty())?;
            let needs: NSSize = msg_send![&**label, intrinsicContentSize];
            let has: NSRect = msg_send![&**label, bounds];
            Some((text, needs.width <= has.size.width + 0.5))
        }
    }

    /// The keys of the row: its views with an identifier.
    fn keys(row: &AnyObject, canvas: &AnyObject) -> Vec<NativeKey> {
        let mut views = Vec::new();
        collect(row, &mut views);
        let keys = views.iter().skip(1).filter_map(|(_, view)| {
            // SAFETY: `accessibilityIdentifier` is a getter of every UIView;
            // `isSelected` is asked of those that answer it.
            let (id, on) = unsafe {
                let id: Option<Retained<NSString>> = msg_send![&**view, accessibilityIdentifier];
                let knows: bool = msg_send![&**view, respondsToSelector: sel!(isSelected)];
                (text(id), knows && msg_send![&**view, isSelected])
            };
            Some(NativeKey {
                title: title(view),
                id: id.filter(|id| !id.is_empty())?,
                on,
                place: place(view, canvas)?,
            })
        });
        keys.collect()
    }

    /// As far as UIKit moves content aside, and down, to clear the window buttons. It
    /// draws them in another process, so nothing tells more. Without them it still keeps
    /// a few points for the round corner, which are none.
    fn controls(canvas: &AnyObject) -> Option<Rect> {
        use objc2_ui_kit::{UIView, UIViewLayoutRegion, UIViewLayoutRegionAdaptivityAxis as Axis};
        const CORNER: f64 = 20.0;
        let view = canvas.downcast_ref::<UIView>()?;
        let insets = |axis| {
            let region = UIViewLayoutRegion::safeAreaLayoutRegionWithCornerAdaptation(axis);
            view.edgeInsetsForLayoutRegion(&region)
        };
        let (aside, down) = (insets(Axis::Horizontal), insets(Axis::Vertical));
        let kept = aside.left - view.safeAreaInsets().left;
        (kept > CORNER && down.top > 0.0).then_some(Rect {
            x: 0.0,
            y: 0.0,
            w: aside.left as f32,
            h: down.top as f32,
        })
    }

    /// The two buttons of the search panel, by the names that herdr-uikit gives them.
    fn buttons(views: &[(String, View)], canvas: &AnyObject) -> Vec<(&'static str, Rect)> {
        const NAMES: [(&str, &str); 2] = [
            ("native-search-cancel", "search.cancel"),
            ("native-search-clear", "search.clear"),
        ];
        let named = views.iter().filter_map(|(_, view)| {
            // SAFETY: `accessibilityIdentifier` is a getter of every UIView.
            let id: Option<Retained<NSString>> =
                unsafe { msg_send![&**view, accessibilityIdentifier] };
            let id = text(id)?;
            let (_, name) = NAMES.iter().find(|(known, _)| *known == id)?;
            Some((*name, place(view, canvas)?))
        });
        named.collect()
    }

    /// The groups of yebisu's in the keyboard's own bar, and their items.
    fn assistant(view: &AnyObject) -> (usize, usize) {
        let mut found = (0, 0);
        // SAFETY: `inputAssistantItem` is a property of every UIResponder, and both
        // its lists hold UIBarButtonItemGroups, whose items are an array.
        unsafe {
            let item: View = msg_send![view, inputAssistantItem];
            let leading: Retained<NSArray<AnyObject>> = msg_send![&*item, leadingBarButtonGroups];
            let trailing: Retained<NSArray<AnyObject>> = msg_send![&*item, trailingBarButtonGroups];
            for group in leading.iter().chain(trailing.iter()) {
                let items: Retained<NSArray<AnyObject>> = msg_send![&*group, barButtonItems];
                found = (found.0 + 1, found.1 + items.count());
            }
        }
        found
    }

    /// The style that UIKit shows the topmost presented controller in.
    fn panel(window: &AnyObject) -> Option<(&'static str, bool)> {
        // SAFETY: nullable properties of UIWindow and UIViewController, and two
        // methods of UIPresentationController without an effect, on the main thread.
        unsafe {
            let root: Option<View> = msg_send![window, rootViewController];
            let shown: Option<View> = msg_send![&*root?, presentedViewController];
            let shown = shown?;
            let presenter: Option<View> = msg_send![&*shown, presentationController];
            let presenter = presenter?;
            let asked: isize = msg_send![&*presenter, presentationStyle];
            // For the size it has now: without one UIKit says what a popover would be in
            // a narrow window, also in a wide one.
            let traits: View = msg_send![&*shown, traitCollection];
            let adapted: isize =
                msg_send![&*presenter, adaptivePresentationStyleForTraitCollection: &*traits];
            let going: bool = msg_send![&*shown, isBeingDismissed];
            // -1 is none: it keeps the style that was asked for.
            Some((
                super::style(if adapted < 0 { asked } else { adapted }),
                going,
            ))
        }
    }

    fn pointer() -> Option<bool> {
        let class = AnyClass::get(c"GCMouse")?;
        // SAFETY: `GCMouse.current` is a class property with a nullable object.
        let mouse: *mut AnyObject = unsafe { msg_send![class, current] };
        Some(!mouse.is_null())
    }

    pub(super) fn read(window: AnyWindowHandle) -> Option<Sample> {
        MainThreadMarker::new()?;
        let screen = herdr_uikit::window_geometry(window).map(|geometry| Size {
            w: geometry.screen.0 as f32,
            h: geometry.screen.1 as f32,
        });
        let client = herdr_uikit::text_input_session_state(window).map(|state| state.client);
        let mut views = Vec::new();
        // SAFETY: the shared application and its windows, on the main thread
        // (the marker above).
        unsafe {
            let app: Option<View> = msg_send![class!(UIApplication), sharedApplication];
            let windows: Retained<NSArray<AnyObject>> = msg_send![&*app?, windows];
            for window in windows {
                collect(&window, &mut views);
            }
        }
        let of = |part: &str| views.iter().find(|(name, _)| name.contains(part));
        let canvas = of("HerdrUIKitGPUIView").map(|(_, view)| view.clone());
        // SAFETY: a getter of every UIView.
        let has_keys = |view: &AnyObject| -> bool { unsafe { msg_send![view, isFirstResponder] } };
        let first = views.iter().find(|(_, view)| has_keys(view));
        let mut sample = Sample {
            screen,
            client,
            responder: first.map(|(name, _)| name.clone()),
            pointer: pointer(),
            edit_menus: Some(
                views
                    .iter()
                    .filter(|(name, _)| super::is_edit_menu(name))
                    .count(),
            ),
            ..Sample::default()
        };
        if let Some((_, first)) = first {
            // SAFETY: `textInputMode` is a nullable property of UIResponder,
            // and `primaryLanguage` a nullable one of UITextInputMode.
            sample.language = unsafe {
                let mode: Option<View> = msg_send![&**first, textInputMode];
                mode.and_then(|mode| text(msg_send![&*mode, primaryLanguage]))
            };
        }
        let Some(canvas) = canvas else {
            return Some(sample);
        };
        // SAFETY: `keyboardLayoutGuide` is a UILayoutGuide of every UIView;
        // herdr-uikit has set it up, and its frame is in the view's points.
        sample.keyboard = unsafe {
            let guide: View = msg_send![&*canvas, keyboardLayoutGuide];
            let frame: NSRect = msg_send![&*guide, layoutFrame];
            Some(rect(frame)).filter(|rect| !rect.is_empty())
        };
        let field_of = |part: &str| of(part).and_then(|(_, view)| field(view, &canvas));
        sample.search = field_of("HerdrNativeSearchField");
        sample.inline = field_of("HerdrNativeInlineField");
        if sample.search.is_some() {
            sample.buttons = buttons(&views, &canvas);
        }
        // The row is the text view's accessory view, in the keyboard's window,
        // which `windows` may leave out.
        let row = of("GPUITextInputView").and_then(|(_, view)| {
            // SAFETY: a nullable property of UIResponder.
            let row: Option<View> = unsafe { msg_send![&**view, inputAccessoryView] };
            row
        });
        if let Some(row) = &row {
            observer::watch(row, &canvas, observer::On::KeyRow);
        }
        sample.key_row = row.and_then(|row| Some((place(&row, &canvas)?, keys(&row, &canvas))));
        sample.assistant = of("GPUITextInputView").map(|(_, view)| assistant(view));
        sample.controls = controls(&canvas);
        // SAFETY: a nullable property of UIView.
        let window: Option<View> = unsafe { msg_send![&*canvas, window] };
        if let Some(window) = window {
            observer::watch(&window, &canvas, observer::On::Window);
            sample.panel = panel(&window);
        }
        Some(sample)
    }
}
