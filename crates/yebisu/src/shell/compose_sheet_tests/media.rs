//! The photo picker and the microphone, with services that the test drives.
use super::*;
use crate::shell::compose_sheet::services::{
    Heard, Hearing, Keyboards, PhotoPicker, Picked, Speech,
};
use gpui::{VisualTestContext, Window};
use std::{cell::RefCell, collections::VecDeque, rc::Rc};
use yebisu_parity::compose::{AttachFailure, DictateFailure, Languages, Spoken};

#[derive(Default)]
struct Script {
    calls: Vec<String>,
    picked: VecDeque<(u64, Picked)>,
    heard: Vec<Heard>,
    refuse: bool,
    pickers: u64,
    keyboard: Option<&'static str>,
}

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Script>>);

impl Fake {
    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut self.0.borrow_mut().calls)
    }
    /// The picker with this number says `event`.
    fn pick(&self, picker: u64, event: Picked) {
        self.0.borrow_mut().picked.push_back((picker, event));
    }
    fn call(&self, name: &str) {
        self.0.borrow_mut().calls.push(name.into());
    }
}

impl PhotoPicker for Fake {
    fn present(
        &mut self,
        _: &Window,
        screenshots: bool,
        photos: usize,
    ) -> Result<u64, &'static str> {
        self.call(&format!("present {screenshots} {photos}"));
        if self.0.borrow().refuse {
            return Err("Close the other panel first.");
        }
        self.0.borrow_mut().pickers += 1;
        Ok(self.0.borrow().pickers)
    }
    fn next_event(&mut self) -> Option<(u64, Picked)> {
        self.0.borrow_mut().picked.pop_front()
    }
    fn close(&mut self, picker: u64) {
        self.call(&format!("close {picker}"));
    }
}

impl Speech for Fake {
    fn keyboards(&self, _: &Window) -> Keyboards {
        Keyboards {
            current: self.0.borrow().keyboard.map(Into::into),
            all: vec!["ja-JP".into(), "emoji".into(), "en-US".into()],
        }
    }
    /// An iPad with English first.
    fn start(&mut self, spoken: Spoken) -> Result<(), DictateFailure> {
        self.call("start");
        if self.0.borrow().refuse {
            return Err(DictateFailure::Unavailable);
        }
        let supported = ["en-US", "ja-JP"].map(str::to_owned);
        if let Some(languages) = Languages::choose(&spoken, &supported[..1], &supported) {
            self.0.borrow_mut().heard.push(Heard::In(Hearing {
                name: languages.now().to_owned().into(),
                languages,
            }));
        }
        Ok(())
    }
    fn heard(&mut self) -> Vec<Heard> {
        std::mem::take(&mut self.0.borrow_mut().heard)
    }
    fn stop(&mut self) {
        self.call("stop");
    }
    fn cancel(&mut self) {
        self.call("cancel");
    }
}

fn faked(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Fake {
    let fake = Fake::default();
    view.update(cx, |this, _| {
        this.shell.compose.services.photos = Box::new(fake.clone());
        this.shell.compose.services.speech = Box::new(fake.clone());
    });
    fake
}

fn png() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(8, 8)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap_or_else(|error| panic!("{error}"));
    out.into_inner()
}

fn hear(view: &Entity<Smoke>, cx: &mut VisualTestContext, fake: &Fake, heard: Heard) {
    fake.0.borrow_mut().heard.push(heard);
    tick(view, cx);
    cx.run_until_parked();
}

fn words(text: &str, end: bool) -> Heard {
    Heard::Words {
        text: text.into(),
        end,
    }
}

#[gpui::test]
fn picked_photos_load_in_order_and_go_with_the_message(cx: &mut TestAppContext) {
    let probe = crate::core_mock::paste::Probe {
        bracketed: true,
        ..Default::default()
    };
    let (view, cx, peer) = connected_to(cx, true, probe);
    let fake = faked(&view, cx);
    let field = open(&view, cx);
    type_text(&view, cx, "look");
    // The first photo takes one tap in the picker; then several can follow.
    tap(cx, "compose-photo");
    assert_eq!(fake.calls(), ["present false 1"]);
    let focused = |cx: &mut VisualTestContext| {
        let focus = field.read_with(cx, |field, _| field.focus_handle());
        cx.update(|window, _| focus.is_focused(window))
    };
    assert!(!focused(cx), "the picker has the keyboard");
    for event in [
        Picked::Closed { photos: 3 },
        Picked::Loaded {
            index: 1,
            bytes: png(),
        },
        Picked::Failed {
            index: 2,
            failure: AttachFailure::Unreadable,
        },
    ] {
        fake.pick(1, event);
    }
    tick(&view, cx);
    cx.run_until_parked();
    assert!(focused(cx), "the message has it again");
    let can_send = |cx: &mut VisualTestContext| {
        field.read_with(cx, |field, _| field.composer().view().can_send)
    };
    // One photo still loads and one failed.
    assert!(!can_send(cx));
    tap(cx, "compose-remove-2");
    assert!(!can_send(cx));
    fake.pick(
        1,
        Picked::Loaded {
            index: 0,
            bytes: png(),
        },
    );
    until(&view, cx, |this| this.shell.compose.pickings.is_empty());
    cx.run_until_parked();
    assert!(can_send(cx));
    press_return(&view, cx, false);
    tap(cx, "compose-send");
    assert_eq!(
        peer.wait(&view, cx, 1),
        ["paste:look /state\\ with\\ space/paste-0.png \
             /state\\ with\\ space/paste-1.png"]
    );
}

#[gpui::test]
fn the_screenshot_button_asks_for_one_and_a_closed_picker_adds_nothing(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    let fake = faked(&view, cx);
    let field = open(&view, cx);
    tap(cx, "compose-screenshot");
    assert_eq!(fake.calls(), ["present true 1"]);
    fake.pick(1, Picked::Closed { photos: 0 });
    tick(&view, cx);
    cx.run_until_parked();
    field.read_with(cx, |field, _| {
        assert!(field.composer().view().photos.is_empty());
    });
    fake.0.borrow_mut().refuse = true;
    tap(cx, "compose-photo");
    assert!(cx.debug_bounds("compose-notice").is_some());
    // A sheet that closes under the picker takes it away.
    fake.0.borrow_mut().refuse = false;
    tap(cx, "compose-photo");
    fake.calls();
    cx.simulate_keystrokes("cmd-e");
    assert_eq!(fake.calls(), ["close 2"]);
}

/// A photo can load slowly, from iCloud, while the person picks the next one.
#[gpui::test]
fn a_new_picker_does_not_stop_the_photos_of_the_one_before(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    let fake = faked(&view, cx);
    let field = open(&view, cx);
    tap(cx, "compose-photo");
    fake.pick(1, Picked::Closed { photos: 1 });
    tick(&view, cx);
    cx.run_until_parked();
    tap(cx, "compose-photo");
    // The message has a photo now, so the next picker takes several.
    assert_eq!(fake.calls(), ["present false 1", "present false 7"]);
    fake.pick(2, Picked::Closed { photos: 1 });
    for picker in [2, 1] {
        fake.pick(
            picker,
            Picked::Loaded {
                index: 0,
                bytes: png(),
            },
        );
    }
    until(&view, cx, |this| this.shell.compose.pickings.is_empty());
    cx.run_until_parked();
    assert_eq!(fake.calls(), ["close 2", "close 1"], "each ends by itself");
    field.read_with(cx, |field, _| {
        assert_eq!(field.composer().view().photos.len(), 2);
        assert!(field.composer().view().can_send);
    });
}

#[gpui::test]
fn a_photo_that_loads_after_the_sheet_closed_is_in_the_draft(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    let fake = faked(&view, cx);
    open(&view, cx);
    type_text(&view, cx, "later");
    tap(cx, "compose-photo");
    fake.pick(1, Picked::Closed { photos: 1 });
    tick(&view, cx);
    tap(cx, "compose-close");
    fake.pick(
        1,
        Picked::Loaded {
            index: 0,
            bytes: png(),
        },
    );
    until(&view, cx, |this| this.shell.compose.pickings.is_empty());
    cx.run_until_parked();
    let field = open(&view, cx);
    field.read_with(cx, |field, _| assert!(field.composer().view().can_send));
}

/// App Store review 14604746690 asks for this button.
#[gpui::test]
fn dictated_words_replace_each_other_and_go_after_the_typed_text(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    let fake = faked(&view, cx);
    let field = open(&view, cx);
    type_text(&view, cx, "fix ");
    tap(cx, "compose-dictate");
    assert_eq!(fake.calls(), ["start"]);
    for part in ["the", "the test"] {
        hear(&view, cx, &fake, words(part, false));
        assert_eq!(text(&view, cx), format!("fix {part}"));
        // The cursor stays with the words.
        let end = 4 + part.len();
        field.read_with(cx, |field, _| {
            assert_eq!(field.composer().editor().selected(), end..end);
        });
    }
    tap(cx, "compose-dictate");
    assert_eq!(fake.calls(), ["stop"]);
    hear(&view, cx, &fake, words("the test", true));
    hear(&view, cx, &fake, Heard::Done);
    assert_eq!(text(&view, cx), "fix the test");
    assert_eq!(peer.received(&view, cx), [""; 0]);
    press_return(&view, cx, true);
    tap(cx, "compose-send");
    assert_eq!(peer.wait(&view, cx, 2), ["paste:fix the test", "key:enter"]);
}

/// What the sheet says it listens in.
fn language(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<String> {
    tick(view, cx);
    cx.run_until_parked();
    cx.debug_bounds("compose-language")?;
    view.read_with(cx, |this, _| {
        let hearing = this.shell.compose.hears.now.as_ref();
        hearing.map(|hearing| hearing.name.to_string())
    })
}

/// With English first on the iPad, Japanese was heard as English.
#[gpui::test]
fn dictation_listens_in_the_language_of_the_keyboard(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    let fake = faked(&view, cx);
    open(&view, cx);
    for (keyboard, heard) in [
        (Some("ja-JP"), "ja-JP"),
        (Some("en-US"), "en-US"),
        (Some("emoji"), "en-US"),
        (None, "en-US"),
    ] {
        fake.0.borrow_mut().keyboard = keyboard;
        assert_eq!(language(&view, cx), None, "the microphone is off");
        tap(cx, "compose-dictate");
        assert_eq!(language(&view, cx).as_deref(), Some(heard), "{keyboard:?}");
        tap(cx, "compose-dictate");
        hear(&view, cx, &fake, Heard::Done);
    }
}

#[gpui::test]
fn a_tap_changes_the_language_that_dictation_listens_in(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    let fake = faked(&view, cx);
    open(&view, cx);
    fake.0.borrow_mut().keyboard = Some("ja-JP");
    tap(cx, "compose-dictate");
    assert_eq!(language(&view, cx).as_deref(), Some("ja-JP"));
    hear(&view, cx, &fake, words("直して", false));
    fake.calls();
    tap(cx, "compose-language");
    assert_eq!(fake.calls(), ["cancel", "start"]);
    assert_eq!(language(&view, cx).as_deref(), Some("en-US"));
    hear(&view, cx, &fake, words("now", false));
    assert_eq!(text(&view, cx), "直してnow", "what was heard stays");
    tap(cx, "compose-dictate");
    hear(&view, cx, &fake, Heard::Done);
    // The same keyboard begins with the chosen one, another one with its own.
    tap(cx, "compose-dictate");
    assert_eq!(language(&view, cx).as_deref(), Some("en-US"));
    tap(cx, "compose-language");
    assert_eq!(language(&view, cx).as_deref(), Some("ja-JP"));
    tap(cx, "compose-language");
    tap(cx, "compose-dictate");
    hear(&view, cx, &fake, Heard::Done);
    for keyboard in ["en-US", "ja-JP"] {
        fake.0.borrow_mut().keyboard = Some(keyboard);
        tap(cx, "compose-dictate");
        assert_eq!(language(&view, cx).as_deref(), Some(keyboard));
        tap(cx, "compose-dictate");
        hear(&view, cx, &fake, Heard::Done);
    }
}

#[gpui::test]
fn typing_sending_and_the_background_turn_the_microphone_off(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    let fake = faked(&view, cx);
    open(&view, cx);
    let start = |cx: &mut VisualTestContext| {
        tap(cx, "compose-dictate");
        fake.calls();
        fake.0.borrow_mut().heard.push(words("one", false));
        tick(&view, cx);
        cx.run_until_parked();
    };
    start(cx);
    type_text(&view, cx, "!");
    assert_eq!(fake.calls(), ["cancel"]);
    hear(&view, cx, &fake, words("one two", false));
    assert_eq!(text(&view, cx), "one!", "late words change nothing");
    start(cx);
    view.update(cx, |this, cx| this.pause_compose(cx));
    cx.run_until_parked();
    assert_eq!(fake.calls(), ["cancel"]);
    assert_eq!(text(&view, cx), "one! one");
    start(cx);
    press_return(&view, cx, false);
    tap(cx, "compose-send");
    assert_eq!(fake.calls(), ["cancel"]);
    assert_eq!(peer.wait(&view, cx, 1), ["paste:one! one one"]);
}

#[gpui::test]
fn settings_over_the_sheet_turn_the_microphone_off_and_keep_the_words(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    let fake = faked(&view, cx);
    open(&view, cx);
    tap(cx, "compose-dictate");
    hear(&view, cx, &fake, words("fix the test", false));
    fake.calls();
    view.update_in(cx, |this, window, cx| this.begin_settings_modal(window, cx));
    cx.run_until_parked();
    assert_eq!(fake.calls(), ["cancel"]);
    view.update_in(cx, |this, window, cx| this.end_settings_modal(window, cx));
    open(&view, cx);
    assert_eq!(text(&view, cx), "fix the test");
}

/// A photo comes from iCloud when a terminal of the other kind is in front.
/// Herdr 2 takes less than a Herdr 1 host.
#[gpui::test]
fn a_late_photo_fits_the_host_of_its_message(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, true);
    let fake = faked(&view, cx);
    open(&view, cx);
    tap(cx, "compose-photo");
    fake.pick(1, Picked::Closed { photos: 1 });
    tick(&view, cx);
    tap(cx, "compose-close");
    let mut seed = 1_u32;
    let noise = image::RgbImage::from_fn(1200, 1200, |_, _| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [_, r, g, b] = seed.to_le_bytes();
        image::Rgb([r, g, b])
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    noise
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap_or_else(|error| panic!("{error}"));
    let bytes = bytes.into_inner();
    let limit = crate::handoff::CORE_IMAGE_LIMIT;
    assert!(bytes.len() > limit, "fixture");
    fake.pick(1, Picked::Loaded { index: 0, bytes });
    view.update(cx, |this, _| this.terminal.core_mode = false);
    until(&view, cx, |this| this.shell.compose.photos.len() == 1);
    view.read_with(cx, |this, _| {
        let mut drafts = this.shell.compose.desk.drafts().iter();
        let photo = drafts.next().map(|(_, draft)| draft.attachments[0].id);
        let size = photo
            .and_then(|id| this.shell.compose.photos.get(id))
            .map(|photo| photo.bytes.len());
        assert!(size.is_some_and(|size| size <= limit), "{size:?}");
    });
}

#[gpui::test]
fn a_refused_microphone_says_why_and_keeps_the_text(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    let fake = faked(&view, cx);
    let field = open(&view, cx);
    type_text(&view, cx, "typed");
    tap(cx, "compose-dictate");
    hear(&view, cx, &fake, Heard::Failed(DictateFailure::Denied));
    assert_eq!(text(&view, cx), "typed");
    let notice = field.read_with(cx, |field, _| {
        field.composer().view().notice.map(ToString::to_string)
    });
    assert!(notice.is_some_and(|notice| notice.contains("Settings")));
    fake.0.borrow_mut().refuse = true;
    tap(cx, "compose-dictate");
    cx.run_until_parked();
    assert!(cx.debug_bounds("compose-notice").is_some());
}
