//! A tap counts only for what its owner has seen. Where a tap changed the card,
//! another button may lie under the finger already, and the second tap of a tired
//! hand would give a reason, an answer or a result that nobody meant.
use super::{Card, Edge, Placed, State, place::Side, qa_ax};
use crate::app::Smoke;
use gpui::{App, ClickEvent, Context, Window};
use std::time::{Duration, Instant};

/// Nobody reads a button and taps it sooner, and a second tap comes within about
/// 350 ms.
pub(in super::super) const READING: Duration = Duration::from_millis(500);

/// Everything that decides which button lies where.
#[derive(Clone, PartialEq)]
struct Face {
    card: Option<Card>,
    /// Nothing for a page over the whole app.
    place: Option<(Edge, Side, bool)>,
    reasons: bool,
    confirm: bool,
}

/// The card as it was drawn last, and since when it looks like that.
#[derive(Default)]
pub(super) struct Read {
    face: Option<(Face, Instant)>,
    was_over: bool,
}

impl Read {
    /// Whether the card has been there long enough to be read.
    pub(super) fn is_over(&self, now: Instant) -> bool {
        let since = self.face.as_ref().map(|(_, since)| *since);
        since.is_none_or(|since| now.saturating_duration_since(since) >= READING)
    }

    /// The same when it was drawn last, for a UI test.
    pub(super) fn was_over(&self) -> bool {
        self.was_over
    }
}

/// The card is drawn now, in this place.
pub(super) fn drawn(app: &mut Smoke, placed: Option<Placed>, cx: &mut Context<Smoke>) {
    let now = cx.background_executor().now();
    let check = &mut app.device_check;
    let mut card = check.card.clone();
    match &mut card {
        // A button that begins to work stays where it was.
        Some(Card::Start(start)) => start.ready = false,
        Some(Card::Summary(summary)) => summary.ready = false,
        // While a key hangs or a program prints, the reason of a failure grows all
        // the time. That must not take the buttons away.
        Some(Card::Step(step)) => {
            for claim in &mut step.claims {
                if let State::Wrong(why) = &mut claim.state {
                    why.clear();
                }
                claim.notes = claim.notes.take().map(|_| String::new());
            }
        }
        _ => {}
    }
    let face = Face {
        card,
        place: placed.map(|placed| (placed.edge, placed.side, placed.pill)),
        reasons: check.look.reasons,
        confirm: check.look.confirm.is_some(),
    };
    let read = &mut check.look.read;
    if read.face.as_ref().is_none_or(|(known, _)| *known != face) {
        read.face = Some((face, now));
        if qa_ax::enabled() {
            // A UI test hears when its next tap counts.
            cx.spawn(async move |weak, cx| {
                cx.background_executor().timer(READING).await;
                let _ = weak.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
    }
    read.was_over = read.is_over(now);
}

/// What a tap on a button of the card does.
pub(super) fn on_tap(
    cx: &mut Context<Smoke>,
    act: impl Fn(&mut Smoke, &mut Context<Smoke>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |this, _, _, cx| {
        let now = cx.background_executor().now();
        if this.device_check.look.read.is_over(now) {
            act(this, cx);
        }
    })
}
