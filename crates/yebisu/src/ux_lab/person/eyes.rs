//! Eyes: finding, reading and noticing.
use super::Person;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};

/// Whether colour helps to find the thing looked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Colour {
    /// Nothing else on the screen has it: it pops out.
    Unique,
    /// This many others carry the same colour: they are read one by one.
    Shared(usize),
    /// Told apart by words alone.
    None,
}

/// A visual search for something that is there.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hunt {
    /// Its place in reading order among the `of` things, from 1.
    pub(crate) rank: usize,
    pub(crate) of: usize,
    pub(crate) colour: Colour,
    /// How often it was found at this very place before.
    pub(crate) visits: u32,
}

/// Something that changed on the screen while the eyes were elsewhere.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Change {
    /// Millimetres.
    pub(crate) width: f64,
    pub(crate) height: f64,
    /// Contrast ratio against what is behind it.
    pub(crate) contrast: f64,
    /// It brings a strong colour of its own, not another word in grey.
    pub(crate) coloured: bool,
    /// Distance from the gaze, degrees.
    pub(crate) degrees: f64,
    /// It moves for longer than an instant.
    pub(crate) moving: bool,
    /// Other things that changed in the same moment.
    pub(crate) others: usize,
}

fn japanese(c: char) -> bool {
    matches!(c, '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ff00}'..='\u{ffef}')
}

/// Readings after which one fixation is enough, however long the text is.
const BY_HEART: u32 = u32::MAX;

/// A line without its number, bullet and spacing.
fn known_as(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    let rest = text.trim_start_matches(|c: char| !c.is_alphabetic());
    let words = rest.split_whitespace().collect::<Vec<_>>().join(" ");
    let words = if words.is_empty() { text } else { &words };
    words.to_lowercase().hash(&mut hasher);
    hasher.finish()
}

fn logit(p: f64) -> f64 {
    let p = p.clamp(1e-6, 1.0 - 1e-6);
    (p / (1.0 - p)).ln()
}

fn unlogit(x: f64) -> f64 {
    1.0 / (1.0 + (-x).exp())
}

impl Person {
    /// Seconds of attentive reading: Japanese by the character (S16), the rest
    /// by the word (S15). A long token such as a path counts as several words.
    pub(crate) fn reading_time(&self, text: &str) -> f64 {
        let letters = text.chars().filter(|c| japanese(*c)).count() as f64;
        let words: f64 = text
            .split(|c: char| c.is_whitespace() || japanese(c))
            .filter(|token| token.chars().any(char::is_alphanumeric))
            .map(|token| (token.chars().count() as f64 / 6.0).max(1.0))
            .sum();
        letters * 60.0 / self.traits.read_jp_cpm + words * 60.0 / self.traits.read_en_wpm
    }

    /// Reads `text` at `ease` (1 = clear print, see `ease`). A line read
    /// before is skimmed, one read three times or more is only recognised.
    pub(crate) fn read(&mut self, text: &str, ease: f64) -> f64 {
        self.read_as(text, text, ease)
    }

    /// Reads `text`, which is `known` or a part of it, and is remembered as
    /// that.
    pub(crate) fn read_as(&mut self, known: &str, text: &str, ease: f64) -> f64 {
        let before = self.read.entry(known_as(known)).or_default();
        let times = match *before {
            0 => 1.0,
            1 | 2 => self.traits.skim_multiplier,
            BY_HEART => f64::INFINITY,
            _ => self.shared.scan_multiplier.value,
        };
        // A text read in full a moment ago is passed over more quickly (S40).
        let times = match self.recognised {
            true if *before > 0 => f64::max(times, self.shared.reread_multiplier.value),
            _ => times,
        };
        *before = before.saturating_add(1);
        let floor = self.shared.fixation_s.value;
        let mean = (self.reading_time(text) / times / ease.max(0.05)).max(floor);
        let cv = self.shared.trial_cv_motor.value;
        let seconds = self.luck.eyes.lognormal(mean, cv);
        self.slow(seconds)
    }

    /// This person has met `text` so often that a glance recognises it.
    pub(crate) fn knows_well(&mut self, text: &str) {
        self.read.insert(known_as(text), BY_HEART);
    }

    /// How well print of this size and contrast can be read: 1 at ordinary
    /// size, less speed below it, 0 when it cannot be read at all.
    pub(crate) fn ease(&self, points: f32, contrast: f32, points_per_mm: f32) -> f64 {
        let s = &self.shared;
        // x-height is about 0.52 of the font size in Inter and SF.
        let height = 0.52 * f64::from(points / points_per_mm);
        let degrees = (height / s.viewing_mm.value).atan().to_degrees();
        let part = |x: f64, floor: f64, full: f64| ((x - floor) / (full - floor)).clamp(0.0, 1.0);
        let size = part(degrees, s.read_floor_deg.value, s.read_full_deg.value);
        let light = part(
            f64::from(contrast),
            s.read_contrast_floor.value,
            s.read_contrast_full.value,
        );
        // Low contrast slows large print little, and small print much.
        size * light.sqrt()
    }

    /// One look somewhere else: the eyes' jump and one fixation.
    pub(crate) fn glance(&mut self) -> f64 {
        let cv = self.shared.trial_cv_motor.value;
        let mean = self.shared.saccade_s.value + self.shared.fixation_s.value;
        let seconds = self.luck.eyes.lognormal(mean, cv);
        self.slow(seconds)
    }

    /// Mean seconds to find something that is there.
    pub(crate) fn mean_search(&self, hunt: &Hunt) -> f64 {
        let of = hunt.of.max(1) as f64;
        let rank = hunt.rank.clamp(1, hunt.of.max(1)) as f64;
        let base = self.shared.search_base_s.value;
        // S10 gives the mean over all places, so a row really passed costs
        // twice the slope.
        let fresh = match hunt.colour {
            Colour::Unique => base + self.traits.popout_s_per_item * of,
            Colour::Shared(others) => {
                let passed = rank.min(others as f64 + 1.0);
                base + self.traits.popout_s_per_item * of + self.traits.similar_s_per_item * passed
            }
            Colour::None => base + 2.0 * self.traits.text_s_per_item * rank,
        };
        let known = self.mean_choice(hunt.of);
        let visits = f64::from(hunt.visits);
        let learned = visits / (visits + self.shared.learned_half_visits.value);
        fresh + (known.min(fresh) - fresh) * learned
    }

    pub(crate) fn search(&mut self, hunt: &Hunt) -> f64 {
        let mean = self.mean_search(hunt);
        let cv = self.cognitive();
        let seconds = self.luck.eyes.lognormal(mean, cv);
        self.slow(seconds)
    }

    /// Mean seconds to be sure that something is not among `of` things (S11).
    pub(crate) fn mean_absence(&self, of: usize) -> f64 {
        self.shared.search_base_s.value
            + self.shared.absent_ratio.value * self.traits.text_s_per_item * of as f64
    }

    /// Mean seconds to be sure that none of `of` rows has a mark that stands
    /// out by its colour, when `alike` rows have a coloured mark of another
    /// kind: S11's ratio on the slopes of S12.
    pub(crate) fn mean_no_mark(&self, of: usize, alike: usize) -> f64 {
        let passed = self.traits.popout_s_per_item * of as f64;
        let read = self.traits.similar_s_per_item * alike as f64;
        self.shared.search_base_s.value + self.shared.absent_ratio.value * passed + read
    }

    pub(crate) fn no_mark(&mut self, of: usize, alike: usize) -> f64 {
        let mean = self.mean_no_mark(of, alike);
        let cv = self.cognitive();
        let seconds = self.luck.eyes.lognormal(mean, cv);
        self.slow(seconds)
    }

    pub(crate) fn absence(&mut self, of: usize) -> f64 {
        let mean = self.mean_absence(of);
        let cv = self.cognitive();
        let seconds = self.luck.eyes.lognormal(mean, cv);
        self.slow(seconds)
    }

    /// Degrees of the eye between two places of the window.
    pub(crate) fn degrees(&self, a: (f32, f32), b: (f32, f32), points_per_mm: f32) -> f64 {
        let mm = f64::from((a.0 - b.0).hypot(a.1 - b.1) / points_per_mm);
        (mm / self.shared.viewing_mm.value).atan().to_degrees()
    }

    /// The chance that `change` is not noticed. The type's own rate holds for
    /// a coloured badge near the gaze (S18, S19); without a colour the rate of
    /// S20; both grow with distance as in S18, and as the thing shrinks or
    /// fades (judgement). Several changes at once hide each other (S20).
    pub(crate) fn chance_missed(&self, change: &Change) -> f64 {
        let s = &self.shared;
        let base = if change.moving {
            self.traits.p_miss_motion
        } else if change.coloured {
            self.traits.p_miss_colour
        } else {
            s.miss_plain_change.value * self.traits.p_miss_colour / s.miss_near_colour.value
        };
        let mut odds = logit(base.min(0.95));
        if !change.moving {
            let slope =
                (logit(s.miss_far_colour.value) - logit(s.miss_near_colour.value)) / (46.0 - 13.5);
            odds += slope * (change.degrees - 13.5);
        }
        let side = (change.width.max(0.05) * change.height.max(0.05)).sqrt();
        let size = (side / s.viewing_mm.value).atan().to_degrees();
        let halvings = (s.notice_size_deg.value / size).log2();
        // Beyond four times the badge nothing more is gained.
        odds += s.miss_logit_per_halving.value * halvings.max(-2.0);
        odds += (4.5 / change.contrast.max(1.01)).log2().max(0.0) * 1.0;
        if change.others > 0 {
            let more = logit(s.miss_among_three.value) - logit(s.miss_plain_change.value);
            odds += more * (change.others as f64 / 2.0).min(1.5);
        }
        unlogit(odds)
    }

    /// The app plays a tone that asks for the user. `None`: the iPad is muted,
    /// or this person does not take it in; else seconds until the person turns
    /// to the app.
    pub(crate) fn hears(&mut self) -> Option<f64> {
        let s = &self.shared;
        let (tone, mean) = (s.miss_sound.value, &s.t_hear_s);
        let missed = self.luck.hearing.chance(tone);
        let cv = mean.sd / mean.value;
        let seconds = self.luck.hearing.lognormal(mean.value, cv);
        (!self.muted && !missed).then(|| self.slow(seconds.max(self.traits.reaction_s)))
    }

    /// `None`: this person misses the change. Else seconds until the eyes
    /// are on it.
    pub(crate) fn notices(&mut self, change: &Change) -> Option<f64> {
        let missed = self.chance_missed(change);
        // Both draws always happen, so that the luck of later changes does not
        // depend on this one.
        let (seen, delay) = (!self.luck.notice.chance(missed), self.luck.notice.normal());
        let s = &self.shared;
        let (mean, sd) = if change.moving {
            (s.t_notice_motion_s.value, s.t_notice_motion_s.sd)
        } else {
            let far = ((change.degrees - 13.5) / (46.0 - 13.5)).clamp(0.0, 1.0);
            let near = s.t_notice_colour_s.value;
            (
                near + (s.notice_far_s.value - near) * far,
                s.t_notice_colour_s.sd,
            )
        };
        let variance = (1.0 + (sd / mean).powi(2)).ln();
        let seconds = mean * (variance.sqrt() * delay - variance / 2.0).exp();
        seen.then(|| self.slow(seconds.max(self.traits.reaction_s)))
    }
}
