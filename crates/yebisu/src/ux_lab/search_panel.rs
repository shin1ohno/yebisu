//! The search panel iPadOS shows over the app (herdr-uikit's native search):
//! a stand-in with its own measures, drawn for the eye and the finger only.
//! It is UIKit's on the iPad, so it is modelled, like the software keyboard.
use super::{
    screen::{Control, Look},
    sight::{self, SeenMark, SeenText},
};
use crate::shell::search::{
    DismissReason, Restored, SearchEvent, SearchItem, SearchResults, tests::RecordedSearch,
};
use gpui::{Bounds, Pixels, Point, Rgba, point, px, rgb, size};
use std::time::Duration;

/// UIKit's popover fades in and out over about this long.
const FADE: Duration = Duration::from_millis(250);
// herdr-uikit `window/native_modal/panel.rs`: the header, a row, and a
// section's title with the space above it.
const HEADER: f32 = 134.0;
const ROW: f32 = 44.0;
const SECTION: f32 = 50.0;
const BACKGROUND: u32 = 0x002b_2933;
const TEXT: u32 = 0x00d8_dee9;
const SECONDARY: u32 = 0x00ac_b2bb;
const ACCENT: u32 = 0x0088_c0d0;

/// What a touch on the panel's part of the screen came to.
pub(crate) enum Hit {
    Row(u64),
    Cancel,
    Field,
    Nothing,
    Outside,
}

#[derive(Default)]
enum State {
    #[default]
    Closed,
    Opening(Duration),
    Open,
    /// The time left, then first responder goes back to the app.
    Closing(Duration),
}

#[derive(Default)]
pub(crate) struct SearchPanel {
    pub(crate) presenter: RecordedSearch,
    presented: usize,
    state: State,
    query: String,
    /// The window's part it covers.
    area: Bounds<Pixels>,
}

impl SearchPanel {
    /// The panel has the keyboard and the touches.
    pub(crate) fn is_up(&self) -> bool {
        !matches!(self.state, State::Closed)
    }

    /// One frame; `bottom` is the top of the software keyboard.
    pub(crate) fn step(&mut self, frame: Duration, bottom: f32) {
        if self.presenter.presents() > self.presented {
            self.presented = self.presenter.presents();
            let request = self.presenter.request();
            self.query = request.query;
            let anchor = request.anchor;
            // Below its anchor, centred on it, 10 pt from the edges.
            let left = f32::from(anchor.center().x) - request.width / 2.0;
            self.area = Bounds {
                origin: point(px(left.max(10.0)), anchor.bottom() + px(8.0)),
                size: size(px(request.width), px(request.height)),
            };
            self.state = State::Opening(FADE);
        }
        let room = px(bottom - 10.0) - self.area.origin.y;
        self.area.size.height = self.area.size.height.max(px(200.0)).min(room);
        let dismissed = self.presenter.0.borrow_mut().dismissed.pop();
        self.state = match std::mem::take(&mut self.state) {
            State::Opening(left) if left > frame => State::Opening(left - frame),
            State::Opening(_) => {
                self.presenter.push(SearchEvent::Opened);
                State::Open
            }
            State::Open => match dismissed {
                Some(id) => self.close(DismissReason::Selected(id)),
                None => State::Open,
            },
            State::Closing(left) if left > frame => State::Closing(left - frame),
            State::Closing(_) => {
                self.presenter
                    .push(SearchEvent::InputRestored(Restored::Text));
                State::Closed
            }
            State::Closed => State::Closed,
        };
    }

    fn close(&self, reason: DismissReason) -> State {
        self.presenter.push(SearchEvent::Dismissed(reason));
        State::Closing(FADE)
    }

    pub(crate) fn dismiss(&mut self, reason: DismissReason) {
        if matches!(self.state, State::Open) {
            self.state = self.close(reason);
        }
    }

    /// Text typed into the field; `None` deletes the last character.
    pub(crate) fn type_text(&mut self, text: Option<&str>) {
        match text {
            Some(text) => self.query.push_str(text),
            None => drop(self.query.pop()),
        }
        self.presenter
            .push(SearchEvent::QueryChanged(self.query.clone()));
    }

    /// The rows in sight, with the revision a touch on them names.
    fn rows(&self) -> (u64, SearchResults, Vec<(Bounds<Pixels>, SearchItem, bool)>) {
        let (revision, results) = self.presenter.shown();
        let mut rows = Vec::new();
        let mut top = self.area.origin.y + px(HEADER);
        for section in &results.sections {
            top += px(SECTION);
            for item in &section.items {
                let at = Bounds {
                    origin: point(self.area.origin.x, top),
                    size: size(self.area.size.width, px(ROW)),
                };
                if at.bottom() <= self.area.bottom() {
                    let agent = section.title == crate::shell::search::results::AGENTS;
                    rows.push((at, item.clone(), agent));
                }
                top += px(ROW);
            }
        }
        (revision, results, rows)
    }

    fn cancel(&self) -> Bounds<Pixels> {
        Bounds {
            origin: point(self.area.right() - px(96.0), self.area.origin.y + px(8.0)),
            size: size(px(80.0), px(32.0)),
        }
    }

    fn field(&self) -> Bounds<Pixels> {
        Bounds {
            origin: self.area.origin + point(px(16.0), px(48.0)),
            size: size(self.area.size.width - px(32.0), px(36.0)),
        }
    }

    pub(crate) fn hit(&self, at: Point<Pixels>) -> Hit {
        if !self.area.contains(&at) {
            return Hit::Outside;
        }
        let (_, _, rows) = self.rows();
        if let Some((_, item, _)) = rows.iter().find(|(row, _, _)| row.contains(&at)) {
            Hit::Row(item.id)
        } else if self.cancel().contains(&at) {
            Hit::Cancel
        } else if self.field().contains(&at) {
            Hit::Field
        } else {
            Hit::Nothing
        }
    }

    /// The name of what a touch at `at` presses, as `look` names it.
    pub(crate) fn name_at(&self, at: Point<Pixels>) -> Option<String> {
        match self.hit(at) {
            Hit::Row(id) => {
                let (_, _, rows) = self.rows();
                let row = rows.iter().find(|(_, item, _)| item.id == id)?;
                Some(row_name(&row.1, row.2))
            }
            Hit::Cancel | Hit::Outside => Some("native-search-close".into()),
            Hit::Field => Some("native-search-field".into()),
            Hit::Nothing => None,
        }
    }

    /// A finger lifted at `at`.
    pub(crate) fn tap(&mut self, at: Point<Pixels>) {
        if !matches!(self.state, State::Open) {
            return;
        }
        match self.hit(at) {
            Hit::Row(id) => {
                let revision = self.presenter.shown().0;
                self.presenter.push(SearchEvent::Selected { id, revision });
            }
            Hit::Cancel => self.dismiss(DismissReason::Cancel),
            Hit::Outside => self.dismiss(DismissReason::OutsideTap),
            Hit::Field | Hit::Nothing => {}
        }
    }

    /// Puts the panel over what the app drew.
    pub(crate) fn cover(&self, look: &mut Look) {
        if !matches!(self.state, State::Open) {
            return;
        }
        look.texts
            .retain(|text| !self.area.contains(&text.bounds.center()));
        look.marks
            .retain(|mark| !self.area.contains(&mark.at.center()));
        // A touch beside the panel only closes it.
        look.controls.clear();
        let (_, results, rows) = self.rows();
        let field = self.field();
        look.texts
            .push(words(&self.query, field.origin, 17.0, TEXT));
        let status = results.status.unwrap_or_default();
        let at = self.area.origin + point(px(16.0), px(92.0));
        look.texts.push(words(&status, at, 12.0, SECONDARY));
        let mut control = |name: String, at| look.controls.push(Control { name, at });
        control("native-search-field".into(), field);
        control("native-search-close".into(), self.cancel());
        for (at, item, agent) in &rows {
            control(row_name(item, *agent), *at);
        }
        look.texts.push(words(
            "Cancel",
            self.cancel().origin + point(px(12.0), px(8.0)),
            15.0,
            ACCENT,
        ));
        for (at, item, _) in rows {
            let left = at.origin + point(px(36.0), px(5.0));
            look.texts.push(words(&item.title, left, 13.0, TEXT));
            let below = left + point(px(0.0), px(18.0));
            look.texts.push(words(&item.detail, below, 12.0, SECONDARY));
            if let Some(dot) = item.dot {
                look.marks.push(SeenMark {
                    at: Bounds {
                        origin: at.origin + point(px(16.0), px(17.0)),
                        size: size(px(10.0), px(10.0)),
                    },
                    color: rgb(dot),
                    contrast: sight::contrast(rgb(dot), rgb(BACKGROUND)),
                });
            }
        }
    }
}

fn row_name(item: &SearchItem, agent: bool) -> String {
    let kind = if agent { "row" } else { "space" };
    format!("native-search-{kind}-{}", item.id)
}

fn words(text: &str, at: Point<Pixels>, font_size: f32, color: u32) -> SeenText {
    let (fg, bg): (Rgba, Rgba) = (rgb(color), rgb(BACKGROUND));
    let wide = |c: char| if c.is_ascii() { 0.52 } else { 1.0 };
    let width = text.chars().map(wide).sum::<f32>() * font_size;
    SeenText {
        text: text.into(),
        bounds: Bounds {
            origin: at,
            size: size(px(width), px(font_size)),
        },
        font_size,
        fg,
        bg,
        contrast: sight::contrast(fg, bg),
        visible: 1.0,
    }
}
