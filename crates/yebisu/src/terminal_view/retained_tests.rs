#![cfg(any())] // PORTING: not adapted to the input port yet
//! A2: after Background the selected view keeps only its last coherent
//! frame on screen (`retained.rs`, `suspend.rs`). Input finds no
//! destination meanwhile; the frame goes on the view's own first coherent
//! frame, a host switch or a version mismatch, and a new surface alone is
//! never drawn with the kept snapshot. NC: `RetainKeepsLive` keeps the
//! whole Live and `RetainedPairsNewSurface` splits the pair; each fails
//! its row.
use crate::{
    app::Smoke,
    hosts::mutants::{self, Mutant},
    live::{self, Live},
    mock_peer,
};
use gpui::{AppContext, AppLifecyclePhase, Entity, TestAppContext};
use sheprd_client::ClientEvent;
use std::sync::Arc;

type Row = Result<(), String>;

const HOST: &str = "retained@invalid.test";

/// A connected Live with a coherent frame of boot `boot-v1`.
fn shown() -> Result<Live, String> {
    let mut live = Live::default();
    live.connected = true;
    let snapshot = serde_json::from_str(mock_peer::SNAPSHOT).map_err(|e| format!("fixture {e}"))?;
    live.apply(ClientEvent::Snapshot(Arc::new(snapshot)));
    live.apply(ClientEvent::Surface(Arc::new(mock_peer::surface(7))));
    Ok(live)
}

/// The selected view shows a frame; the app then leaves the screen with no
/// grace, so the link is given up at once.
fn left(cx: &mut TestAppContext) -> Result<Entity<Smoke>, String> {
    let live = shown()?;
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        this.select_host(HOST);
        this.terminal.open = true;
        this.terminal.live = live;
        let generation = this.terminal.link.generation;
        this.terminal
            .input
            .sync(&this.terminal.live, generation, None);
        if this.terminal.coherent_frame().is_none() {
            return Err("the fixture shows no frame".to_owned());
        }
        this.lifecycle(AppLifecyclePhase::Background, cx);
        Ok(())
    })?;
    Ok(view)
}

/// The kept frame, as the paint asks for it.
fn drawn(this: &mut Smoke) -> Option<crate::terminal_view::retained::Frame> {
    let selection = this.board.selection;
    this.terminal.retained_frame(selection)
}

/// Typing finds no destination, as a frame drawn with the view's input
/// state would offer it; the old frame stays drawn.
fn reconnect_takes_no_input(cx: &mut TestAppContext) -> Row {
    let view = left(cx)?;
    view.update(cx, |this, _| {
        let generation = this.terminal.link.generation;
        let size = this.terminal.size;
        this.terminal
            .input
            .sync(&this.terminal.live, generation, size);
        this.terminal.input.fresh_gesture();
        if this
            .terminal
            .input
            .commit("typed while reconnecting")
            .is_some()
        {
            return Err("input typed while reconnecting found a destination".into());
        }
        let Some((snapshot, surface)) = drawn(this) else {
            return Err("Background dropped the last frame".into());
        };
        if !live::coherent(&snapshot, &surface) || surface.projection_revision != 7 {
            return Err("the kept frame is not the one shown".into());
        }
        Ok(())
    })
}

/// A surface of a new boot alone is not drawn with the kept snapshot.
fn new_surface_alone(cx: &mut TestAppContext) -> Row {
    let view = left(cx)?;
    view.update(cx, |this, _| {
        let mut surface = mock_peer::surface(9);
        surface.boot_id = "boot-v2".into();
        this.terminal.live.surface = Some(Arc::new(surface));
        let Some((snapshot, surface)) = drawn(this) else {
            return Err("a new surface alone dropped the kept frame".into());
        };
        if !live::coherent(&snapshot, &surface) || surface.boot_id != "boot-v1" {
            return Err("the kept snapshot was drawn with a new surface".into());
        }
        Ok(())
    })
}

#[gpui::test]
fn a2_the_reconnect_shows_the_last_frame_and_takes_no_input(cx: &mut TestAppContext) {
    assert_eq!(reconnect_takes_no_input(cx), Ok(()));
}

#[gpui::test]
fn a2_nc_keeping_the_live_fails_the_row(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::RetainKeepsLive, || reconnect_takes_no_input(cx)),
        Err("input typed while reconnecting found a destination".into())
    );
}

#[gpui::test]
fn a2_a_new_surface_alone_keeps_the_pair(cx: &mut TestAppContext) {
    assert_eq!(new_surface_alone(cx), Ok(()));
}

#[gpui::test]
fn a2_nc_splitting_the_pair_fails_the_row(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::RetainedPairsNewSurface, || new_surface_alone(cx)),
        Err("the kept snapshot was drawn with a new surface".into())
    );
}

#[gpui::test]
fn a2_the_views_own_frame_replaces_the_kept_one(cx: &mut TestAppContext) {
    let view = left(cx).unwrap_or_else(|e| panic!("{e}"));
    let live = shown().unwrap_or_else(|e| panic!("{e}"));
    view.update(cx, |this, _| {
        assert!(drawn(this).is_some());
        this.terminal.live = live;
        assert!(drawn(this).is_none(), "the kept frame outlived the new one");
        assert!(!this.terminal.retains_frame());
    });
}

#[gpui::test]
fn a2_a_host_switch_drops_the_kept_frame(cx: &mut TestAppContext) {
    let view = left(cx).unwrap_or_else(|e| panic!("{e}"));
    view.update(cx, |this, _| {
        let selection = this.board.selection;
        this.select_host("other@invalid.test");
        this.select_host(HOST);
        assert_ne!(this.board.selection, selection);
        assert!(drawn(this).is_none(), "the kept frame survived a switch");
        assert!(!this.terminal.retains_frame());
    });
}

#[gpui::test]
fn a2_a_version_mismatch_drops_the_kept_frame(cx: &mut TestAppContext) {
    let view = left(cx).unwrap_or_else(|e| panic!("{e}"));
    view.update(cx, |this, _| {
        this.terminal.live.apply(ClientEvent::VersionMismatch(
            sheprd_client::VersionMismatch::DaemonOutdated {
                server_version: Some("0.8".into()),
            },
        ));
        assert!(this.terminal.live.version_mismatch.get().is_some());
        assert!(drawn(this).is_none(), "the kept frame survived a mismatch");
    });
}

#[gpui::test]
fn a2_background_without_a_frame_keeps_none(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        this.select_host(HOST);
        this.terminal.open = true;
        this.lifecycle(AppLifecyclePhase::Background, cx);
        assert!(!this.terminal.retains_frame());
    });
}
