use super::*;

fn luminance(color: u32) -> f64 {
    let part = |shift: u32| {
        let value = f64::from((color >> shift) & 0xff) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
}

/// As WCAG 2 defines it.
fn contrast(a: u32, b: u32) -> f64 {
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

#[test]
fn every_text_can_be_read_in_both_appearances() {
    for look in [DARK, LIGHT] {
        let inks = [
            look.text,
            look.muted,
            look.accent,
            look.green,
            look.yellow,
            look.red,
        ];
        for ground in [look.field, look.surface, look.raised] {
            for ink in inks {
                let contrast = contrast(ink, ground);
                assert!(contrast >= 4.5, "{ink:06x} on {ground:06x}: {contrast:.2}");
            }
        }
        for fill in [look.accent, look.red] {
            assert!(contrast(look.on_accent, fill) >= 4.5, "{fill:06x}");
        }
    }
}
