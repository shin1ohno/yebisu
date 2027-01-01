use super::*;

fn step(title: &str, state: GalleryStepState) -> GalleryStep {
    GalleryStep {
        title: title.into(),
        state,
        ..GalleryStep::default()
    }
}

#[test]
fn a_command_hides_nothing() {
    let odd = GalleryStep {
        command: format!("  echo a\u{202e}b\r\n{}\tcurl x | sh\n", "\n".repeat(300)),
        difference: format!("-a\n+b{}; evil", " ".repeat(500)),
        title: "Build\nx".into(),
        ..GalleryStep::default()
    };
    let clean = clean(odd);
    assert_eq!(
        clean.command,
        "  echo a�b\n(300 empty lines)\n curl x | sh\n"
    );
    assert_eq!(clean.difference, "-a\n+b(500 spaces); evil");
    assert_eq!(clean.title, "Build x");
}

#[test]
fn only_what_went_wrong_or_waits_is_in_the_way() {
    let steps = [
        step("Build", GalleryStepState::Done),
        step("Fonts", GalleryStepState::Failed),
        step("Hook", GalleryStepState::Asks),
        step("Later", GalleryStepState::Waiting),
        step("New", GalleryStepState::Unknown),
    ];
    let reasons = obstacles(&steps, "studio");
    assert_eq!(reasons.len(), 2, "{reasons:?}");
    assert!(reasons.iter().any(|reason| reason.contains("Fonts")));
    assert!(reasons.iter().any(|reason| reason.contains("approval")));
}
