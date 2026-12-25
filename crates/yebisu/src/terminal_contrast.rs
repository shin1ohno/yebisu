//! A minimum contrast for terminal text (WCAG 2 relative luminance). Programs
//! pick colours for some other theme: blue on green, or near-black grey.
use std::sync::LazyLock;

/// WCAG's minimum for large text and symbols.
pub(crate) const MINIMUM: f32 = 3.;

/// Steps between a colour and white or black.
const STEPS: u32 = 64;

/// Each sRGB channel value as linear light.
static LINEAR: LazyLock<[f32; 256]> = LazyLock::new(|| {
    std::array::from_fn(|value| {
        let value = value as f32 / 255.;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    })
});

fn channel(color: u32, shift: u32) -> u32 {
    (color >> shift) & 0xff
}

fn luminance(color: u32) -> f32 {
    let linear = |shift| LINEAR[channel(color, shift) as usize];
    0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0)
}

/// How much lighter `a` is than `b`: their contrast when `a` is the lighter.
fn lighter_by(a: u32, b: u32) -> f32 {
    (luminance(a) + 0.05) / (luminance(b) + 0.05)
}

/// The contrast ratio of two colours, 1 to 21.
pub(crate) fn ratio(a: u32, b: u32) -> f32 {
    let ratio = lighter_by(a, b);
    ratio.max(1. / ratio)
}

/// `fg` moved `step` of `STEPS` towards `end`.
fn mix(fg: u32, end: u32, step: u32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |mixed, shift| {
        let (from, to) = (channel(fg, shift), channel(end, shift));
        mixed | (((from * (STEPS - step) + to * step + STEPS / 2) / STEPS) << shift)
    })
}

/// `fg`, or the nearest colour towards white or black that has the minimum
/// contrast on `bg`. Text stays lighter or darker than its background, as its
/// program chose, unless that side has no room.
pub(crate) fn readable(fg: u32, bg: u32) -> u32 {
    if ratio(fg, bg) >= MINIMUM {
        return fg;
    }
    const WHITE: u32 = 0xffffff;
    const BLACK: u32 = 0;
    let lighter = if lighter_by(fg, bg) >= 1. {
        lighter_by(WHITE, bg) >= MINIMUM
    } else {
        lighter_by(bg, BLACK) < MINIMUM
    };
    let (mut low, mut high) = (0, STEPS);
    while low < high {
        let step = (low + high) / 2;
        let enough = if lighter {
            lighter_by(mix(fg, WHITE, step), bg)
        } else {
            lighter_by(bg, mix(fg, BLACK, step))
        } >= MINIMUM;
        if enough {
            high = step;
        } else {
            low = step + 1;
        }
    }
    mix(fg, if lighter { WHITE } else { BLACK }, high)
}

/// Whether `symbol` is drawing rather than text: lines, blocks, shades,
/// braille plots, prompt separators and legacy computing symbols. Those meet
/// the backgrounds beside them in the exact colour their program chose.
pub(crate) fn is_drawing(symbol: &str) -> bool {
    symbol.chars().next().is_some_and(|ch| {
        matches!(ch,
            '\u{2500}'..='\u{259f}'
            | '\u{25e2}'..='\u{25e5}'
            | '\u{2800}'..='\u{28ff}'
            | '\u{e0b0}'..='\u{e0d7}'
            | '\u{1fb00}'..='\u{1fbff}')
    })
}
