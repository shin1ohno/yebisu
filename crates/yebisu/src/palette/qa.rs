//! Simulator-gated evidence of the actual painted palette. A device session
//! records the palette's state from here too, without the painted bounds.
use crate::app::Smoke;
use gpui::Window;
#[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
use gpui::{Bounds, Pixels};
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

#[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
pub(super) fn rect(bounds: Bounds<Pixels>) -> [f32; 4] {
    [
        f32::from(bounds.origin.x),
        f32::from(bounds.origin.y),
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
    ]
}

impl Smoke {
    /// The rows in the order they are listed, by the names of their commands.
    #[cfg(any(test, feature = "device-check"))]
    pub(crate) fn palette_listed(&self, query: Option<&str>) -> Vec<&'static str> {
        use super::model::{BrowseRow, browse, rank_matches};
        let rows = self.palette_catalog();
        let Some(query) = query else {
            return Vec::new();
        };
        if query.trim().is_empty() {
            let listed = browse(&rows).into_iter();
            return listed
                .map(|(_, row)| match row {
                    BrowseRow::Command(index) => rows[index].info.name,
                    BrowseRow::MissingTabs { .. } => "missing_tabs",
                })
                .collect();
        }
        let found = rank_matches(&rows, query).into_iter();
        found.map(|index| rows[index].info.name).collect()
    }

    pub(crate) fn palette_qa(&self, window: &Window) -> Value {
        let Some(session) = &self.actions.palette.session else {
            #[cfg(target_os = "ios")]
            let native_status = self.native_retirement_status();
            #[cfg(not(target_os = "ios"))]
            let native_status: Option<&str> = None;
            return json!({"open": false, "retirement_pending": self.actions.palette.retiring.is_some(), "restore_pending": self.terminal.restore_keys, "retirement_reason": self.retirement.reason, "native_retirement": native_status, "last_close": self.actions.palette.last_close, "last_activation": self.actions.palette.last_activation, "activation_count": self.actions.palette.activations, "refused_count": self.actions.palette.refusals});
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
        let (available, total) = super::model::counts(&rows);
        let matching = if paint.query.trim().is_empty() {
            total
        } else {
            super::model::rank_matches(&rows, &paint.query).len()
        };
        json!({"open": true, "session": paint.id, "painted_session": paint.panel.map(|_| paint.id),
            "painted_frame": paint.frame, "panel_bounds": paint.panel, "field_bounds": paint.field,
            "selected_bounds": paint.selected, "host_kind": if self.terminal.core_mode { "herdr2" } else { "herdr1" },
            "entry": format!("{:?}", session.entry), "shortcut_style": if self.actions.herdr_prefix { "herdr-prefix" } else { "ipad" }, "query": paint.query, "marked_len": paint.marked_len, "selected_id": selected, "matching": matching,
            "rows": rows.iter().filter(|row| row.info.command != sheprd_commands::Command::Palette).map(|row| json!({"id":row.info.name,"available":row.available,"reason":row.reason,"keys":crate::actions::presentation::shortcut_labels(&self.terminal, &self.actions, row)})).collect::<Vec<_>>(),
            "available": available, "total": total, "field_focused": session.focus.is_focused(window),
            "retirement_pending": self.actions.palette.retiring.is_some(), "last_close": self.actions.palette.last_close, "last_activation": self.actions.palette.last_activation, "activation_count": self.actions.palette.activations, "refused_count": self.actions.palette.refusals})
    }
}

/// A Simulator-only private peer for the palette's end-to-end tests. The
/// existing peer flags also enable their receiving-side JSONL observations.
#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
pub(crate) fn fixture_kind() -> Option<&'static str> {
    match std::env::var("YEBISU_PALETTE_QA").ok()?.as_str() {
        "herdr1" if std::env::var_os("YEBISU_TERMINAL_QA").is_some() => Some("herdr1"),
        "herdr2" if std::env::var_os("YEBISU_CORE_QA").is_some() => Some("herdr2"),
        _ => None,
    }
}

#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
pub(crate) fn launch_fixture(smoke: &mut Smoke, cx: &mut gpui::Context<Smoke>) -> bool {
    let Some(kind) = fixture_kind() else {
        return false;
    };
    smoke.setup.busy = false;
    smoke.start_settings(cx);
    if kind == "herdr1" {
        smoke.terminal.reconnect.begin("qa@private-peer".into());
        let generation = smoke.terminal.link.reset();
        smoke
            .terminal
            .link
            .install(generation, crate::mock_peer::connect());
        smoke.terminal.open = true;
        smoke.terminal.needs_focus = true;
    } else {
        smoke.setup_input.set_text("qa@private-core".into());
        smoke.connect_core(cx);
    }
    cx.notify();
    true
}
