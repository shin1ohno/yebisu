//! Simulator-gated evidence of the actual painted palette.
use crate::app::Smoke;
use gpui::{Bounds, Pixels, Window};
use serde_json::{Value, json};
use std::{cell::RefCell, rc::Rc};

pub(crate) type PaintRef = Rc<RefCell<Paint>>;

#[derive(Default)]
pub(crate) struct Paint {
    pub id: u64,
    pub frame: u64,
    pub panel: Option<[f32; 4]>,
    pub field: Option<[f32; 4]>,
    pub selected: Option<[f32; 4]>,
    pub query: String,
    pub marked_len: usize,
}

pub(super) fn rect(bounds: Bounds<Pixels>) -> [f32; 4] {
    [
        f32::from(bounds.origin.x),
        f32::from(bounds.origin.y),
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
    ]
}

impl Smoke {
    pub(crate) fn palette_qa(&self, window: &Window) -> Value {
        let Some(session) = &self.actions.palette.session else {
            return json!({"open": false, "retirement_pending": self.actions.palette.retiring.is_some(), "last_close": self.actions.palette.last_close, "last_activation": self.actions.palette.last_activation, "activation_count": self.actions.palette.activations});
        };
        let paint = session.qa.borrow();
        let rows = self.palette_catalog();
        let selected = session.selected.and_then(|selected| match selected {
            super::model::Selection::Command(command) => rows
                .iter()
                .find(|row| row.info.command == command)
                .map(|row| row.info.name),
            super::model::Selection::MissingTabs(_) => None,
        });
        let available = rows
            .iter()
            .filter(|row| row.info.command != sheprd_commands::Command::Palette && row.available)
            .count();
        let total = rows
            .iter()
            .filter(|row| row.info.command != sheprd_commands::Command::Palette)
            .count();
        let matching = if paint.query.trim().is_empty() {
            total
        } else {
            super::model::rank_matches(&rows, &paint.query).len()
        };
        json!({"open": true, "session": paint.id, "painted_session": paint.panel.map(|_| paint.id),
            "painted_frame": paint.frame, "panel_bounds": paint.panel, "field_bounds": paint.field,
            "selected_bounds": paint.selected, "host_kind": if self.terminal.core_mode { "herdr2" } else { "herdr1" },
            "entry": format!("{:?}", session.entry), "query": paint.query, "marked_len": paint.marked_len, "selected_id": selected, "matching": matching,
            "rows": rows.iter().filter(|row| row.info.command != sheprd_commands::Command::Palette).map(|row| json!({"id":row.info.name,"available":row.available,"reason":row.reason,"keys":crate::actions::presentation::shortcut_labels(&self.terminal, &self.actions, row)})).collect::<Vec<_>>(),
            "available": available, "total": total, "field_focused": session.focus.is_focused(window),
            "retirement_pending": self.actions.palette.retiring.is_some(), "last_close": self.actions.palette.last_close, "last_activation": self.actions.palette.last_activation, "activation_count": self.actions.palette.activations})
    }
}
