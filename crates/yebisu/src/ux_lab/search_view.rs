//! A STAND-IN for the iPad's search panel, drawn by GPUI. It is not the
//! panel people use: on the iPad, herdr-uikit presents a UIKit controller
//! with a `UISearchTextField` and a table (`shell/search.rs`). Neither the
//! headless lab nor a browser has UIKit, so without this file nobody there
//! could find an agent by name.
//!
//! It answers the same `SearchPresenter` contract, so the app's own code
//! decides what is found, what a row opens and when input comes back. Taken
//! from herdr-uikit's panel are its places, sizes, colours and words. Not
//! modelled: UIKit's animation (this panel is there at once), the sheet's
//! swipe, the edit menu, dictation and VoiceOver.
//!
//! One difference reaches the app: UIKit's field takes the keys without
//! moving GPUI's focus; here GPUI's focus moves to the field and back. When
//! the app moves it meanwhile (a host that connects focuses its terminal),
//! the field takes it again and remembers the app's choice for the end.
use crate::{
    app::Smoke,
    input::Input,
    shell::{
        search::{
            DismissReason, PresentError, Presentation, Presented, Restored, SearchControl,
            SearchEvent, SearchEvents, SearchPresenter, SearchRequest, SearchResults,
        },
        sidebar::icons::Icon,
        text_size::drawn,
    },
};
use gpui::{prelude::*, *};
use std::{
    cell::RefCell,
    collections::VecDeque,
    ops::Range,
    rc::Rc,
    task::{Context as TaskContext, Poll, Waker},
};

// herdr-uikit's `NativeSearchStyle::default()` and the frames of its panel.
const PANEL: u32 = 0x2b2933;
const FIELD: u32 = 0x101419;
const TEXT: u32 = 0xd8dee9;
const SECONDARY: u32 = 0xacb2bb;
const ACCENT: u32 = 0x88c0d0;
const ERROR: u32 = 0xbf616a;
const LINE: u32 = 0x3b3945;
/// UIKit's own tint of a system button on a dark background.
const BUTTON: u32 = 0x0a84ff;
const MARGIN: f32 = 16.;
const LIST_TOP: f32 = 134.;
const ROW: f32 = 44.;
/// How close UIKit lets a popover come to the edges and the keyboard.
const EDGE: f32 = 10.;

/// One presented panel.
struct Session {
    request: SearchRequest,
    revision: u64,
    events: VecDeque<SearchEvent>,
    waker: Option<Waker>,
    /// The text the app put into the field, until the field shows it.
    query: Option<String>,
    opened: bool,
    /// The app asked for this end.
    asked: Option<DismissReason>,
    /// `Dismissed` was sent.
    dismissed: bool,
    /// The app dropped its control.
    released: bool,
    ended: bool,
}

impl Session {
    fn send(&mut self, event: SearchEvent) {
        self.events.push_back(event);
        if let Some(waker) = self.waker.take() {
            waker.wake();
        }
    }
    fn shown(&self) -> bool {
        self.opened && !self.dismissed
    }
}

type Shared = Rc<RefCell<Session>>;

/// The presenter the app gets in place of the native one.
#[derive(Clone, Default)]
struct Panels(Rc<RefCell<Option<Shared>>>);

impl SearchPresenter for Panels {
    fn present(
        &mut self,
        _: AnyWindowHandle,
        request: SearchRequest,
    ) -> Result<Presented, PresentError> {
        let mut current = self.0.borrow_mut();
        if current.as_ref().is_some_and(|old| !old.borrow().ended) {
            return Err(PresentError::AlreadyPresented);
        }
        let session = Rc::new(RefCell::new(Session {
            query: Some(request.query.clone()),
            request,
            revision: 0,
            events: VecDeque::new(),
            waker: None,
            opened: false,
            asked: None,
            dismissed: false,
            released: false,
            ended: false,
        }));
        *current = Some(session.clone());
        Ok((
            Box::new(Control(session.clone())),
            Box::new(Events(session)),
        ))
    }
}

struct Control(Shared);

impl SearchControl for Control {
    fn update(&self, results: SearchResults) -> Result<u64, PresentError> {
        let mut session = self.0.borrow_mut();
        session.request.results = results;
        session.revision += 1;
        Ok(session.revision)
    }
    fn dismiss_selected(&self, id: u64) -> Result<(), PresentError> {
        self.0.borrow_mut().asked = Some(DismissReason::Selected(id));
        Ok(())
    }
    fn set_query(&self, query: &str) -> Result<(), PresentError> {
        self.0.borrow_mut().query = Some(query.to_owned());
        Ok(())
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        self.0.borrow_mut().released = true;
    }
}

struct Events(Shared);

impl SearchEvents for Events {
    fn poll_next(&mut self, cx: &mut TaskContext<'_>) -> Poll<Option<SearchEvent>> {
        let mut session = self.0.borrow_mut();
        if let Some(event) = session.events.pop_front() {
            return Poll::Ready(Some(event));
        }
        if session.ended {
            return Poll::Ready(None);
        }
        session.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

/// The window's root in the lab: the app, and over it the panel.
pub(crate) struct Desk {
    pub(crate) app: Entity<Smoke>,
    panels: Panels,
    field: Input,
    focus: FocusHandle,
    list: ScrollHandle,
    /// The committed text the app last heard of.
    told: String,
    /// What had the focus before the panel, and whether the keyboard was up.
    before: Option<(FocusHandle, bool)>,
    /// The line the field drew, and where, for the IME and the caret.
    painted: Option<(ShapedLine, Bounds<Pixels>)>,
    _app: Subscription,
    _keys: Subscription,
}

impl Desk {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let app = cx.new(Smoke::new);
        let panels = Panels::default();
        let presenter = Box::new(panels.clone());
        let focus = cx.focus_handle();
        app.update(cx, |app, _| app.shell.search.set_presenter(presenter));
        Self {
            // The app notifies after every step of a session.
            _app: cx.observe_in(&app, window, |this, _, window, cx| this.follow(window, cx)),
            _keys: cx.on_blur(&focus, window, Self::keep_keys),
            app,
            panels,
            field: Input::default(),
            focus,
            list: ScrollHandle::new(),
            told: String::new(),
            before: None,
            painted: None,
        }
    }

    fn session(&self) -> Option<Shared> {
        self.panels.0.borrow().clone()
    }

    fn shown(&self) -> Option<Shared> {
        self.session().filter(|session| session.borrow().shown())
    }

    /// Does what the app asked of the panel since the last step.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session() else {
            return;
        };
        let query = session.borrow_mut().query.take();
        if let Some(query) = query {
            self.told.clone_from(&query);
            self.field.set_text(query);
            cx.notify();
        }
        if !session.borrow().opened {
            // A hardware keyboard shows none, and the text has its keys. A
            // browser does not tell of one.
            #[cfg(not(ux_web))]
            let hardware = self.app.read(cx).shell.fit.hardware_keyboard_attached;
            #[cfg(ux_web)]
            let hardware = false;
            let up = hardware || window.insets().ime.bottom > px(0.);
            self.before = window.focused(cx).map(|focus| (focus, up));
            self.list.set_offset(Point::default());
            self.focus.focus(window, cx);
            // Still inside the tap: a browser shows its keyboard only then.
            window.request_virtual_keyboard();
            let mut session = session.borrow_mut();
            session.opened = true;
            session.send(SearchEvent::Opened);
            cx.notify();
        }
        let asked = session.borrow_mut().asked.take();
        let released = session.borrow().released;
        if let Some(reason) = asked.or(released.then_some(DismissReason::Requested)) {
            self.close(reason, window, cx);
        }
        let mut session = session.borrow_mut();
        if session.released && session.dismissed && !session.ended {
            session.ended = true;
            session.send(SearchEvent::InputRestored(Restored::Text));
        }
    }

    /// The panel has the keys as long as it is up.
    fn keep_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shown().is_none() {
            return;
        }
        if let Some(focus) = window.focused(cx).filter(|focus| *focus != self.focus) {
            let up = self.before.take().is_some_and(|(_, up)| up);
            self.before = Some((focus, up));
        }
        self.focus.focus(window, cx);
    }

    /// Takes the panel away and gives the keys back.
    fn close(&mut self, reason: DismissReason, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.shown() else {
            return;
        };
        self.tell(cx);
        {
            let mut session = session.borrow_mut();
            session.dismissed = true;
            session.send(SearchEvent::Dismissed(reason));
        }
        if let Some((focus, up)) = self.before.take() {
            if self.focus.is_focused(window) {
                focus.focus(window, cx);
            }
            if !up {
                // After the frame that moves the focus: a keyboard that was
                // hidden before the search stays hidden after it.
                window.on_next_frame(|window, _| {
                    window.on_next_frame(|window, _| window.dismiss_virtual_keyboard());
                });
            }
        }
        cx.notify();
    }

    /// The text without what is still being composed.
    fn committed(&self) -> String {
        let mut text = self.field.text.clone();
        if let Some(marked) = &self.field.marked {
            text.replace_range(
                self.field.byte(marked.start)..self.field.byte(marked.end),
                "",
            );
        }
        text
    }

    fn tell(&mut self, cx: &mut Context<Self>) {
        let query = self.committed();
        if query != self.told
            && let Some(session) = self.shown()
        {
            self.told.clone_from(&query);
            session.borrow_mut().send(SearchEvent::QueryChanged(query));
        }
        cx.notify();
    }

    fn edit(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        marked: Option<Option<Range<usize>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shown().is_none() || text.chars().any(char::is_control) {
            return;
        }
        self.field
            .replace(range, text, marked.is_some(), marked.flatten());
        window.notify_text_input_changed(&self.focus);
        self.tell(cx);
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.field.marked.is_some() {
            return;
        }
        let modifiers = event.keystroke.modifiers;
        let selected = self.field.selected.clone();
        match (modifiers.platform, event.keystroke.key.as_str()) {
            (false, "escape") => self.close(DismissReason::Escape, window, cx),
            (false, "enter") => self.close(DismissReason::Return, window, cx),
            (false, "backspace") => {
                let before = self.field.text[..self.field.byte(selected.start)]
                    .chars()
                    .next_back()
                    .map_or(0, char::len_utf16);
                let start = if selected.is_empty() {
                    selected.start - before
                } else {
                    selected.start
                };
                self.edit(Some(start..selected.end), "", None, window, cx);
            }
            (true, "a") => {
                self.field.selected = 0..self.field.text.encode_utf16().count();
                cx.notify();
            }
            (true, "v") => {
                let pasted = cx.read_from_clipboard().and_then(|item| item.text());
                self.edit(None, &pasted.unwrap_or_default(), None, window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
        window.prevent_default();
    }

    fn paint_field(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let empty = self.field.text.is_empty();
        let placeholder = self
            .shown()
            .map(|session| session.borrow().request.placeholder.clone());
        let label = if empty {
            placeholder.unwrap_or_default()
        } else {
            self.field.text.clone()
        };
        let run = TextRun {
            len: label.len(),
            font: window.text_style().font(),
            color: rgb(if empty { SECONDARY } else { TEXT }).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(label.into(), drawn(17.), &[run], None);
        let at = |index| line.x_for_index(self.field.byte(index));
        let (start, end) = if empty {
            (px(0.), px(0.))
        } else {
            (at(self.field.selected.start), at(self.field.selected.end))
        };
        let caret = Bounds::new(
            bounds.origin + point(start, px(8.)),
            size((end - start).max(px(2.)), bounds.size.height - px(16.)),
        );
        window.paint_quad(fill(caret, rgb(ACCENT)));
        let height = bounds.size.height;
        let _ = line.paint(bounds.origin, height, TextAlign::Left, None, window, cx);
        self.painted = Some((line, bounds));
    }

    fn render_field(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        div()
            .id("search-field")
            .debug_selector(|| "search-field".into())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_click(cx.listener(|this, _, window, cx| {
                this.focus.focus(window, cx);
                window.request_virtual_keyboard();
            }))
            .absolute()
            .left(px(MARGIN))
            .right(px(MARGIN))
            .top(px(48.))
            .h(px(36.))
            .rounded(px(10.))
            .bg(rgb(FIELD))
            .overflow_hidden()
            .flex()
            .items_center()
            .pl(px(8.))
            .gap(px(6.))
            .child(Icon::Search.draw(SECONDARY))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        entity.update(cx, |this, cx| this.paint_field(bounds, window, cx));
                        let focus = entity.read(cx).focus.clone();
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                    },
                )
                .flex_1()
                .h_full(),
            )
            .when(!self.field.text.is_empty(), |field| {
                field.child(
                    div()
                        .id("search-clear-text")
                        .debug_selector(|| "search-clear-text".into())
                        .size(px(36.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(rgb(SECONDARY))
                        .child("×")
                        .on_click(cx.listener(|this, _, window, cx| {
                            let all = 0..this.field.text.encode_utf16().count();
                            this.edit(Some(all), "", None, window, cx);
                            cx.stop_propagation();
                        })),
                )
            })
    }

    fn render_rows(&self, results: &SearchResults, cx: &mut Context<Self>) -> Div {
        let mut list = div().w_full().flex().flex_col();
        let mut index = 0_usize;
        for section in &results.sections {
            list = list.child(
                div()
                    .mt(px(22.))
                    .h(px(28.))
                    .px(px(MARGIN))
                    .text_size(drawn(13.))
                    .text_color(rgb(SECONDARY))
                    .child(section.title.clone()),
            );
            for item in &section.items {
                let (row, id) = (index, item.id);
                index += 1;
                list = list.child(
                    div()
                        .id(("search-result", row))
                        .debug_selector(move || format!("search-result-{row}"))
                        .role(Role::Button)
                        .aria_label(item.accessibility_label.clone())
                        .h(px(ROW))
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .px(px(12.))
                        .border_b_1()
                        .border_color(rgb(LINE))
                        .child(
                            div()
                                .flex_none()
                                .size(px(10.))
                                .rounded(px(5.))
                                .when_some(item.dot, |dot, color| dot.bg(rgb(color))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(drawn(13.))
                                        .child(item.title.clone()),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(drawn(12.))
                                        .text_color(rgb(SECONDARY))
                                        .child(item.detail.clone()),
                                ),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(session) = this.shown() {
                                let mut session = session.borrow_mut();
                                let revision = session.revision;
                                session.send(SearchEvent::Selected { id, revision });
                            }
                            cx.notify();
                        })),
                );
            }
        }
        list
    }

    fn render_panel(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.shown()?;
        let request = session.borrow().request.clone();
        let sheet = request.presentation == Presentation::Sheet;
        let place = place(&request, window);
        let results = &request.results;
        let caption = |top: f32, ink, text: Option<String>| {
            div()
                .absolute()
                .left(px(MARGIN))
                .right(px(MARGIN))
                .top(px(top))
                .text_size(drawn(12.))
                .text_color(rgb(ink))
                .truncate()
                .children(text)
        };
        let button = |id: &'static str, label: String| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::Button)
                .h(px(32.))
                .flex()
                .items_center()
                .text_size(px(15.))
                .text_color(rgb(BUTTON))
                .child(label)
        };
        let body =
            match &results.empty {
                Some(empty) => div()
                    .p(px(MARGIN))
                    .text_size(drawn(13.))
                    .text_color(rgb(SECONDARY))
                    .child(empty.message.clone())
                    .child(button("search-clear", empty.clear_label.clone()).on_click(
                        cx.listener(|this, _, _, cx| {
                            if let Some(session) = this.shown() {
                                session.borrow_mut().send(SearchEvent::ClearRequested);
                            }
                            cx.notify();
                        }),
                    )),
                None => self.render_rows(results, cx),
            };
        let panel = div()
            .id("search-panel")
            .debug_selector(|| "search-panel".into())
            .absolute()
            .left(place.left())
            .top(place.top())
            .w(place.size.width)
            .h(place.size.height)
            .rounded(px(13.))
            .overflow_hidden()
            .shadow_lg()
            .occlude()
            .bg(rgb(PANEL))
            .text_color(rgb(TEXT))
            .child(
                div()
                    .absolute()
                    .left(px(MARGIN))
                    .right(px(104.))
                    .top(px(12.))
                    .text_size(drawn(15.))
                    .truncate()
                    .child(request.title.clone()),
            )
            .child(
                button("search-cancel", request.cancel_label.clone())
                    .aria_label(request.cancel_accessibility_label.clone())
                    .absolute()
                    .right(px(MARGIN))
                    .top(px(8.))
                    .w(px(80.))
                    .justify_center()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close(DismissReason::Cancel, window, cx);
                    })),
            )
            .child(self.render_field(cx))
            .child(caption(92., SECONDARY, results.status.clone()))
            .child(caption(112., ERROR, results.message.clone()))
            .child(
                div()
                    .id("search-results")
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(LIST_TOP))
                    .bottom_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.list)
                    .child(body),
            );
        let outside = div()
            .id("search-outside")
            .debug_selector(|| "search-outside".into())
            .absolute()
            .inset_0()
            .occlude()
            .when(sheet, |outside| outside.bg(black().opacity(0.4)))
            .when(!sheet, |outside| {
                outside.on_click(cx.listener(|this, _, window, cx| {
                    this.close(DismissReason::OutsideTap, window, cx);
                }))
            });
        Some(
            div()
                .absolute()
                .inset_0()
                .child(outside)
                .child(panel)
                .into_any_element(),
        )
    }
}

/// Where the panel goes: a popover without an arrow sits over its anchor,
/// kept inside the window and above the keyboard; a sheet fills the width.
fn place(request: &SearchRequest, window: &Window) -> Bounds<Pixels> {
    let (insets, view) = (window.insets(), window.viewport_size());
    let top = insets.safe_area.top + px(EDGE);
    let bottom = view.height - insets.safe_area.bottom.max(insets.ime.bottom) - px(EDGE);
    if request.presentation == Presentation::Sheet {
        let half = view.height / 2.;
        return Bounds::from_corners(
            point(px(0.), (bottom - half).max(top)),
            point(view.width, bottom),
        );
    }
    let width = px(request.width.max(240.));
    let height = px(request.height.max(200.)).min(bottom - top);
    let anchor = request.anchor.center();
    let left = (anchor.x - width / 2.)
        .min(view.width - width - px(EDGE))
        .max(px(EDGE));
    let from = (anchor.y - height / 2.).min(bottom - height).max(top);
    Bounds::new(point(left, from), size(width, height))
}

impl Render for Desk {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .relative()
            .child(self.app.clone())
            .children(self.render_panel(window, cx))
    }
}

impl EntityInputHandler for Desk {
    fn accepts_text_input(&self, window: &mut Window, _: &mut Context<Self>) -> bool {
        self.shown().is_some() && self.focus.is_focused(window)
    }
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let start = self.field.byte(range.start);
        let end = self.field.byte(range.end.max(range.start));
        let units = |to: usize| self.field.text[..to].encode_utf16().count();
        *actual = Some(units(start)..units(end));
        Some(self.field.text[start..end].to_owned())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.field.selected.clone(),
            reversed: false,
        })
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.field.text.encode_utf16().count())
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.field.marked.clone()
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.field.marked = None;
        self.tell(cx);
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(range, text, None, window, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(range, text, Some(selected), window, cx);
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (line, bounds) = self.painted.as_ref()?;
        let start = line.x_for_index(self.field.byte(range.start));
        let end = line.x_for_index(self.field.byte(range.end.max(range.start)));
        Some(Bounds::new(
            bounds.origin + point(start, px(0.)),
            size((end - start).max(px(1.)), bounds.size.height),
        ))
    }
    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let (line, bounds) = self.painted.as_ref()?;
        let index = line.closest_index_for_x(at.x - bounds.left());
        Some(self.field.text.get(..index)?.encode_utf16().count())
    }
}

#[cfg(test)]
#[path = "search_view_tests.rs"]
mod tests;
