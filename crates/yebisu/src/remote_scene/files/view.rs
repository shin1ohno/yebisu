//! The sheet over the host's files: its rows, its buttons and the keys.
use super::{
    model::{Files, Places, Pressed, Purpose, Row, joined},
    names,
};
use crate::{
    question::{self, Asks, Gate},
    remote_scene::{
        Around,
        notice::{said_by, shortened},
        sent,
        sheet::{
            self,
            look::Look,
            parts::{self, Tone},
            search::{Kind, SearchField, Searched},
        },
    },
    shell::{
        scroll_indicator::ScrollIndicator,
        style::{metric, radius, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent, Render,
    Role, ScrollStrategy, SharedString, Subscription, Task, UniformListScrollHandle, Window, div,
    prelude::*, px, rgb, uniform_list,
};
use std::{ops::Range, time::Duration};
use yebisu_scene_client::Uplink;
use yebisu_scene_wire::{FolderPage, Pick};

const SEARCH: &str = "Search this folder";
const NAME: &str = "Name of the file";
const UP: &str = "Up";
/// A folder on a slow disk can take long, but not without a word.
const PATIENCE: Duration = Duration::from_secs(10);

/// What the person decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::remote_scene) enum FilesEvent {
    Cancel,
    Chosen(Vec<String>),
    /// This file is to be shown.
    Open(String),
}

pub(in crate::remote_scene) struct FilesSheet {
    /// yebisu's name of the host.
    host: SharedString,
    files: Files,
    places: Places,
    uplink: Uplink,
    focus: FocusHandle,
    search: Entity<SearchField>,
    name: Option<Entity<SearchField>>,
    _typed: Vec<Subscription>,
    /// The rows that the search leaves, by their places in the folder.
    found: Vec<usize>,
    rows: UniformListScrollHandle,
    thumb: ScrollIndicator,
    around: Around,
    gate: Gate,
    /// The host has not answered for so long that the person has to know.
    is_slow: bool,
    patience: Option<Task<()>>,
}

impl EventEmitter<FilesEvent> for FilesSheet {}

impl Focusable for FilesSheet {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl FilesSheet {
    pub(in crate::remote_scene) fn new(
        host: SharedString,
        files: Files,
        places: Places,
        uplink: Uplink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| SearchField::new(Kind::search("remote-files-search", SEARCH), cx));
        let searched = cx.subscribe(&search, |this, _, Searched(words), cx| {
            this.files.search(words);
            this.list(cx);
        });
        let mut typed = vec![searched];
        let name = files.is_new_file().then(|| {
            let field = cx.new(|cx| {
                let mut field = SearchField::new(Kind::line("remote-files-name", NAME), cx);
                field.set_text(files.name(), window, cx);
                field
            });
            typed.push(cx.subscribe(&field, |this, _, Searched(name), cx| {
                this.files.set_name(name);
                cx.notify();
            }));
            field
        });
        let rows = UniformListScrollHandle::new();
        let mut thumb = ScrollIndicator::default();
        thumb.share(&rows.0.borrow().base_handle);
        let mut gate = Gate::default();
        gate.open();
        let mut this = Self {
            host,
            files,
            places,
            uplink,
            focus: cx.focus_handle(),
            search,
            name,
            _typed: typed,
            found: Vec::new(),
            rows,
            thumb,
            around: Around::default(),
            gate,
            is_slow: false,
            patience: None,
        };
        this.ask(cx);
        this.focus.focus(window, cx);
        this
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        if let Some(question) = self.files.next() {
            sent(self.uplink.send(question));
            self.is_slow = false;
            self.patience = Some(cx.spawn(async move |weak, cx| {
                cx.background_executor().timer(PATIENCE).await;
                let _closed = weak.update(cx, |this, cx| {
                    this.is_slow = this.files.is_waiting();
                    cx.notify();
                });
            }));
        }
    }

    /// The same question came over another connection.
    pub(in crate::remote_scene) fn follow(&mut self, uplink: Uplink, cx: &mut Context<Self>) {
        self.uplink = uplink;
        self.files.ask_again();
        self.ask(cx);
        cx.notify();
    }

    pub(in crate::remote_scene) fn hear(&mut self, page: FolderPage, cx: &mut Context<Self>) {
        let before = self.files.folder.path.clone();
        self.files.hear(page);
        self.is_slow = self.is_slow && self.files.is_waiting();
        if self.files.folder.path != before {
            self.rows.scroll_to_item_strict(0, ScrollStrategy::Top);
        }
        self.ask(cx);
        self.list(cx);
        // What the host wants to be seen may be far down.
        if let Purpose::Look { marked: Some(_) } = self.files.purpose {
            let rows = &self.files.folder.rows;
            let is_it = |at: &usize| rows.get(*at).is_some_and(|row| self.files.is_marked(row));
            if let Some(at) = self.found.iter().position(is_it) {
                self.rows.scroll_to_item(at, ScrollStrategy::Center);
            }
        }
    }

    fn list(&mut self, cx: &mut Context<Self>) {
        self.found = self.files.found();
        cx.notify();
    }

    pub(in crate::remote_scene) const fn places(&self) -> &Places {
        &self.places
    }

    pub(in crate::remote_scene) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        let fields = [Some(&self.search), self.name.as_ref()];
        let mut fields = fields.into_iter().flatten();
        self.focus.is_focused(window)
            || fields.any(|field| field.focus_handle(cx).is_focused(window))
    }

    pub(in crate::remote_scene) fn set_around(&mut self, around: Around, cx: &mut Context<Self>) {
        if self.around != around {
            self.around = around;
            cx.notify();
        }
    }

    pub(in crate::remote_scene) fn take_keys(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// The app was away.
    pub(in crate::remote_scene) fn returned(&mut self, cx: &mut Context<Self>) {
        self.gate.start_over();
        self.gate.lose_press();
        cx.notify();
    }

    fn pressed(&mut self, pressed: Pressed, window: &mut Window, cx: &mut Context<Self>) {
        // The keyboard goes with the field's focus.
        self.focus.focus(window, cx);
        match pressed {
            Pressed::Entered => self.entered(window, cx),
            Pressed::Opened(path) => cx.emit(FilesEvent::Open(path)),
            Pressed::Marked => {
                if let Some(field) = &self.name {
                    let name = self.files.name().to_owned();
                    field.update(cx, |field, cx| field.set_text(&name, window, cx));
                }
            }
            Pressed::Nothing => {}
        }
        cx.notify();
    }

    fn entered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |search, cx| search.set_text("", window, cx));
        self.ask(cx);
    }

    fn enter(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.files.enter(path);
        self.pressed(Pressed::Entered, window, cx);
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        let is_read = self.gate.takes_press(cx.background_executor().now());
        if !is_read || !self.uplink.is_open() {
            return;
        }
        if let Some(paths) = self.files.choice() {
            self.places.add(&self.files.folder.path);
            cx.emit(FilesEvent::Chosen(paths));
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let is_typing = !self.focus.is_focused(window);
        match event.keystroke.key.as_str() {
            "escape" if !event.is_held => cx.emit(FilesEvent::Cancel),
            // The system types it into the field.
            _ if is_typing => return,
            _ => {}
        }
        cx.stop_propagation();
        window.prevent_default();
    }

    fn pick(&self) -> Option<&Pick> {
        match &self.files.purpose {
            Purpose::Choose(pick) => Some(pick),
            Purpose::Look { .. } => None,
        }
    }

    fn title(&self) -> &'static str {
        match self.pick() {
            None => "Files",
            Some(Pick {
                new_name: Some(_), ..
            }) => "Save a File",
            Some(pick) => match (pick.files, pick.folders, pick.multiple) {
                (true, false, false) => "Choose a File",
                (true, false, true) => "Choose Files",
                (false, true, false) => "Choose a Folder",
                (false, true, true) => "Choose Folders",
                (_, _, false) => "Choose a File or Folder",
                (_, _, true) => "Choose Files or Folders",
            },
        }
    }

    /// The word on the button that says yes, and whether it can.
    fn yes(&self, cx: &Context<Self>) -> Option<(String, bool)> {
        self.pick()?;
        let choice = self.files.choice();
        let marked = self.files.marked().len();
        let word = if self.files.is_new_file() {
            if self.files.replaces() {
                "Replace".to_owned()
            } else {
                "Save Here".to_owned()
            }
        } else if marked > 1 {
            format!("Choose {marked}")
        } else if marked == 0 && self.files.takes(true) {
            "Choose This Folder".to_owned()
        } else {
            "Choose".to_owned()
        };
        let is_calm = self.gate.is_calm(cx.background_executor().now());
        Some((word, choice.is_some() && is_calm && self.uplink.is_open()))
    }

    fn render_header(
        &self,
        place: &sheet::Place,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let no = if self.pick().is_some() {
            "Cancel"
        } else {
            "Close"
        };
        let no = parts::plain_button("remote-files-cancel", no, look)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(FilesEvent::Cancel)))
            .children(crate::qa_ax::mark(
                crate::qa_ax::ids::REMOTE_FILES_CANCEL,
                no,
            ));
        let title = div()
            .id("remote-files-title")
            .role(Role::Heading)
            .flex_1()
            .min_w_0()
            .text_center()
            .truncate()
            .text_points(text::SHEET_TITLE)
            .font_weight(weight::SEMIBOLD)
            .child(format!("{} on {}", self.title(), self.host));
        let yes = self.yes(cx).map(|(word, is_on)| {
            let tone = if self.files.replaces() {
                Tone::Danger
            } else {
                Tone::Main
            };
            parts::button("remote-files-choose", word.clone(), tone, is_on, look)
                .on_click(cx.listener(|this, _, _, cx| this.choose(cx)))
                .children(crate::qa_ax::mark(
                    crate::qa_ax::ids::REMOTE_FILES_CHOOSE,
                    word,
                ))
        });
        parts::header("remote-files-header", place, look)
            .gap(px(metric::INLINE_GAP))
            .child(no)
            .child(title)
            .children(yes)
            .into_any_element()
    }

    /// Where this is, and the way up.
    fn render_path(&self, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let above = self.files.above().map(str::to_owned);
        let path = &self.files.folder.path;
        let up = parts::button("remote-files-up", UP, Tone::Usual, above.is_some(), look)
            .when_some(above, |up, above| {
                up.on_click(cx.listener(move |this, _, window, cx| {
                    this.enter(&above, window, cx);
                }))
            })
            .children(crate::qa_ax::mark(crate::qa_ax::ids::REMOTE_FILES_UP, UP));
        let here = if path.is_empty() {
            format!("Asking {}…", self.host)
        } else {
            names::short_path(path)
        };
        div()
            .flex()
            .items_center()
            .gap(px(metric::INLINE_GAP))
            .child(up)
            .child(
                div()
                    .id("remote-files-path")
                    .debug_selector(|| "remote-files-path".into())
                    .flex_1()
                    .min_w_0()
                    .line_clamp(2)
                    .text_color(rgb(look.muted))
                    .child(here),
            )
            .into_any_element()
    }

    /// Folders of earlier choices.
    fn render_places(&self, look: &Look, cx: &mut Context<Self>) -> Option<AnyElement> {
        let here = self.files.folder.path.as_str();
        let places = self.places.iter().filter(|place| *place != here);
        let chips: Vec<AnyElement> = places
            .enumerate()
            .map(|(at, place)| {
                let (path, name) = (place.to_owned(), names::shown(names::last(place)));
                let name = if name.is_empty() { "/".into() } else { name };
                parts::button(("remote-files-place", at), name, Tone::Usual, true, look)
                    .aria_label(names::shown(place))
                    .max_w(px(200.0))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.enter(&path, window, cx);
                    }))
                    .into_any_element()
            })
            .collect();
        (!chips.is_empty()).then(|| {
            div()
                .id("remote-files-places")
                .debug_selector(|| "remote-files-places".into())
                .role(Role::Group)
                .aria_label("Recent folders")
                .flex()
                .gap(px(metric::INLINE_GAP))
                .overflow_x_scroll()
                .children(chips)
                .into_any_element()
        })
    }

    fn render_rows(&self, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let folder = &self.files.folder;
        let count = self.found.len();
        let instead = if let Some(error) = &folder.error {
            Some(format!(
                "{} cannot read this folder. It says: {}",
                self.host,
                shortened(error)
            ))
        } else if count > 0 {
            None
        } else if self.files.is_waiting() && self.is_slow {
            Some(format!(
                "{} does not answer. Its yebisu-modhost may be too old to show folders.",
                self.host
            ))
        } else if self.files.is_waiting() {
            Some(format!("Asking {}…", self.host))
        } else if folder.rows.is_empty() {
            Some("There is nothing in this folder.".to_owned())
        } else {
            Some("Nothing here has such a name.".to_owned())
        };
        if let Some(words) = instead {
            return div()
                .id("remote-files-instead")
                .debug_selector(|| "remote-files-instead".into())
                .role(Role::Status)
                .flex_1()
                .min_h_0()
                .p(px(metric::SIDE))
                .text_color(rgb(look.muted))
                .child(words)
                .into_any_element();
        }
        let look = *look;
        let list = uniform_list(
            "remote-files-rows",
            count,
            cx.processor(move |this, range: Range<usize>, _: &mut Window, cx| {
                let row = |at| this.render_row(at, &look, cx);
                range.filter_map(row).collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.rows)
        .size_full();
        div()
            .id("remote-files-list")
            .debug_selector(|| "remote-files-list".into())
            .role(Role::ListBox)
            .aria_label("Files")
            .aria_size_of_set(count)
            .relative()
            .flex_1()
            .min_h_0()
            .child(list)
            .child(self.thumb.thumb())
            .into_any_element()
    }

    fn render_row(&self, at: usize, look: &Look, cx: &mut Context<Self>) -> Option<AnyElement> {
        let place = *self.found.get(at)?;
        let row = self.files.folder.rows.get(place)?;
        let (is_marked, takes) = (self.files.is_marked(row), self.files.takes(row.is_folder));
        let is_dim = self.pick().is_some() && !takes && !row.is_folder && !self.files.is_new_file();
        let mark = takes.then(|| {
            div()
                .id(("remote-files-mark", at))
                .debug_selector(move || format!("remote-files-mark-{at}"))
                .role(Role::CheckBox)
                .aria_label(format!("Choose {}", row.shown))
                .size(px(metric::TOUCH))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(if is_marked { look.accent } else { look.muted }))
                .child(if is_marked { "●" } else { "○" })
                .on_click(cx.listener(move |this, _, window, cx| {
                    let pressed = this.files.mark(place);
                    this.pressed(pressed, window, cx);
                }))
        });
        let (kind, side) = Self::kind(row);
        let name = div()
            .id(("remote-files-name", at))
            .debug_selector(move || format!("remote-files-name-{at}"))
            .role(Role::ListBoxOption)
            .aria_label(format!("{}, {kind}", row.shown))
            .aria_position_in_set(at + 1)
            .aria_size_of_set(self.found.len())
            .aria_selected(is_marked)
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(metric::INLINE_GAP))
            .when(!takes, |name| name.pl(px(metric::SIDE)))
            .pr(px(metric::SIDE))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_points(text::NAME)
                    .when(row.is_folder, |name| name.font_weight(weight::SEMIBOLD))
                    .child(row.shown.clone()),
            )
            .child(div().flex_none().text_color(rgb(look.muted)).child(side))
            .when(!is_dim, |name| {
                name.on_click(cx.listener(move |this, _, window, cx| {
                    let pressed = this.files.press(place);
                    this.pressed(pressed, window, cx);
                }))
            })
            .children(
                (at == 0)
                    .then(|| {
                        crate::qa_ax::mark(crate::qa_ax::ids::REMOTE_FILES_ROW, row.shown.clone())
                    })
                    .flatten(),
            );
        let line = div()
            .h(px(metric::TOUCH))
            .w_full()
            .flex()
            .items_center()
            .border_b_1()
            .border_color(rgb(look.line))
            .when(is_marked, |line| line.bg(look.chosen()))
            .when(is_dim, |line| line.opacity(0.5))
            .children(mark)
            .child(name);
        Some(line.into_any_element())
    }

    /// What it is, and what stands at the end of its row.
    fn kind(row: &Row) -> (String, String) {
        if row.is_folder {
            ("folder".to_owned(), "›".to_owned())
        } else {
            let size = names::size(row.bytes);
            (format!("file, {size}"), size)
        }
    }

    /// What is chosen, in full, and what is in the way.
    fn render_footer(&self, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let marked = self.files.marked();
        let folder = &self.files.folder;
        let mut ink = look.muted;
        let words = if !self.uplink.is_open() {
            ink = look.yellow;
            format!("Not connected to {}.", self.host)
        } else if self.files.is_new_file() {
            match self.files.wrong_name() {
                Some(why) => why.to_owned(),
                None if self.files.replaces() => {
                    ink = look.yellow;
                    "The file that is there is replaced.".to_owned()
                }
                None => names::shown(&joined(&folder.path, self.files.name())),
            }
        } else if let Some(first) = marked.first() {
            match marked.len() {
                1 => names::shown(first),
                count => format!("{count} are chosen."),
            }
        } else if folder.is_cut() {
            format!(
                "Only the first {} of {} are shown.",
                folder.rows.len(),
                folder.total
            )
        } else {
            match folder.rows.len() {
                1 => "1 item".to_owned(),
                count => format!("{count} items"),
            }
        };
        let clear = (marked.len() > 1).then(|| {
            parts::button("remote-files-none", "Choose None", Tone::Usual, true, look).on_click(
                cx.listener(|this, _, _, cx| {
                    this.files.unmark_all();
                    cx.notify();
                }),
            )
        });
        div()
            .id("remote-files-footer")
            .debug_selector(|| "remote-files-footer".into())
            .flex_none()
            .min_h(px(metric::TOUCH))
            .flex()
            .flex_col()
            .gap(px(metric::TIGHT_GAP))
            .px(px(metric::SIDE))
            .py(px(metric::SMALL_INSET))
            .border_t_1()
            .border_color(rgb(look.line))
            .children(self.name.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(metric::GAP))
                    .child(
                        div()
                            .id("remote-files-state")
                            .debug_selector(|| "remote-files-state".into())
                            .role(Role::Status)
                            .flex_1()
                            .min_w_0()
                            .line_clamp(3)
                            .text_points(text::SECONDARY)
                            .text_color(rgb(ink))
                            .child(words),
                    )
                    .children(clear),
            )
            .into_any_element()
    }
}

impl Render for FilesSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = Look::of(window);
        let place = sheet::place(window, &self.around);
        // The word that the host wants on the button. It is yebisu's button, so
        // the word stands here, as the host's.
        let said = self.pick().map(|pick| names::shown(&pick.prompt));
        let said = said.filter(|said| !said.trim().is_empty()).map(|said| {
            div()
                .id("remote-files-said")
                .debug_selector(|| "remote-files-said".into())
                .line_clamp(2)
                .rounded(px(radius::CONTROL))
                .text_color(rgb(look.muted))
                .child(said_by(&format!("A program on {}", self.host), &said))
        });
        let top = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(metric::INLINE_GAP))
            .p(px(metric::INSET))
            .children(said)
            .child(self.render_path(&look, cx))
            .child(self.search.clone())
            .children(self.render_places(&look, cx));
        let panel = sheet::panel("remote-files-panel", self.title(), &place, &look)
            .child(self.render_header(&place, &look, cx))
            .child(top)
            .child(self.render_rows(&look, cx))
            .child(self.render_footer(&look, cx));
        sheet::behind("remote-files")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(question::ear(&cx.entity()))
            .child(panel)
    }
}

impl Asks for FilesSheet {
    fn gate(&mut self) -> &mut Gate {
        &mut self.gate
    }

    fn is_on_top(&self, window: &Window, cx: &Context<Self>) -> bool {
        !self.around.is_noted && self.has_focus(window, cx)
    }

    fn fingers_up(&mut self, _: &mut Window, _: &mut Context<Self>) {}
}

/// What tests ask.
#[cfg(test)]
impl FilesSheet {
    pub(in crate::remote_scene) const fn files(&self) -> &Files {
        &self.files
    }

    pub(in crate::remote_scene) const fn is_slow(&self) -> bool {
        self.is_slow
    }
}
