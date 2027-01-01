//! What UIKit tells a gesture recogniser of the session's own, which looks at every
//! touch and every press before the views get them and takes part in none: whether a
//! Pencil touched, which GPUI does not say; the touches on UIKit's own key row, of
//! which only the finished key comes out; and the usage and the characters of a
//! hardware key, which stay inside the SDK's text view.
//!
//! No Linux test shows that UIKit calls it so: docs/device-session.md, "To confirm on
//! the first run". Where it is never called the record has a finger, no touch on the
//! row and a key without usage, as before.
use super::{State, tap, with};
use std::time::{Duration, Instant};
use yebisu_check::event::{Event, KeyPhase, Pointer, TouchPhase};

/// A press reaches the view in the same turn of the run loop. A test on a busy machine
/// takes longer, and makes an old press by itself.
const SAME: Duration = Duration::from_millis(if cfg!(test) { 60_000 } else { 50 });
/// A moving finger is recorded this often, as on the app itself.
const MOVES: Duration = Duration::from_millis(100);

/// What a recogniser lies on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum On {
    /// The app's window, whose contacts GPUI reports.
    Window,
    /// The key row above the software keyboard.
    KeyRow,
}

/// A press of a hardware key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Press {
    pub(super) phase: KeyPhase,
    /// Its HID usage.
    pub(super) usage: u16,
    pub(super) characters: String,
    /// The characters without the modifiers, by which the key is known.
    pub(super) plain: String,
}

impl Press {
    /// Whether the key that GPUI calls `name` can be this one. herdr-uikit calls a
    /// letter by itself, a shifted sign by what it types, and a key of a layout without
    /// Latin letters by the US one (`keymap`); the names of other keys are GPUI's own.
    fn is(&self, name: &str) -> bool {
        let named = |typed: &str| typed.to_lowercase() == name.to_lowercase();
        name.chars().count() != 1
            || named(&self.plain)
            || named(&self.characters)
            || !self.plain.is_ascii()
    }
}

#[derive(Default)]
pub(super) struct Observer {
    /// The last contact on the window was a Pencil's.
    pencil: bool,
    press: Option<(Press, Instant)>,
    /// The contact on the key row moved last.
    moved: Option<Instant>,
}

impl State {
    /// The pointer that GPUI calls a finger.
    pub(super) fn touching(&self, pointer: Pointer) -> Pointer {
        if pointer == Pointer::Finger && self.observer.pencil {
            Pointer::Pencil
        } else {
            pointer
        }
    }

    /// What the key `name`, which the app hears of now, was as a press of UIKit's.
    pub(super) fn pressed_as(&self, phase: KeyPhase, name: &str) -> Option<(u16, String)> {
        let (press, at) = self.observer.press.as_ref()?;
        (press.phase == phase && press.is(name) && tap::now().duration_since(*at) < SAME)
            .then(|| (press.usage, press.characters.clone()))
    }
}

/// A contact began, moved or ended at `(x, y)` in window points.
pub(super) fn touched(on: On, phase: TouchPhase, pointer: Pointer, (x, y): (f32, f32)) {
    with(|state| {
        if on == On::Window {
            if phase == TouchPhase::Began {
                state.observer.pencil = pointer == Pointer::Pencil;
            }
            return;
        }
        let now = tap::now();
        let fresh = |last: Instant| now.duration_since(last) < MOVES;
        if phase == TouchPhase::Moved && state.observer.moved.is_some_and(fresh) {
            return;
        }
        state.observer.moved = Some(now);
        state.emit(Event::Touch {
            phase,
            pointer,
            x,
            y,
            cell: None,
            button: None,
            on: None,
        });
    });
}

/// A hardware key went down or up.
pub(super) fn pressed(press: Press) {
    with(|state| state.observer.press = Some((press, tap::now())));
}

/// UIKit's name of a contact (`UITouchType`).
#[cfg(any(test, target_os = "ios"))]
pub(super) fn pointer(kind: isize) -> Pointer {
    match kind {
        2 => Pointer::Pencil,
        // A trackpad, with or without its own pointer.
        1 | 3 => Pointer::Trackpad,
        _ => Pointer::Finger,
    }
}

#[cfg(target_os = "ios")]
pub(super) use uikit::watch;

#[cfg(target_os = "ios")]
mod uikit {
    #![allow(
        unsafe_code,
        reason = "a gesture recogniser that only looks, through public UIKit methods"
    )]
    use super::{super::native::point, On, Press};
    use objc2::{
        DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
        rc::{Retained, Weak},
        runtime::AnyObject,
    };
    use objc2_foundation::{NSObjectProtocol, NSPoint, NSSet};
    use objc2_ui_kit::{
        UIEvent, UIGestureRecognizer, UIGestureRecognizerState, UIPress, UIPressesEvent, UITouch,
    };
    use yebisu_check::event::{KeyPhase, TouchPhase};

    struct Ivars {
        on: On,
        /// The view whose points the record uses. Weak: the key row, which has an
        /// observer, belongs to a view inside it, and a closed window must go.
        canvas: Weak<AnyObject>,
    }

    define_class!(
        // SAFETY: a UIGestureRecognizer may be subclassed; every method that is
        // overridden here calls super where UIKit's documentation asks for it, and
        // the class has no Drop.
        #[unsafe(super(UIGestureRecognizer))]
        #[name = "YebisuCheckObserver"]
        #[thread_kind = MainThreadOnly]
        #[ivars = Ivars]
        struct Observer;

        impl Observer {
            #[unsafe(method(touchesBegan:withEvent:))]
            fn began(&self, touches: &NSSet<UITouch>, _: &UIEvent) {
                self.tell(touches, TouchPhase::Began);
            }
            #[unsafe(method(touchesMoved:withEvent:))]
            fn moved(&self, touches: &NSSet<UITouch>, _: &UIEvent) {
                self.tell(touches, TouchPhase::Moved);
            }
            #[unsafe(method(touchesEnded:withEvent:))]
            fn ended(&self, touches: &NSSet<UITouch>, _: &UIEvent) {
                self.tell(touches, TouchPhase::Ended);
                self.give_up();
            }
            #[unsafe(method(touchesCancelled:withEvent:))]
            fn cancelled(&self, touches: &NSSet<UITouch>, _: &UIEvent) {
                self.tell(touches, TouchPhase::Cancelled);
                self.give_up();
            }
            #[unsafe(method(pressesBegan:withEvent:))]
            fn press(&self, presses: &NSSet<UIPress>, _: &UIPressesEvent) {
                tell_presses(presses, KeyPhase::Down, self.mtm());
            }
            #[unsafe(method(pressesEnded:withEvent:))]
            fn release(&self, presses: &NSSet<UIPress>, _: &UIPressesEvent) {
                tell_presses(presses, KeyPhase::Up, self.mtm());
                self.give_up();
            }
            #[unsafe(method(canPreventGestureRecognizer:))]
            fn prevents(&self, _: &UIGestureRecognizer) -> bool {
                false
            }
            #[unsafe(method(canBePreventedByGestureRecognizer:))]
            fn prevented(&self, _: &UIGestureRecognizer) -> bool {
                false
            }
        }

        unsafe impl NSObjectProtocol for Observer {}
    );

    impl Observer {
        fn new(on: On, canvas: &Retained<AnyObject>, mtm: MainThreadMarker) -> Retained<Self> {
            let canvas = Weak::from_retained(canvas);
            let this = Self::alloc(mtm).set_ivars(Ivars { on, canvas });
            // SAFETY: the designated initialiser of UIGestureRecognizer; without a
            // target nothing is called when it changes its state, which it does not.
            let this: Retained<Self> = unsafe {
                msg_send![super(this), initWithTarget: None::<&AnyObject>, action: None::<objc2::runtime::Sel>]
            };
            // The views get everything, at once and unchanged.
            this.setCancelsTouchesInView(false);
            this.setDelaysTouchesBegan(false);
            this.setDelaysTouchesEnded(false);
            this
        }

        /// It never recognises anything, and is ready for the next contact.
        fn give_up(&self) {
            // SAFETY: a subclass may set its own state
            // (UIGestureRecognizerSubclass.h).
            let () = unsafe { msg_send![self, setState: UIGestureRecognizerState::Failed] };
        }

        fn tell(&self, touches: &NSSet<UITouch>, phase: TouchPhase) {
            let Some((canvas, view)) = self.ivars().canvas.load().zip(self.view()) else {
                return;
            };
            for touch in touches {
                // SAFETY: getters of UITouch, and the recogniser lies on this UIView.
                let (at, kind): (NSPoint, isize) = unsafe {
                    (
                        msg_send![&*touch, locationInView: &*view],
                        msg_send![&*touch, type],
                    )
                };
                let Some(at) = point(&view, &canvas, at) else {
                    continue;
                };
                let place = (at.x as f32, at.y as f32);
                super::touched(self.ivars().on, phase, super::pointer(kind), place);
            }
        }
    }

    fn tell_presses(presses: &NSSet<UIPress>, phase: KeyPhase, mtm: MainThreadMarker) {
        for press in presses {
            let Some(key) = press.key(mtm) else { continue };
            super::pressed(Press {
                phase,
                usage: u16::try_from(key.keyCode().0).unwrap_or(0),
                characters: key.characters().to_string(),
                plain: key.charactersIgnoringModifiers().to_string(),
            });
        }
    }

    /// Lets an observer look at what happens on `view`, once.
    pub(in super::super) fn watch(view: &AnyObject, canvas: &Retained<AnyObject>, on: On) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        // SAFETY: a nullable array property of UIView, read on the main thread.
        let known: Option<Retained<objc2_foundation::NSArray<AnyObject>>> =
            unsafe { msg_send![view, gestureRecognizers] };
        let name = c"YebisuCheckObserver";
        if known.is_some_and(|known| known.iter().any(|one| one.class().name() == name)) {
            return;
        }
        let observer = Observer::new(on, canvas, mtm);
        // SAFETY: a UIView takes and retains the recogniser.
        let () = unsafe { msg_send![view, addGestureRecognizer: &*observer] };
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "recorder_observer_tests.rs"]
mod tests;
