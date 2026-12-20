//! A0: Background gives up the selected and every hidden view's link
//! (`suspend.rs`), exactly as `reconnect.rs` did before the move. NC:
//! `SuspendKeepsLinks` keeps the links, and the row fails on the selected one.
use crate::{
    app::Smoke,
    hosts::mutants::{self, Mutant},
    mock_peer,
};
use gpui::{AppContext, AppLifecyclePhase, TestAppContext};

type Row = Result<(), String>;

const SELECTED: &str = "selected-peer";
const HIDDEN: &str = "hidden-peer";

fn background_gives_up_links(cx: &mut TestAppContext) -> Row {
    let view = cx.new(Smoke::new);
    let selected = mock_peer::connect().map_err(|e| format!("peer: {e}"))?;
    let hidden = mock_peer::connect().map_err(|e| format!("peer: {e}"))?;
    view.update(cx, |this, cx| {
        this.select_host(SELECTED);
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(selected));
        let other = this.board.hidden.entry(HIDDEN.into()).or_default();
        other.reconnect.begin(HIDDEN.into());
        let generation = other.link.reset();
        other.link.install(generation, Ok(hidden));
        this.lifecycle(AppLifecyclePhase::Background, cx);
        if this.terminal.link.handle.is_some() {
            return Err("selected link kept its handle".into());
        }
        if this
            .board
            .hidden
            .get(HIDDEN)
            .is_none_or(|other| other.link.handle.is_some())
        {
            return Err("hidden link kept its handle".into());
        }
        if !this.terminal.reconnect.suspended {
            return Err("not suspended".into());
        }
        Ok(())
    })
}

#[gpui::test]
fn a0_background_gives_up_every_link(cx: &mut TestAppContext) {
    assert_eq!(background_gives_up_links(cx), Ok(()));
}

#[gpui::test]
fn a0_nc_kept_links_fail_the_row(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::SuspendKeepsLinks, || background_gives_up_links(cx)),
        Err("selected link kept its handle".into())
    );
}
