//! A simulated person: how long seeing, reading, thinking, reaching and typing
//! take, and how often each goes wrong. It knows no goal, no control and no
//! design; `mind/` asks it what an act costs and whether it succeeds.
//!
//! Every number comes from `priors.json` with its source. A person is drawn
//! once from the spread between people; each act adds the noise of one trial.
//! All times are simulated seconds, all places are points of the window.
mod eyes;
mod motor;
mod priors;
mod rng;
mod typing;

#[cfg(test)]
mod tests;

pub(crate) use eyes::{Change, Colour, Hunt};
pub(crate) use priors::Priors;
pub(crate) use typing::{Keys, Stroke, has_digits, key_rect};

use priors::{Kind, Shared};
use rng::Rng;
use std::collections::HashMap;

/// A rectangle in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
}

impl Rect {
    pub(crate) fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub(crate) fn right(&self) -> f32 {
        self.x + self.w
    }
    pub(crate) fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub(crate) fn centre(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub(crate) fn holds(&self, (x, y): (f32, f32)) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

/// The traits of one person, drawn from the type's spread.
#[derive(Clone, Debug)]
pub(crate) struct Traits {
    pub(crate) a_s: f64,
    pub(crate) b_s_per_bit: f64,
    pub(crate) sigma_mult: f64,
    pub(crate) mental_s: f64,
    pub(crate) text_s_per_item: f64,
    pub(crate) read_jp_cpm: f64,
    pub(crate) read_en_wpm: f64,
    pub(crate) type_jp_cpm: f64,
    pub(crate) type_en_wpm: f64,
    pub(crate) types_on_glass: bool,
    pub(crate) thumbs: bool,
    pub(crate) p_miss_colour: f64,
    pub(crate) p_miss_motion: f64,
    pub(crate) slowdown: f64,
    pub(crate) popout_s_per_item: f64,
    pub(crate) similar_s_per_item: f64,
    pub(crate) skim_multiplier: f64,
    pub(crate) homing_s: f64,
    pub(crate) flick_s: f64,
    pub(crate) drag_s: f64,
    pub(crate) reaction_s: f64,
    pub(crate) patience_s: f64,
    pub(crate) slip: f64,
    pub(crate) slip_after_interruption: f64,
}

impl Traits {
    /// `spread` 0 gives the typical person of the type.
    fn draw(kind: &Kind, shared: &Shared, spread: f64, rng: &mut Rng) -> Self {
        let mut draw = |prior: &priors::Prior| {
            let cv = if prior.value > 0.0 {
                prior.sd / prior.value * spread
            } else {
                0.0
            };
            rng.lognormal(prior.value, cv)
        };
        Self {
            a_s: draw(&kind.a_s),
            b_s_per_bit: draw(&kind.b_s_per_bit),
            sigma_mult: draw(&kind.sigma_mult),
            mental_s: draw(&kind.mental_s),
            text_s_per_item: draw(&kind.text_s_per_item),
            read_jp_cpm: draw(&kind.read_jp_cpm),
            read_en_wpm: draw(&kind.read_en_wpm),
            type_jp_cpm: draw(&kind.type_jp_cpm),
            type_en_wpm: draw(&kind.type_en_wpm),
            types_on_glass: kind.types_on_glass,
            thumbs: kind.thumbs,
            p_miss_colour: draw(&kind.p_miss_colour).min(0.9),
            p_miss_motion: draw(&kind.p_miss_motion).min(0.9),
            slowdown: draw(&kind.slowdown),
            popout_s_per_item: draw(&shared.popout_s_per_item),
            similar_s_per_item: draw(&shared.similar_s_per_item),
            skim_multiplier: draw(&shared.skim_multiplier).max(1.0),
            homing_s: draw(&shared.homing_s),
            flick_s: draw(&shared.flick_s),
            drag_s: draw(&shared.drag_s),
            reaction_s: draw(&shared.reaction_s),
            patience_s: draw(&shared.patience_s),
            slip: draw(&shared.slip_label_only).min(0.2),
            slip_after_interruption: draw(&shared.slip_after_interruption).max(1.0),
        }
    }
}

/// One stream of luck for each kind of event.
#[derive(Clone, Debug)]
struct Luck {
    motor: Rng,
    mental: Rng,
    eyes: Rng,
    notice: Rng,
    slips: Rng,
    away: Rng,
    hearing: Rng,
    /// Apart from `slips`: a list takes nothing from the luck of the rest.
    rows: Rng,
}

#[derive(Clone, Debug)]
pub(crate) struct Person {
    pub(crate) kind: String,
    pub(crate) traits: Traits,
    shared: Shared,
    seed: u64,
    luck: Luck,
    /// The iPad makes no sound in this run.
    muted: bool,
    /// Puts the software keyboard away before reading for a while.
    pub(crate) hides_keyboard: bool,
    /// How often each line was read before.
    read: HashMap<u64, u32>,
    /// What is read now was answered for somebody else a moment ago.
    recognised: bool,
    /// How often each text was typed, so that one text meets one luck.
    typed: HashMap<u64, u32>,
    /// Points of the window, for the thumbs' reach.
    window: (f32, f32),
    /// Where the left and right thumbs touched last.
    thumbs: [Option<(f32, f32)>; 2],
    /// Seconds of work until the next interruption.
    until_away: f64,
    /// The next choice is the first after an interruption.
    just_back: bool,
}

impl Person {
    /// A person of `kind` from the public timing data, or from `file`.
    pub(crate) fn named(kind: &str, seed: u64, file: Option<&str>) -> crate::Result<Self> {
        let failed = |what: String| std::io::Error::other(what);
        let public = || Priors::public().map_err(|e| failed(format!("priors.json: {e}")).into());
        let priors = file.map_or_else(public, Priors::file)?;
        let person = Self::new(&priors, kind, seed);
        Ok(person.ok_or_else(|| failed(format!("no person {kind}")))?)
    }

    /// A person of `kind` (`desk_expert`, `couch_thumbs`, `interrupted`,
    /// `careful_newcomer`); `None` for an unknown kind.
    pub(crate) fn new(priors: &Priors, kind: &str, seed: u64) -> Option<Self> {
        Self::drawn(priors, kind, seed, 1.0)
    }

    /// The mean person of `kind`; only the trials vary with `seed`.
    pub(crate) fn typical(priors: &Priors, kind: &str, seed: u64) -> Option<Self> {
        Self::drawn(priors, kind, seed, 0.0)
    }

    fn drawn(priors: &Priors, kind: &str, seed: u64, spread: f64) -> Option<Self> {
        let of = priors.types.get(kind)?;
        let shared = priors.shared.clone();
        let stream = |name: &str| Rng::named(seed, &format!("{kind} {name}"));
        let traits = Traits::draw(of, &shared, spread, &mut stream("traits"));
        let mut person = Self {
            kind: kind.into(),
            traits,
            seed,
            luck: Luck {
                motor: stream("motor"),
                mental: stream("mental"),
                eyes: stream("eyes"),
                notice: stream("notice"),
                slips: stream("slips"),
                away: stream("away"),
                hearing: stream("hearing"),
                rows: stream("rows"),
            },
            muted: stream("muted").chance(of.p_muted.value),
            hides_keyboard: stream("keyboard").chance(shared.hides_keyboard.value),
            read: HashMap::new(),
            recognised: false,
            typed: HashMap::new(),
            window: (1376.0, 1032.0),
            thumbs: [None, None],
            until_away: f64::INFINITY,
            just_back: false,
            shared,
        };
        if kind == "interrupted" {
            person.until_away = person.next_away();
        }
        Some(person)
    }

    /// In the first weeks with the app: nothing of it has become a habit.
    pub(crate) fn is_new(&self) -> bool {
        self.kind == "careful_newcomer"
    }

    /// Takes the iPad: the size of the window the thumbs reach over.
    pub(crate) fn hold(&mut self, width: f32, height: f32) {
        self.window = (width, height);
    }

    fn cognitive(&self) -> f64 {
        self.shared.trial_cv_cognitive.value
    }

    fn slow(&self, seconds: f64) -> f64 {
        seconds * (1.0 + self.traits.slowdown)
    }

    /// One mental step: what to do next.
    pub(crate) fn think(&mut self) -> f64 {
        let cv = self.cognitive();
        let seconds = self.luck.mental.lognormal(self.traits.mental_s, cv);
        self.slow(seconds)
    }

    /// The same for a question that was answered for another agent a moment
    /// ago: whoever knows it again knows the answer, and only takes it from
    /// among `n`. So the keystroke-level model drops a thought that the one
    /// before has done (S7). Measured on judgements of half a second the second
    /// time saves no more than a sixth (S41): this is the short end, and the
    /// shorter it is, the less a design gains by asking once (judgement).
    pub(crate) fn think_again(&mut self, n: usize) -> f64 {
        let thought = self.think();
        let again = self.slow(self.mean_choice(n)) / self.slow(self.traits.mental_s);
        thought * again.min(1.0)
    }

    /// Whether what is read from here on is known from another agent.
    pub(crate) fn recognises(&mut self, known: bool) {
        self.recognised = known;
    }

    /// Choosing among `n` known options (Hick-Hyman, S10).
    pub(crate) fn choose(&mut self, n: usize) -> f64 {
        let cv = self.cognitive();
        let mean = self.mean_choice(n);
        let seconds = self.luck.mental.lognormal(mean, cv);
        self.slow(seconds)
    }

    pub(crate) fn mean_choice(&self, n: usize) -> f64 {
        self.shared.decide_base_s.value
            + self.shared.decide_s_per_bit.value * (n.max(1) as f64).log2()
    }

    /// The start of an act that answers something just seen (S35).
    pub(crate) fn react(&mut self) -> f64 {
        let cv = self.shared.trial_cv_motor.value;
        let seconds = self.luck.mental.lognormal(self.traits.reaction_s, cv);
        self.slow(seconds)
    }

    /// How long this person waits for the screen before doubting the tap.
    pub(crate) fn patience(&mut self) -> f64 {
        let cv = self.cognitive();
        self.luck.mental.lognormal(self.traits.patience_s, cv)
    }

    /// Seconds until this person next looks the app over unasked.
    pub(crate) fn until_check(&mut self) -> f64 {
        let every = &self.shared.check_every_s;
        self.luck
            .notice
            .lognormal(every.value, every.sd / every.value)
    }

    /// Whether the hand takes a neighbour of the one meant: `alike` controls
    /// told apart by their label only (S33), `grouped` when their place tells
    /// them apart. The first choice after an interruption slips more (S23).
    pub(crate) fn slips(&mut self, alike: usize, grouped: bool) -> bool {
        let mut p = self.traits.slip;
        if grouped {
            p /= 3.0;
        }
        if std::mem::take(&mut self.just_back) {
            p *= self.traits.slip_after_interruption;
        }
        let slipped = self.luck.slips.chance(p);
        slipped && alike > 1
    }

    /// Whether another name than the one meant is seen in passing.
    pub(crate) fn sees_wrong_name(&mut self) -> bool {
        let p = self.shared.notices_wrong_name.value;
        self.luck.slips.chance(p)
    }

    /// Whether a row of a list that was passed over just now is taken for
    /// another like the one before it, whatever it says.
    pub(crate) fn overlooks_row(&mut self) -> bool {
        self.luck.rows.chance(self.shared.overlooks_row.value)
    }

    /// Whether the eyes, already on the target, see it move away in time: a
    /// change at the gaze is missed as rarely as this person misses any.
    pub(crate) fn sees_target_move(&mut self) -> bool {
        let p = self.traits.p_miss_colour;
        !self.luck.notice.chance(p)
    }

    /// Whether this person answers by what is there and does not miss what a
    /// question left out without a word: in four of five cases (judgement).
    pub(crate) fn settles_for_less(&mut self) -> bool {
        self.luck.slips.chance(0.8)
    }

    /// Picks one of `n` evenly, for slips and guesses.
    pub(crate) fn pick(&mut self, n: usize) -> usize {
        ((self.luck.slips.unit() * n as f64) as usize).min(n.saturating_sub(1))
    }

    fn next_away(&mut self) -> f64 {
        let mean = self.shared.away_every_s.value;
        -mean * (1.0 - self.luck.away.unit()).ln()
    }

    /// After `worked` seconds at the iPad: the seconds of an interruption that
    /// falls due now. Only the `interrupted` type has any.
    pub(crate) fn interruption(&mut self, worked: f64) -> Option<f64> {
        self.until_away -= worked;
        if self.until_away > 0.0 {
            return None;
        }
        self.until_away = self.next_away();
        self.just_back = true;
        let away = &self.shared.away_s;
        let seconds = self.luck.away.lognormal(away.value, away.sd / away.value);
        Some(seconds.clamp(3.0, 60.0))
    }

    /// Getting back in after `away` seconds, beyond the next step itself (S22).
    pub(crate) fn resume(&mut self, away: f64) -> f64 {
        let cv = self.cognitive();
        let lag = self.mean_resumption(away);
        let seconds = self.luck.mental.lognormal(lag, cv);
        self.slow(seconds)
    }

    pub(crate) fn mean_resumption(&self, away: f64) -> f64 {
        let s = &self.shared;
        let lag = s.resume_a_s.value + s.resume_b_s.value * away.clamp(1.0, 60.0).ln();
        lag - s.resume_steady_s.value
    }
}
