use crate::app::Smoke;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

impl Smoke {
    pub(crate) fn touch_selection_qa(&self) -> Value {
        let selection = self.handoff.selection.as_ref();
        let text =
            selection.and_then(|s| s.surface_text(self.terminal.live.surface.as_ref()?, false));
        json!({
            "owned": self.handoff.touch_owner.is_some(),
            "anchor": selection.map(|s| s.anchor),
            "end": selection.map(|s| s.end),
            "dragging": selection.is_some_and(|s| s.dragging),
            "bytes": text.as_ref().map(|s| s.len()),
            "sha256": text.as_ref().map(|s| Sha256::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>()),
        })
    }
}

/// Read the pasteboard after Copy so the QA receipt describes the receiving state.
pub(crate) fn record_copy(cx: &mut gpui::App) {
    if !crate::qa_ax::enabled() {
        return;
    }
    let text = cx.read_from_clipboard().and_then(|item| item.text());
    let receipt = json!({
        "bytes": text.as_ref().map(|s| s.len()),
        "sha256": text.as_ref().map(|s| Sha256::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>()),
    });
    crate::qa_ax::report("touch_clipboard", || receipt);
    crate::qa_ax::count("touch_copied");
}
