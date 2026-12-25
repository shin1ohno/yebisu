//! Fingers: time to reach a target and where the finger really lands.
use super::{Person, Rect};

impl Person {
    /// Seconds from the decision to lift-off, without noise: Fitts in two
    /// dimensions with the target's nominal size (S2).
    pub(crate) fn mean_tap(&self, from: (f32, f32), target: Rect, points_per_mm: f32) -> f64 {
        let from = self.thumb_for(target).map_or(from, |(_, at)| at);
        let (x, y) = target.centre();
        let mm = f64::from(points_per_mm);
        let distance = f64::from(x - from.0).hypot(f64::from(y - from.1)) / mm;
        let size = (f64::from(target.w.min(target.h)) / mm).max(0.5);
        let bits = (distance / size + 1.0).log2();
        let seconds = self.traits.a_s + self.traits.b_s_per_bit * bits;
        let (times, extra) = self.stretch(target, points_per_mm);
        self.slow(seconds * times + extra)
    }

    /// One aimed tap: seconds until lift-off, and the lift-off point. Whether
    /// it hits is for the app's own hit testing to say.
    pub(crate) fn tap(
        &mut self,
        from: (f32, f32),
        target: Rect,
        points_per_mm: f32,
    ) -> (f64, (f32, f32)) {
        let cv = self.shared.trial_cv_motor.value;
        let mean = self.mean_tap(from, target, points_per_mm);
        let seconds = self.luck.motor.lognormal(mean, cv);
        let landing = self.land(target, points_per_mm);
        if let Some((side, _)) = self.thumb_for(target) {
            self.thumbs[side] = Some(landing);
        }
        (seconds, landing)
    }

    /// The scatter of S2 around the centre, sigma^2 = alpha * W^2 + sigma_a^2
    /// on each axis, not measured beyond 10 mm.
    fn land(&mut self, target: Rect, points_per_mm: f32) -> (f32, f32) {
        let (alpha, fixed) = (self.shared.alpha.value, self.shared.sigma_a2_mm2.value);
        let cap = self.shared.spread_width_cap_mm.value;
        let mult = self.traits.sigma_mult;
        let mm = f64::from(points_per_mm);
        let sigma = |points: f32| {
            let size = (f64::from(points) / mm).min(cap);
            mult * (alpha * size * size + fixed).sqrt() * mm
        };
        let (x, y) = target.centre();
        let dx = sigma(target.w) * self.luck.motor.normal();
        let dy = sigma(target.h) * self.luck.motor.normal();
        (x + dx as f32, y + dy as f32)
    }

    /// How long the finger rests on the glass (S2); inside the time of `tap`.
    pub(crate) fn contact(&self) -> f64 {
        self.shared.contact_s.value
    }

    /// One flick, finger down to finger up (S7).
    pub(crate) fn flick(&mut self) -> f64 {
        let cv = self.shared.trial_cv_motor.value;
        let seconds = self.luck.motor.lognormal(self.traits.flick_s, cv);
        self.slow(seconds)
    }

    /// One slow drag of the finger (S7).
    pub(crate) fn drag(&mut self) -> f64 {
        let cv = self.shared.trial_cv_motor.value;
        let seconds = self.luck.motor.lognormal(self.traits.drag_s, cv);
        self.slow(seconds)
    }

    /// How long a finger is held where the app wants `threshold` seconds (S8).
    pub(crate) fn long_press(&mut self, threshold: f64) -> f64 {
        let extra = &self.shared.long_press_extra_s;
        threshold
            + self
                .luck
                .motor
                .lognormal(extra.value, extra.sd / extra.value)
    }

    /// The hand's way between the glass and a hardware keyboard (S7).
    pub(crate) fn homing(&mut self) -> f64 {
        let cv = self.shared.trial_cv_motor.value;
        let seconds = self.luck.motor.lognormal(self.traits.homing_s, cv);
        self.slow(seconds)
    }

    /// The thumb that takes this target and where it is, when thumbs act.
    fn thumb_for(&self, target: Rect) -> Option<(usize, (f32, f32))> {
        if !self.traits.thumbs {
            return None;
        }
        let side = usize::from(target.centre().0 > self.window.0 / 2.0);
        let rest = self.rest(side);
        Some((side, self.thumbs[side].unwrap_or(rest)))
    }

    /// Where a holding hand's thumb joint sits.
    fn rest(&self, side: usize) -> (f32, f32) {
        let (width, height) = self.window;
        (if side == 0 { 0.0 } else { width }, height * 0.65)
    }

    /// Beyond the thumbs' reach a tap takes longer (S31), and in the middle of
    /// a large iPad the grip must change first (judgement).
    fn stretch(&self, target: Rect, points_per_mm: f32) -> (f64, f64) {
        let Some((side, _)) = self.thumb_for(target) else {
            return (1.0, 0.0);
        };
        let (x, y) = target.centre();
        let rest = self.rest(side);
        let away = f64::from((x - rest.0).hypot(y - rest.1) / points_per_mm);
        let reach = self.shared.thumb_reach_mm.value;
        let far = self.shared.far_zone_time_mult.value;
        if away <= reach {
            (1.0, 0.0)
        } else if away <= reach * 1.7 {
            (far, 0.0)
        } else {
            (far, self.traits.homing_s)
        }
    }
}
