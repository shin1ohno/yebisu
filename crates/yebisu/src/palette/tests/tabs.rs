//! A tab is found in the palette by what it is called, not only by its
//! number, on both Herdrs.
use super::support::connected;
use crate::{
    app::Smoke,
    core::kin::{Fact, Facts},
    palette::model::rank_matches,
    shell::herdr2_frame::CoreStatus,
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use sheprd_commands::Command;
use std::sync::Arc;

fn first_match(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    query: &str,
) -> Option<(Command, String)> {
    view.read_with(cx, |this, _| {
        let rows = this.palette_catalog();
        let first = *rank_matches(&rows, query).first()?;
        Some((rows[first].info.command, rows[first].label.clone()))
    })
}

fn assert_found(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let Some((command, label)) = first_match(view, cx, "merge") else {
        panic!("no row for the terminal's title");
    };
    assert_eq!(command, Command::TabNumber(1), "{label}");
    assert!(
        label.contains('1') && label.contains("Merge PR 12"),
        "{label}"
    );
}

#[gpui::test]
fn issue_1679_an_unnamed_herdr1_tab_is_found_by_its_terminals_title(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, false);
    view.update(cx, |this, _| {
        let live = &mut this.terminal.live;
        for snapshot in [&mut live.snapshot, &mut live.pending_snapshot]
            .into_iter()
            .flatten()
        {
            let snapshot = Arc::make_mut(snapshot);
            for tab in &mut snapshot.tabs {
                tab.custom_label = false;
                tab.label = tab.number.to_string();
            }
            for pane in &mut snapshot.panes {
                pane.label = None;
            }
            for agent in &mut snapshot.agents {
                agent.title = None;
                agent.terminal_title_stripped = Some("Merge PR 12".into());
            }
        }
    });
    assert_found(&view, cx);
}

#[gpui::test]
fn issue_1679_an_unnamed_herdr2_tab_is_found_by_its_terminals_title(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, true);
    view.update(cx, |this, _| {
        let tabs = this.core_tabs();
        let Some(address) = tabs.first().and_then(|tab| tab.panes.first()) else {
            panic!("fixture: a first tab");
        };
        let Some(core) = &this.terminal.core else {
            panic!("core");
        };
        let mailbox = core.statuses_mailbox();
        let titled = Fact {
            title: "Merge PR 12".into(),
            ..Fact::default()
        };
        mailbox.publish_facts(Facts::from([(address.clone(), titled)]));
        mailbox.publish(vec![CoreStatus {
            address: address.clone(),
            status: None,
        }]);
    });
    assert_found(&view, cx);
}
