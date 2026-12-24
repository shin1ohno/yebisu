//! Panes of the shared layout that the iPad names but does not draw, and the
//! names people gave the ones it does.
use super::*;
use crate::shell::{
    herdr2_frame::sidebar::herdr2_hosts,
    shared_doc_rig::{Shared, block, redraw, tab},
};
use gpui::TestAppContext;
use serde_json::json;

#[gpui::test]
fn issue_1210_a_tab_of_mod_panes_says_what_is_open(cx: &mut TestAppContext) {
    let ask = json!({"id": "pm", "type": "block", "content": {"mod": "ask", "props": {}}});
    let notes = json!({"id": "pn", "type": "block", "content": {"mod": "notes"}});
    let doc = json!({"spaces": [{"id": "sp1", "name": "One", "tabs": [
        tab("tb1", "row", vec![block("t1"), ask]),
        tab("tb2", "row", vec![notes]),
    ]}]});
    let (shared, cx) = Shared::open(cx, "mod-panes", doc.clone(), &["t1"]);
    shared.view.read_with(cx, |this, _| {
        let row = herdr2_hosts(&this.shell.sidebar, &this.terminal, &this.board.hidden);
        assert_eq!(row[0].spaces[0].tabs, 2);
        assert_eq!(this.core_tabs().len(), 2, "the strip has both tabs");
        assert!(this.other_panes_shown().is_none(), "t1 is drawn");
    });
    // The … menu names the pane beside t1.
    shared.view.update(cx, |this, cx| {
        this.shell.frame.overflow_open = true;
        cx.notify();
    });
    redraw(cx);
    assert!(cx.debug_bounds("shell-overflow-other-0").is_some());
    shared.view.update(cx, |this, _| {
        this.shell.frame.overflow_open = false;
        let generation = this.terminal.link.generation;
        this.core_tab_action("mod-panes", generation, "tb2", false)
            .unwrap_or_else(|e| panic!("select: {e}"));
    });
    shared.until(cx, "the mod's tab", |this| {
        this.other_panes_shown().as_deref() == Some("notes")
    });
    assert!(cx.debug_bounds("other-panes").is_some());
    // It cannot be closed from here, and the connection is well.
    shared.view.update(cx, |this, _| {
        this.core_command(crate::core::Command::CloseTab("tb2".into()));
    });
    shared.until(cx, "the refusal", |this| {
        this.terminal.live.status.contains("can't be changed")
    });
    // A new tab opens from it all the same.
    shared.view.update(cx, |this, _| {
        this.run_action(sheprd_commands::Command::Tab)
            .unwrap_or_else(|e| panic!("new tab: {e}"));
    });
    shared.until(cx, "the new tab", |this| {
        this.core_tabs().len() == 3 && this.other_panes_shown().is_none()
    });
    // Closed on the computer: no longer listed.
    let mut doc = shared.doc();
    if let Some(tabs) = doc["spaces"][0]["tabs"].as_array_mut() {
        tabs.remove(1);
    }
    shared.host.doc().set_external(doc);
    shared.until(cx, "the mod's tab is gone", |this| {
        this.core_tabs().len() == 2
    });
}

#[gpui::test]
fn issue_1401_a_renamed_pane_is_found_by_its_name(cx: &mut TestAppContext) {
    let titled = |address: &str| {
        let mut pane = block(address);
        pane["title"] = json!("pj\nlab");
        pane
    };
    let doc = |both: bool| {
        let first = if both { titled("t2") } else { block("t2") };
        json!({"spaces": [{"id": "sp1", "name": "One", "tabs": [
            tab("tb1", "row", vec![first, titled("t3")]),
        ]}]})
    };
    let (shared, cx) = Shared::open(cx, "pane-names", doc(false), &["t2", "t3"]);
    let found = |this: &Smoke| {
        let statuses = ["t2", "t3"].map(|address| crate::shell::herdr2_frame::CoreStatus {
            address: address.into(),
            status: serde_json::from_value(json!({"app": "pi", "state": "working", "title": "pi"}))
                .unwrap_or_else(|e| panic!("status: {e}")),
        });
        let core = this.terminal.core.as_ref();
        let sessions = core.map(|core| core.sessions(this.terminal.live.input_epoch));
        let state = crate::shell::sidebar::SidebarState::default();
        let (_, lines) = crate::shell::herdr2_frame::session::catalog_content(
            "pane-names",
            1,
            "default",
            &sessions.unwrap_or_default(),
            &statuses,
            &state,
        );
        let lines = crate::shell::filter::filter_lines(lines, &[], "lab");
        let lines = lines.into_iter();
        lines
            .map(|line| (line.row.identity.pane, line.shown))
            .collect::<Vec<_>>()
    };
    shared.view.read_with(cx, |this, _| {
        assert_eq!(found(this), [("t3".to_owned(), "pj lab".to_owned())]);
        // So does the question that closes it, and the pane's frame.
        let kind = crate::shell::HerdrKind::Herdr2;
        assert_eq!(this.terminal_name(kind, "t3"), "pj lab");
        let epoch = this.terminal.live.input_epoch;
        let names = this.terminal.core.as_ref().map(|c| c.given_names(epoch));
        let names = names.unwrap_or_default();
        assert_eq!(names.get("t3").map(String::as_str), Some("pj lab"));
        let tab = this.core_tabs().remove(0);
        assert_eq!(tab.blocks.name_of(tab.panes.get(1)), Some("pj lab"));
        assert_eq!(tab.blocks.name_of(tab.panes.first()), None);
    });
    shared.host.doc().set_external(doc(true));
    shared.until(cx, "both named", |this| found(this).len() == 2);
    shared.view.read_with(cx, |this, _| {
        let found = found(this);
        assert!(found.iter().all(|(_, shown)| shown.contains("pj lab")));
        assert_ne!(found[0].1, found[1].1, "two of one name look the same");
    });
}
