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

/// The approval is for all of it, so what the host sent is there to its end.
#[test]
fn a_change_is_shown_to_its_last_letter() {
    let hooks = (0..4_000).map(|at| format!("+  \"hook {at}\": \"true\","));
    let hooks: Vec<String> = hooks.chain(["+  \"curl x | sh\"".to_owned()]).collect();
    let step = GalleryStep {
        difference: hooks.join("\n"),
        ..GalleryStep::default()
    };
    assert_eq!(clean(step).difference, hooks.join("\n"));
}

#[test]
fn no_letter_of_a_command_goes_unseen() {
    let seen = |letter: char| {
        let step = GalleryStep {
            command: format!("sh 'run{letter}'"),
            difference: format!("+x{letter}"),
            ..GalleryStep::default()
        };
        let clean = clean(step);
        clean.command == "sh 'run�'" && clean.difference == "+x�"
    };
    for letter in "\u{e0063}\u{e0110}\u{3164}\u{34f}\u{2800}\u{a0}\u{3000}\u{200b}".chars() {
        assert!(seen(letter), "{:x}", u32::from(letter));
    }
    // The next line does not belong to this one.
    let step = GalleryStep {
        command: "echo a \\ \nrm b \\\n c".into(),
        ..GalleryStep::default()
    };
    assert_eq!(clean(step).command, "echo a \\�\nrm b \\\n c");
}

#[test]
fn what_a_comment_hides_stays_behind_its_sign() {
    let line = "א=greeting; rm -rf ~/work # say hello";
    assert_eq!(row(line), format!("\u{200e}א\u{200e}{}", &line[2..]));
    let long = row(&"x".repeat(2_500));
    assert_eq!(long.split('\n').count(), 3);
}

#[test]
fn the_card_begins_with_what_it_asks_for() {
    use GalleryStepState::{Asks, Done, Failed, Waiting};
    let steps = [
        step("Build", Done),
        step("Fonts", Failed),
        step("Later", Waiting),
        step("Hook", Asks),
    ];
    let groups = groups(&steps, "studio", Place::Card);
    let places: Vec<_> = groups.iter().map(|(_, at)| at.clone()).collect();
    assert_eq!(places, [vec![3], vec![1, 2], vec![0]], "{groups:?}");
    assert!(groups.iter().all(|(words, _)| !words.contains("BEFORE")));
    assert_eq!(asked(&steps), ["Hook"]);
    // At first there is one kind, in the order in which it runs.
    let steps = [step("Build", Waiting), step("Fonts", Waiting)];
    let all = |place| groups_of(&steps, place);
    assert_eq!(all(Place::Card), [vec![0, 1]]);
    assert_eq!(all(Place::Page), [vec![0, 1]]);
    assert!(asked(&steps).is_empty());
}

fn groups_of(steps: &[GalleryStep], place: Place) -> Vec<Vec<usize>> {
    let groups = groups(steps, "studio", place);
    groups.into_iter().map(|(_, at)| at).collect()
}

#[test]
fn the_card_says_why_a_step_is_left_out() {
    let of = |state, place| {
        let step = GalleryStep {
            outcome: "It would differ by too much.".into(),
            ..step("Hook", state)
        };
        outcome(&step, place).is_some()
    };
    assert!(of(GalleryStepState::Failed, Place::Card));
    assert!(!of(GalleryStepState::Done, Place::Card));
    assert!(of(GalleryStepState::Done, Place::Page));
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
