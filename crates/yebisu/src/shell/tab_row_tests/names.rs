//! What the tab row calls a tab.
use super::*;
use crate::shell::{
    rename::RenameObject,
    shared_doc_rig::{Shared, block, tab},
};
use gpui::TestAppContext;
use serde_json::json;

/// A tab without a name of its own follows its agent's session title; the
/// title is never offered as its name.
#[gpui::test]
fn issue_1031_an_unnamed_tab_follows_its_agents_session_title(cx: &mut TestAppContext) {
    let mut logs = tab("b", "row", vec![block("t2")]);
    logs["name"] = json!("logs");
    let doc = json!({"spaces": [{"id": "sp1", "name": "One",
        "tabs": [tab("a", "row", vec![block("t1")]), logs]}]});
    let (shared, cx) = Shared::open(cx, "tab-titles", doc.clone(), &["t1", "t2"]);
    let title = |title: &str| {
        let status = |title: &str| json!({"app": "omp", "state": "working", "title": title});
        for (terminal, title) in [("t1", title), ("t2", "another session")] {
            let fields = json!({"status": status(title)});
            shared.host.doc().describe(terminal, fields);
        }
        shared.host.doc().missed();
    };
    let names = |this: &Smoke| {
        let tabs = this.row_tabs().into_iter();
        tabs.map(|(_, name, _)| name).collect::<Vec<_>>()
    };
    for (session, shown) in [
        ("π > testtest", "1 · π > testtest"),
        ("fix login", "1 · fix login"),
    ] {
        title(session);
        shared.until(cx, shown, |this| names(this)[0] == shown);
        shared.view.read_with(cx, |this, _| {
            assert_eq!(names(this)[1], "2 · logs", "a given name stays");
            // What the rename field opens with.
            let own = |id: &str| {
                let names = this.doc_names();
                names.map(|names| names.name(&RenameObject::Tab(id.into())))
            };
            assert_eq!(
                (own("a"), own("b")),
                (Some(String::new()), Some("logs".into()))
            );
        });
    }
    assert_eq!(shared.doc(), doc, "the title is not written");
}
