use super::*;

fn drawn(theme: &Theme) -> (u32, u32) {
    let color = Tint::Selection.color(theme);
    let byte = |value: f32| (value * 255.).round() as u32;
    let rgb = (byte(color.r) << 16) | (byte(color.g) << 8) | byte(color.b);
    (rgb, (color.a * 100.).round() as u32)
}

#[test]
fn issue_1610_the_selection_has_its_own_color_beside_primary() {
    let mut theme = Theme {
        primary: 0x00ffff,
        terminal_selection: Some(0xff8800),
        ..Theme::default()
    };
    assert_eq!(drawn(&theme), (0xff8800, 38));
    assert_eq!(theme.primary(), 0x00ffff);
    theme.terminal_selection = None;
    assert_eq!(drawn(&theme), (0x00ffff, 38));
}
