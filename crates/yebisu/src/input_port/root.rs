//! The root of the window: the one focus handle, the one set of key
//! listeners and the one text input handler for typing.
//!
//! A `div` that tracks a focus handle also takes the focus on every press
//! inside it. The root must not: an entity field (`foreign`) would lose the
//! focus to any press beside it.
use super::handler::RootInputHandler;
use crate::app::Smoke;
use gpui::{
    AnyElement, App, Bounds, DispatchPhase, Element, ElementId, Entity, FocusHandle,
    GlobalElementId, InspectorElementId, IntoElement, KeyDownEvent, KeyUpEvent, LayoutId, Pixels,
    Style, Window, relative,
};

pub(crate) struct InputRoot {
    view: Entity<Smoke>,
    focus: FocusHandle,
    child: AnyElement,
}

impl InputRoot {
    pub(crate) fn new(view: Entity<Smoke>, focus: FocusHandle, child: AnyElement) -> Self {
        Self { view, focus, child }
    }
}

impl IntoElement for InputRoot {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for InputRoot {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let child = self.child.request_layout(window, cx);
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [child], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.set_focus_handle(&self.focus, cx);
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let view = self.view.clone();
        window.on_key_event(move |event: &KeyDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                view.update(cx, |this, cx| this.input_key_down(event, window, cx));
            }
        });
        let view = self.view.clone();
        window.on_key_event(move |event: &KeyUpEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                view.update(cx, |this, cx| this.input_key_up(event, window, cx));
            }
        });
        let view = self.view.clone();
        window.on_modifiers_changed(move |event, window, cx| {
            view.update(cx, |this, cx| {
                this.input_modifiers_changed(event, window, cx)
            });
        });
        self.child.paint(window, cx);
        // After the children: they recorded where the text is drawn.
        let bounds = self.view.read(cx).input_bounds();
        let handler = RootInputHandler::new(bounds, self.view.clone());
        window.handle_input(&self.focus, handler, cx);
    }
}
