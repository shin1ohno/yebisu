//! Simulator-only production callback exercise. Physical IME remains owner-only.
use crate::{app::Smoke, input_port::world::field};
use gpui::{prelude::*, *};
use std::sync::atomic::{AtomicUsize, Ordering};
use yebisu_input::Document;

static STEP: AtomicUsize = AtomicUsize::new(0);

impl Smoke {
    pub(crate) fn p13_qa(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        std::env::var_os("YEBISU_P13_QA")?;
        #[cfg(feature = "p13-native-probe")]
        if std::env::var_os("YEBISU_P13_QUERY_QA").is_some() {
            return Some(self.p13_query_control(cx));
        }
        let button = div()
            .id("p13-next")
            .px_4()
            .py_2()
            .child("P13 Next")
            .on_click(cx.listener(|this, _, window, cx| {
                // The peer's idle bound counts from this first fixture tap.
                crate::find::peer::arm_fixture();
                let step = STEP.fetch_add(1, Ordering::Relaxed);
                this.p13_step(step, window, cx);
                this.observation.record(serde_json::json!({
                    "kind": "p13-step", "step": step, "active": this.find.is_some(),
                    "marked": this.p13_query().marked(),
                }));
                cx.notify();
            }));
        Some(button.into_any_element())
    }

    fn p13_step(&mut self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        match step {
            0 => self.open_find(window, cx),
            12 => self.p13_press("escape", true, window, cx),
            _ if self.find.is_none() => {}
            1 => self.p13_type("needle", window, cx),
            2 => self.p13_type("日本語", window, cx),
            3 => {
                self.replace_and_mark_text_in_range(None, "変😀中", Some(1..3), window, cx);
                if let Some(marked) = self.p13_query().marked() {
                    let part = marked.start + 1..marked.start + 3;
                    self.replace_text_in_range(Some(part), "", window, cx);
                    let retained = self.p13_query().marked().is_some();
                    self.observation.record(serde_json::json!({
                        "kind": "p13-partial-mark", "retained": retained,
                    }));
                }
                self.p13_abandon(window, cx);
            }
            4 => self.p13_press("enter", false, window, cx),
            5 => self.p13_press("shift-enter", false, window, cx),
            6 => {
                self.p13_select_all(cx);
                cx.write_to_clipboard(ClipboardItem::new_string("needle".into()));
                self.p13_schedule(false);
            }
            7 => {
                self.p13_compose(window, cx);
                self.p13_schedule(true);
            }
            8 => {
                let cut = self.p13_query();
                self.observation.record(serde_json::json!({
                    "kind": "p13-cut", "action": "nativeCut", "text": cut.text(),
                    "marked": cut.marked(), "selected": [cut.selected().start, cut.selected().end],
                    "clipboard": cx.read_from_clipboard().and_then(|item| item.text()),
                }));
                self.p13_abandon(window, cx);
                let left = self.p13_query();
                self.observation.record(serde_json::json!({
                    "kind": "p13-cut-cancel", "step": step,
                    "text": left.text(), "marked": left.marked(),
                }));
                self.p13_type("needle", window, cx);
            }
            9 => {
                self.p13_compose(window, cx);
                self.replace_text_in_range(None, "確定", window, cx);
                let committed = self.p13_query();
                self.observation.record(serde_json::json!({
                    "kind": "p13-ime-none", "text": committed.text(), "marked": committed.marked(),
                }));
                self.p13_type("needle", window, cx);
            }
            10 => self.p13_type("beyond", window, cx),
            11 => {
                #[cfg(feature = "p13-native-probe")]
                self.p13_native_close_probe(window, cx);
            }
            _ => {}
        }
    }

    fn p13_query(&self) -> Document {
        let query = self.input_port.core.field(field::FIND);
        query.cloned().unwrap_or_default()
    }
    pub(super) fn p13_select_all(&mut self, cx: &mut Context<Self>) {
        let end = self.p13_query().len();
        self.select_in_field(field::FIND, 0..end, cx);
    }
    fn p13_type(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.p13_select_all(cx);
        self.replace_text_in_range(None, text, window, cx);
    }
    /// Marked text between committed text, with a part of it selected.
    fn p13_compose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.p13_type("pre::post", window, cx);
        self.select_in_field(field::FIND, 4..4, cx);
        self.replace_and_mark_text_in_range(None, "変😀中", Some(1..3), window, cx);
    }
    /// What an input source says when Escape gives its composition up.
    fn p13_abandon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_and_mark_text_in_range(None, "", None, window, cx);
    }
    fn p13_press(
        &mut self,
        name: &'static str,
        is_held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = Keystroke::parse(name).unwrap_or_default();
        let down = KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held,
            prefer_character_input: false,
        };
        self.input_key_down(&down, window, cx);
        self.input_key_up(&KeyUpEvent { keystroke }, window, cx);
    }
    fn p13_schedule(&self, cut: bool) {
        let scheduled = schedule_edit(cut);
        self.observation.record(serde_json::json!({
            "kind": "p13-native-selector",
            "action": if cut { "cut" } else { "paste" }, "scheduled": scheduled,
        }));
    }
}

#[allow(
    unsafe_code,
    reason = "Simulator QA invokes UIKit's real edit selectors on its main run loop"
)]
fn schedule_edit(cut: bool) -> bool {
    use objc2::{class, msg_send, rc::Retained, runtime::AnyObject, sel};
    use objc2_foundation::NSArray;
    // SAFETY: UI-thread only. Retained UIKit arrays own each traversal node.
    unsafe fn visit(view: &AnyObject, cut: bool) -> bool {
        unsafe {
            if view
                .class()
                .name()
                .to_string_lossy()
                .contains("::GPUITextInputView")
            {
                let selector = if cut { sel!(cut:) } else { sel!(paste:) };
                let _: () = msg_send![view,performSelector:selector,withObject:std::ptr::null::<AnyObject>(),afterDelay:0.1f64];
                return true;
            }
            let children: Retained<NSArray<AnyObject>> = msg_send![view, subviews];
            children.iter().any(|child| visit(&child, cut))
        }
    }
    unsafe {
        let app: *mut AnyObject = msg_send![class!(UIApplication), sharedApplication];
        let windows: Retained<NSArray<AnyObject>> = msg_send![app, windows];
        windows.iter().any(|window| visit(&window, cut))
    }
}
