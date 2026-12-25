//! What the input core is told about the shown terminal: a function of what
//! is drawn, never of the reader's newer state, so that a key goes to the
//! terminal whose cursor the person sees.
use super::{Reach, Switch, Target};
use crate::{live::Live, terminal::InputTarget};
use sheprd_client::ConnectOptions;
use yebisu_input::Dest;

/// The shown terminal view, as drawn.
pub(crate) struct Drawn<'a> {
    pub live: &'a Live,
    pub generation: u64,
    /// The terminal screen is open, large enough for a pane, and its links
    /// are not put away.
    pub shown: bool,
    /// The size the host was last asked for.
    pub size: Option<ConnectOptions>,
    pub switch: &'a Switch,
}

/// The terminal's part of `yebisu_input::World`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Shown {
    pub dest: Dest<Target>,
    pub answers: Vec<(u64, Target)>,
    pub waits: Vec<u64>,
    pub reach: Vec<Target>,
}

/// `others`: the state, the generation and the switches of every view that is
/// not shown. What was typed for one of their terminals can still be sent.
pub(crate) fn dest<'a>(
    drawn: &Drawn<'a>,
    others: impl IntoIterator<Item = (&'a Live, u64, &'a Switch)>,
) -> Shown {
    let mut all = Shown {
        dest: shown(drawn),
        ..Shown::default()
    };
    let views = std::iter::once((drawn.live, drawn.generation, drawn.switch)).chain(others);
    for (live, generation, switch) in views {
        all.reach.extend(Reach::of(live).targets(generation));
        all.answers.extend_from_slice(switch.answers());
        all.waits.extend(switch.waits());
    }
    if let Dest::Expected(next) = all.dest {
        all.waits.retain(|asked| *asked != next);
    }
    all
}

fn shown(drawn: &Drawn<'_>) -> Dest<Target> {
    if !drawn.shown {
        return Dest::Gone;
    }
    if let Some(asked) = drawn.switch.asked() {
        return Dest::Expected(asked);
    }
    match place(drawn.live, drawn.generation) {
        None => Dest::Gone,
        Some((target, true)) if sized(drawn.live, drawn.size) => Dest::Live(target),
        Some((target, _)) => Dest::Pending(target),
    }
}

/// The terminal that has the focus, and whether its frame is there.
pub(crate) fn place(live: &Live, generation: u64) -> Option<(Target, bool)> {
    if !live.link_up() {
        return None;
    }
    let snapshot = live.snapshot.as_ref()?;
    let framed = live
        .surface
        .as_ref()
        .is_some_and(|surface| crate::live::coherent(snapshot, surface));
    // A popup is named by the surface alone. While the next surface is on
    // the way it is taken to stay: letters typed into it must not fall into
    // the pane below.
    let target = match live.popup() {
        Some(popup) => InputTarget::Popup(popup.to_owned()),
        None => InputTarget::Pane(snapshot.focused_pane_id.clone()?),
    };
    Some((
        Target {
            generation,
            boot: snapshot.boot_id.clone(),
            target,
        },
        framed && !live.core.first_frame,
    ))
}

fn sized(live: &Live, size: Option<ConnectOptions>) -> bool {
    size.is_none_or(|size| {
        live.surface.as_ref().is_some_and(|surface| {
            surface.frame.width == size.surface_size.cols
                && surface.frame.height == size.surface_size.rows
        })
    })
}

#[cfg(test)]
#[path = "dest_tests.rs"]
mod tests;
