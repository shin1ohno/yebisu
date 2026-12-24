//! Pulling a list down past its top: letting go opens search.

/// How far down the finger must be from where it started when it lets go, in
/// points.
pub const PULL: f32 = 64.0;
/// From here on the list says what letting go does.
const SHOWN: f32 = 12.0;

/// One pull. Only the finger counts: what a list coasts after the finger
/// left comes after `end`, and moves nothing here.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pull {
    /// The travel down since the finger moved, while it holds a list that
    /// was at its top.
    down: Option<f32>,
}

impl Pull {
    /// A finger starts to move the list.
    pub fn begin(&mut self, at_top: bool) {
        self.down = at_top.then_some(0.0);
    }

    /// The finger moved by `dy`, down is more. True when what the list shows
    /// of the pull changed.
    pub fn moved(&mut self, dy: f32) -> bool {
        let before = (self.shown(), self.ready());
        if let Some(down) = &mut self.down
            && dy.is_finite()
        {
            *down += dy;
        }
        before != (self.shown(), self.ready())
    }

    /// The finger let go. True when that opens search.
    pub fn end(&mut self) -> bool {
        let ready = self.ready();
        self.down = None;
        ready
    }

    /// The gesture was taken away.
    pub fn cancel(&mut self) {
        self.down = None;
    }

    /// The list shows that it is pulled.
    pub fn shown(&self) -> bool {
        self.down.is_some_and(|down| down >= SHOWN)
    }

    /// Letting go now opens search.
    pub fn ready(&self) -> bool {
        self.down.is_some_and(|down| down >= PULL)
    }
}
