//! E3: a Herdr 2 link carried by ET outlives a Background and is asked on
//! the return. The link runs on a mock core; its ET session is the fake
//! (`test_support.rs`), registered under the link's generation as a dial
//! over ET registers it. Each row has a negative control: `EtCoreDropped`
//! gives the link up at the Background, `EtLossKept` keeps a parked link
//! that did not answer.
use super::{
    registry::{self, Guard},
    seam::Link,
    test_support::{FakeLink, FakeRevisions},
};
use crate::{
    app::Smoke,
    core::{Command, liveness::DEADLINE},
    core_mock,
    grace::seams,
    hosts::mutants::{self, Mutant},
};
use gpui::{AppLifecyclePhase, Entity, TestAppContext};
use sheprd_core_client::CoreBackend;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

type Row = Result<(), String>;

/// The step GPUI's clock moves by, the same as the reads of the answers.
const STEP: Duration = Duration::from_millis(50);
/// How long the app stays away in the survival row.
const AWAY: Duration = Duration::from_secs(600);

fn backend() -> Result<CoreBackend, String> {
    core_mock::recorded(false)
        .map(|(backend, _)| backend)
        .map_err(|e| format!("peer: {e}"))
}

/// Polls until `ready` holds, for at most five seconds of real time.
fn until(
    view: &Entity<Smoke>,
    cx: &mut TestAppContext,
    failure: &str,
    mut ready: impl FnMut(&mut Smoke) -> bool,
) -> Row {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            ready(this)
        }) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(failure.into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Moves GPUI's clock past the answers' deadline, a step at a time.
fn pass_the_deadline(cx: &mut TestAppContext) {
    let mut waited = Duration::ZERO;
    while waited <= DEADLINE {
        cx.executor().advance_clock(STEP);
        cx.run_until_parked();
        waited += STEP;
    }
}

/// The session with its control, its owner's revisions, and the link's
/// generation.
type Parked = (Arc<FakeLink>, Arc<dyn Link>, FakeRevisions, u64);

/// A connected `space-a` on `host`, on an iPad whose system refuses
/// background time, carried by a fake ET session that answers `alive`.
fn parked_link(
    view: &Entity<Smoke>,
    cx: &mut TestAppContext,
    host: &'static str,
    alive: bool,
) -> Result<Parked, String> {
    let core = backend()?;
    view.update(cx, |this, cx| {
        this.on_mac = false;
        this.grace.begin = seams::refused;
        this.grace.now = seams::now;
        this.setup.hosts.push(host.into());
        this.select_host(host);
        this.terminal.core_test_backend = Some(core);
        this.connect_named_core(host.into(), "space-a".into(), None, cx)
            .map_err(|e| format!("open space-a: {e}"))
    })?;
    until(view, cx, "space-a did not connect", |this| {
        this.terminal.live.connected
    })?;
    let link = FakeLink::new(alive);
    let dyn_link: Arc<dyn Link> = link.clone();
    let revisions = FakeRevisions::new((4, 4));
    let generation = view.update(cx, |this, _| this.terminal.link.generation);
    registry::insert(
        generation,
        &dyn_link,
        Arc::new(Guard::new(host, (4, 4), revisions.reader())),
    );
    Ok((link, dyn_link, revisions, generation))
}

/// Leaves for a Background without a grace: the link must stay, and no
/// command reaches it while the app is away.
fn leave(view: &Entity<Smoke>, cx: &mut TestAppContext, generation: u64) -> Row {
    view.update(cx, |this, cx| {
        this.lifecycle(AppLifecyclePhase::Background, cx);
        if this.terminal.core.is_none() {
            return Err("Background gave the ET link up".to_owned());
        }
        if this.terminal.link.generation != generation || !this.terminal.reconnect.parked {
            return Err("the ET link was not parked".to_owned());
        }
        if this.try_core_command(Command::Split).is_ok() {
            return Err("a command reached the parked link while away".to_owned());
        }
        Ok(())
    })
}

/// The parked link is still the view's, as `leave` left it.
fn leave_kept(view: &Entity<Smoke>, cx: &mut TestAppContext, generation: u64) -> Row {
    view.update(cx, |this, _| {
        let kept = this.terminal.core.is_some()
            && this.terminal.link.generation == generation
            && this.terminal.reconnect.parked
            && this.terminal.reconnect.suspended;
        if kept {
            Ok(())
        } else {
            Err("the parked link did not outlive ten minutes away".to_owned())
        }
    })
}

/// Comes back with a fresh mock core ready for a dial, if one is made.
fn come_back(view: &Entity<Smoke>, cx: &mut TestAppContext) -> Row {
    let next = backend()?;
    view.update(cx, |this, cx| {
        this.terminal.core_test_backend = Some(next);
        this.lifecycle(AppLifecyclePhase::Active, cx);
    });
    Ok(())
}

/// The row: the parked link that answers goes on with no dial.
fn answering_link_survives(cx: &mut TestAppContext) -> Row {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (link, _held, _revisions, generation) =
        parked_link(&view, cx, "e3-survive@invalid.test", true)?;
    leave(&view, cx, generation)?;
    // Ten minutes away (plan E3): nothing of the app gives the link up.
    cx.executor().advance_clock(AWAY);
    cx.run_until_parked();
    leave_kept(&view, cx, generation)?;
    come_back(&view, cx)?;
    until(&view, cx, "the parked link was not asked", |this| {
        this.grace.liveness.answered()
    })?;
    pass_the_deadline(cx);
    view.update(cx, |this, _| {
        if this.terminal.link.generation != generation {
            return Err("a parked link that answered was dialed again".to_owned());
        }
        if this.terminal.core.is_none() || !this.terminal.live.connected {
            return Err("the parked link is gone after the return".to_owned());
        }
        if this.terminal.reconnect.parked {
            return Err("the link still counts as parked".to_owned());
        }
        Ok(())
    })?;
    if (link.checks(), link.kills()) != (1, 0) {
        return Err(format!(
            "{} checks and {} kills, not one check",
            link.checks(),
            link.kills()
        ));
    }
    Ok(())
}

#[gpui::test]
fn e3_an_et_link_survives_background_and_is_checked_on_active(cx: &mut TestAppContext) {
    assert_eq!(answering_link_survives(cx), Ok(()));
}

#[gpui::test]
fn e3_nc_dropping_et_cores_at_background_fails_the_row(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::EtCoreDropped, || answering_link_survives(cx)),
        Err("Background gave the ET link up".into())
    );
}

/// The row: a parked link whose session does not answer, or was revoked
/// meanwhile, is killed and dialed again; its host's next dial is SSH.
fn lost_link_is_dialed_again(
    cx: &mut TestAppContext,
    host: &'static str,
    alive: bool,
    revoke: bool,
) -> Row {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (link, _held, revisions, generation) = parked_link(&view, cx, host, alive)?;
    leave(&view, cx, generation)?;
    if revoke {
        // A pin or the device key changed while the app was away.
        revisions.set(Some((4, 5)));
    }
    come_back(&view, cx)?;
    until(&view, cx, "the parked link was not asked", |this| {
        this.grace.liveness.answered()
    })?;
    pass_the_deadline(cx);
    let after = view.update(cx, |this, _| this.terminal.link.generation);
    if after == generation {
        return Err("the lost ET link was not dialed again".into());
    }
    if link.kills() == 0 {
        return Err("the lost ET session was not killed".into());
    }
    if !registry::take_lost(host) {
        return Err("the next dial of the host is not SSH".into());
    }
    if registry::carried(generation).is_some() {
        return Err("the lost session is still registered".into());
    }
    until(&view, cx, "the new link did not connect", |this| {
        this.terminal.live.connected && this.terminal.link.generation == after
    })
}

#[gpui::test]
fn e3_a_silent_parked_link_is_dialed_again_over_ssh(cx: &mut TestAppContext) {
    assert_eq!(
        lost_link_is_dialed_again(cx, "e3-silent@invalid.test", false, false),
        Ok(())
    );
}

#[gpui::test]
fn e3_a_parked_link_revoked_while_away_is_killed_and_dialed_again(cx: &mut TestAppContext) {
    assert_eq!(
        lost_link_is_dialed_again(cx, "e3-revoked@invalid.test", true, true),
        Ok(())
    );
}

#[gpui::test]
fn e3_nc_keeping_a_lost_parked_link_fails_the_row(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::EtLossKept, || {
            lost_link_is_dialed_again(cx, "e3-kept@invalid.test", false, false)
        }),
        Err("the lost ET link was not dialed again".into())
    );
}

/// The default: a link not carried by ET is given up at the Background as
/// before, and dialed again on the return.
#[gpui::test]
fn e3_an_ssh_link_is_given_up_at_background_as_before(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let core = backend().unwrap_or_else(|e| panic!("{e}"));
    view.update(cx, |this, cx| {
        this.on_mac = false;
        this.grace.begin = seams::refused;
        this.setup.hosts.push("e3-ssh@invalid.test".into());
        this.select_host("e3-ssh@invalid.test");
        this.terminal.core_test_backend = Some(core);
        this.connect_named_core("e3-ssh@invalid.test".into(), "space-a".into(), None, cx)
            .unwrap_or_else(|e| panic!("open space-a: {e}"));
    });
    until(&view, cx, "space-a did not connect", |this| {
        this.terminal.live.connected
    })
    .unwrap_or_else(|e| panic!("{e}"));
    view.update(cx, |this, cx| {
        this.lifecycle(AppLifecyclePhase::Background, cx);
        assert!(
            this.terminal.core.is_none(),
            "an SSH link outlived Background"
        );
        assert!(!this.terminal.reconnect.parked);
    });
}

/// Review N2's row: a manual view is not asked on the return
/// (`liveness.rs`, `ask`), so Background gives its ET link up as before ET
/// instead of parking a link nothing checks.
fn manual_view_gives_its_link_up(cx: &mut TestAppContext, host: &'static str) -> Row {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (link, _held, _revisions, _generation) = parked_link(&view, cx, host, true)?;
    view.update(cx, |this, cx| {
        this.terminal.reconnect.automatic = false;
        this.lifecycle(AppLifecyclePhase::Background, cx);
        if this.terminal.core.is_some() || this.terminal.reconnect.parked {
            return Err("a manual view parked its ET link".to_owned());
        }
        Ok(())
    })?;
    if link.checks() != 0 {
        return Err("the given-up link was asked".into());
    }
    Ok(())
}

#[gpui::test]
fn n2_a_manual_view_gives_its_et_link_up_at_background(cx: &mut TestAppContext) {
    assert_eq!(
        manual_view_gives_its_link_up(cx, "n2-manual@invalid.test"),
        Ok(())
    );
}

#[gpui::test]
fn n2_nc_parking_a_manual_view_fails_the_row(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::EtParksUnasked, || {
            manual_view_gives_its_link_up(cx, "n2-manual-nc@invalid.test")
        }),
        Err("a manual view parked its ET link".into())
    );
}
