//! `priors.json`: the numbers the person starts from, each with its source.
use serde::Deserialize;
use std::collections::BTreeMap;

/// One number, its spread between people, and where it was read.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Prior {
    pub(crate) value: f64,
    #[serde(default)]
    pub(crate) sd: f64,
    /// A key of `sources`, or "judgement".
    pub(crate) source: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Priors {
    pub(crate) about: String,
    pub(crate) compiled: String,
    pub(crate) shared: Shared,
    pub(crate) types: BTreeMap<String, Kind>,
    pub(crate) sources: BTreeMap<String, String>,
}

impl Priors {
    /// The public timing data of this repository.
    pub(crate) fn public() -> Result<Self, serde_json::Error> {
        serde_json::from_str(include_str!("priors.json"))
    }

    /// The same in a file: one person's own timing (`scripts/ux-lab/fit.py`).
    pub(crate) fn file(path: &str) -> crate::Result<Self> {
        let failed = |e| std::io::Error::other(format!("{path}: {e}"));
        Ok(serde_json::from_slice(&std::fs::read(path)?).map_err(failed)?)
    }
}

/// What differs between types of people.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Kind {
    pub(crate) who: String,
    /// Fitts: seconds, and seconds a bit.
    pub(crate) a_s: Prior,
    pub(crate) b_s_per_bit: Prior,
    /// Finger scatter against the rule of S2.
    pub(crate) sigma_mult: Prior,
    pub(crate) mental_s: Prior,
    pub(crate) text_s_per_item: Prior,
    pub(crate) read_jp_cpm: Prior,
    pub(crate) read_en_wpm: Prior,
    /// Typing speeds are those of the keyboard the type uses.
    pub(crate) type_jp_cpm: Prior,
    pub(crate) type_en_wpm: Prior,
    pub(crate) types_on_glass: bool,
    /// Both hands hold the iPad and the thumbs act.
    pub(crate) thumbs: bool,
    pub(crate) p_miss_colour: Prior,
    pub(crate) p_miss_motion: Prior,
    /// How often the iPad is silent.
    pub(crate) p_muted: Prior,
    /// Fraction added to every time.
    pub(crate) slowdown: Prior,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Shared {
    // keep-sorted start
    pub(crate) absent_ratio: Prior,
    pub(crate) alpha: Prior,
    pub(crate) away_every_s: Prior,
    pub(crate) away_s: Prior,
    pub(crate) check_every_s: Prior,
    pub(crate) contact_s: Prior,
    pub(crate) decide_base_s: Prior,
    pub(crate) decide_s_per_bit: Prior,
    pub(crate) drag_s: Prior,
    pub(crate) far_zone_time_mult: Prior,
    pub(crate) fixation_s: Prior,
    pub(crate) flick_s: Prior,
    pub(crate) glass_over_keys: Prior,
    pub(crate) hides_keyboard: Prior,
    pub(crate) homing_s: Prior,
    pub(crate) key_gap_s: Prior,
    pub(crate) learned_half_visits: Prior,
    pub(crate) long_press_extra_s: Prior,
    pub(crate) miss_among_three: Prior,
    pub(crate) miss_far_colour: Prior,
    pub(crate) miss_logit_per_halving: Prior,
    pub(crate) miss_near_colour: Prior,
    pub(crate) miss_plain_change: Prior,
    pub(crate) miss_sound: Prior,
    pub(crate) notice_far_s: Prior,
    pub(crate) notice_size_deg: Prior,
    pub(crate) notices_wrong_name: Prior,
    pub(crate) overlooks_row: Prior,
    pub(crate) patience_s: Prior,
    pub(crate) popout_s_per_item: Prior,
    pub(crate) reaction_s: Prior,
    pub(crate) read_contrast_floor: Prior,
    pub(crate) read_contrast_full: Prior,
    pub(crate) read_floor_deg: Prior,
    pub(crate) read_full_deg: Prior,
    pub(crate) reread_multiplier: Prior,
    pub(crate) resume_a_s: Prior,
    pub(crate) resume_b_s: Prior,
    pub(crate) resume_steady_s: Prior,
    pub(crate) saccade_s: Prior,
    pub(crate) scan_multiplier: Prior,
    pub(crate) search_base_s: Prior,
    pub(crate) sigma_a2_mm2: Prior,
    pub(crate) similar_s_per_item: Prior,
    pub(crate) skim_multiplier: Prior,
    pub(crate) slip_after_interruption: Prior,
    pub(crate) slip_label_only: Prior,
    pub(crate) spread_width_cap_mm: Prior,
    pub(crate) t_hear_s: Prior,
    pub(crate) t_notice_colour_s: Prior,
    pub(crate) t_notice_motion_s: Prior,
    pub(crate) thumb_reach_mm: Prior,
    pub(crate) trial_cv_cognitive: Prior,
    pub(crate) trial_cv_motor: Prior,
    pub(crate) typo_corrected: Prior,
    pub(crate) typo_left_glass: Prior,
    pub(crate) typo_left_keys: Prior,
    pub(crate) viewing_mm: Prior,
    // keep-sorted end
}
