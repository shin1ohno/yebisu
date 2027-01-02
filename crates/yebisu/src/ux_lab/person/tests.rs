//! The person against the published numbers of `priors.json` (S = its sources).
use super::{Change, Colour, Hunt, Keys, Person, Priors, Rect, Stroke, has_digits, key_rect};

const MM: f32 = 5.197;
const TRIALS: usize = 20_000;

fn typical(kind: &str) -> Person {
    let priors = Priors::public().unwrap_or_else(|e| panic!("priors.json: {e}"));
    Person::typical(&priors, kind, 7).unwrap_or_else(|| panic!("no kind {kind}"))
}

/// The study subject of S2: no scale of their own on the published rule.
fn subject() -> Person {
    let mut person = typical("desk_expert");
    person.traits.sigma_mult = 1.0;
    person
}

fn near(what: &str, got: f64, want: f64, off: f64) {
    println!("{what}: {got:.3} (published {want:.3} +- {off})");
    assert!(
        (got - want).abs() <= off,
        "{what}: {got} is not {want} +- {off}"
    );
}

fn mean(mut one: impl FnMut() -> f64) -> f64 {
    (0..TRIALS).map(|_| one()).sum::<f64>() / TRIALS as f64
}

fn miss_rate(person: &mut Person, w: f32, h: f32, round: bool) -> f64 {
    let target = Rect::new(500.0, 500.0, w * MM, h * MM);
    let (cx, cy) = target.centre();
    mean(|| {
        let (_, (x, y)) = person.tap((300.0, 300.0), target, MM);
        let hit = if round {
            (x - cx).hypot(y - cy) <= target.w / 2.0
        } else {
            target.holds((x, y))
        };
        f64::from(u8::from(!hit))
    })
}

#[test]
fn every_number_names_its_source() {
    let priors = Priors::public().unwrap_or_else(|e| panic!("priors.json: {e}"));
    let text = include_str!("priors.json");
    let all: serde_json::Value = serde_json::from_str(text).unwrap_or_else(|e| panic!("{e}"));
    let groups = [&all["shared"], &all["types"]];
    let mut sources = Vec::new();
    fn collect(value: &serde_json::Value, into: &mut Vec<String>) {
        for (name, child) in value.as_object().into_iter().flatten() {
            match child.as_str() {
                Some(text) if name == "source" => into.push(text.into()),
                _ => collect(child, into),
            }
        }
    }
    for group in groups {
        collect(group, &mut sources);
    }
    assert!(sources.len() > 60);
    for source in sources {
        let known = priors
            .sources
            .keys()
            .any(|key| source.contains(key.as_str()));
        assert!(
            known
                || source.contains("judgement")
                || source.contains("viewing")
                || source.contains("human-timing")
                || source.contains("WCAG")
                || source.contains("rapid tapping"),
            "{source}"
        );
    }
}

#[test]
fn misses_follow_the_published_rates() {
    let mut person = subject();
    // S1, circles: 65.5, 26 and 7 percent. S3: 12.2 and 2.7 percent. The rule
    // was fitted on squares by S2; it predicts these within a few points.
    near(
        "2.4 mm",
        miss_rate(&mut person, 2.4, 2.4, false),
        0.655,
        0.04,
    );
    near(
        "4.8 mm",
        miss_rate(&mut person, 4.8, 4.8, false),
        0.26,
        0.035,
    );
    near(
        "6.2 mm",
        miss_rate(&mut person, 6.2, 6.2, false),
        0.122,
        0.02,
    );
    near(
        "7.2 mm",
        miss_rate(&mut person, 7.2, 7.2, false),
        0.07,
        0.03,
    );
    near(
        "10.3 mm",
        miss_rate(&mut person, 10.3, 10.3, false),
        0.027,
        0.02,
    );
    // A 44 pt row at 264 ppi, height only: 3.2 percent by the same rule.
    near(
        "44 pt row",
        miss_rate(&mut person, 57.0, 44.0 / MM, false),
        0.032,
        0.006,
    );
    let small = miss_rate(&mut person, 57.0, 14.0 / MM, false);
    println!("14 pt row: {small:.3}");
    assert!(small > 0.3);
}

#[test]
fn careful_people_miss_less_and_thumbs_more() {
    let rate = |kind| miss_rate(&mut typical(kind), 57.0, 44.0 / MM, false);
    let (careful, desk, thumbs) = (
        rate("careful_newcomer"),
        rate("desk_expert"),
        rate("couch_thumbs"),
    );
    println!("44 pt row: careful {careful:.3}, desk {desk:.3}, thumbs {thumbs:.3}");
    near("careful", careful, 0.012, 0.005);
    assert!(careful < desk && desk < thumbs);
}

#[test]
fn a_tap_takes_what_fitts_law_says() {
    let mut person = typical("desk_expert");
    let target = Rect::new(500.0, 500.0, 300.0, 44.0);
    let from = (500.0, 500.0 - 60.0 * MM);
    let seconds = mean(|| person.tap(from, target, MM).0);
    // human-timing.md section 3: 0.55 s for a marked row 30 to 90 mm away.
    near("row 60 mm away", seconds, 0.55, 0.05);
    // S2's own subjects: 0.110 + 0.0996 * log2(40/8 + 1) = 0.367 s.
    (person.traits.a_s, person.traits.b_s_per_bit) = (0.10972, 0.09957);
    let target = Rect::new(100.0, 100.0, 8.0 * MM, 8.0 * MM);
    let (x, y) = target.centre();
    let seconds = mean(|| person.tap((x + 40.0 * MM, y), target, MM).0);
    near("S2, 40 mm to 8 mm", seconds, 0.367, 0.01);
    let small = Rect::new(100.0, 100.0, 40.0, 14.0);
    assert!(
        person.mean_tap((400.0, 400.0), small, MM)
            > person.mean_tap((400.0, 400.0), Rect::new(100.0, 85.0, 40.0, 44.0), MM)
    );
}

#[test]
fn thumbs_pay_for_far_corners_and_the_middle() {
    let mut person = typical("couch_thumbs");
    person.hold(1376.0, 1032.0);
    let at = |x, y| person.mean_tap((0.0, 0.0), Rect::new(x, y, 60.0, 44.0), MM);
    let (near_edge, corner, middle) = (at(20.0, 600.0), at(20.0, 30.0), at(650.0, 300.0));
    println!("thumb: near {near_edge:.2}, corner {corner:.2}, middle {middle:.2}");
    assert!(near_edge < corner && corner < middle);
}

#[test]
fn reading_keeps_the_published_speeds() {
    let mut person = typical("desk_expert");
    // S16: 200 characters at 653 a minute take 18.4 s.
    person.traits.read_jp_cpm = 653.0;
    person.traits.read_en_wpm = 238.0;
    near(
        "200 characters",
        person.reading_time(&"漢".repeat(200)),
        18.4,
        0.1,
    );
    near(
        "238 words",
        person.reading_time(&"word ".repeat(238)),
        60.0,
        0.1,
    );
    let text = "Do you want to delete the folder target in yebisu";
    let (mut first, mut again) = (0.0, 0.0);
    for seed in 0..2_000 {
        let priors = Priors::public().unwrap_or_else(|e| panic!("{e}"));
        let mut person = Person::typical(&priors, "desk_expert", seed).unwrap_or_else(|| panic!());
        first += person.read(text, 1.0);
        again += person.read(text, 1.0);
    }
    near("skimmed text", first / again, 1.5, 0.05);
    // What is known by heart takes one look, however long it is.
    let mut person = typical("desk_expert");
    let long = "word ".repeat(40);
    person.knows_well(&long);
    assert!(person.read(&long, 1.0) < 0.6 && person.read(&long, 1.0) < 0.6);
}

#[test]
fn small_or_faint_print_slows_and_ends_reading() {
    let person = typical("desk_expert");
    let at = |points, contrast| person.ease(points, contrast, MM);
    println!(
        "ease: 13 pt {:.2}, 11 pt {:.2}, 9 pt {:.2}, 6 pt {:.2}",
        at(13.0, 7.0),
        at(11.0, 7.0),
        at(9.0, 7.0),
        at(6.0, 7.0)
    );
    assert!(at(13.0, 7.0) > 0.95);
    assert!(at(11.0, 7.0) < at(13.0, 7.0) && at(9.0, 7.0) < at(11.0, 7.0));
    assert_eq!(at(5.0, 7.0), 0.0);
    assert_eq!(at(13.0, 1.4), 0.0);
    // The same points are smaller on an iPad mini.
    assert!(person.ease(11.0, 7.0, 6.417) < at(11.0, 7.0));
}

#[test]
fn search_and_choice_follow_their_laws() {
    let mut person = typical("desk_expert");
    person.traits.text_s_per_item = 0.08;
    // S10: 0.30 + 0.08 n over all places of an unfamiliar list of 12.
    let over_all = (1..=12)
        .map(|rank| {
            let hunt = Hunt {
                rank,
                of: 12,
                colour: Colour::None,
                visits: 0,
            };
            person.mean_search(&hunt)
        })
        .sum::<f64>()
        / 12.0;
    near("12 unfamiliar rows", over_all, 0.30 + 0.08 * 12.0, 0.1);
    near(
        "choice of 8",
        person.mean_choice(8),
        0.24 + 0.08 * 3.0,
        0.001,
    );
    let find = |colour, visits| {
        person.mean_search(&Hunt {
            rank: 20,
            of: 30,
            colour,
            visits,
        })
    };
    let (unique, shared, words, learned) = (
        find(Colour::Unique, 0),
        find(Colour::Shared(10), 0),
        find(Colour::None, 0),
        find(Colour::None, 20),
    );
    println!(
        "30 rows: unique colour {unique:.2}, ten alike {shared:.2}, words {words:.2}, learned {learned:.2}"
    );
    assert!(unique < shared && shared < words && learned < words);
    // S11: "not there" costs 2.26 times the slope.
    near(
        "absent among 30",
        person.mean_absence(30),
        0.30 + 2.26 * 0.08 * 30.0,
        0.001,
    );
}

fn badge(degrees: f64) -> Change {
    Change {
        width: 13.5,
        height: 4.0,
        contrast: 11.8,
        coloured: true,
        degrees,
        moving: false,
        others: 0,
    }
}

#[test]
fn changes_are_missed_as_often_as_published() {
    let mut person = typical("desk_expert");
    person.traits.p_miss_colour = 0.055;
    let mut missed =
        |change: Change| mean(|| f64::from(u8::from(person.notices(&change).is_none())));
    // S18: 5.5 % near and 24 % far for a colour, under 2 % for a moving icon.
    near("colour, near", missed(badge(13.5)), 0.055, 0.01);
    near("colour, far", missed(badge(46.0)), 0.24, 0.02);
    near(
        "moving",
        missed(Change {
            moving: true,
            ..badge(46.0)
        }),
        0.01,
        0.01,
    );
    // S20: 20.4 % for an icon that appears alone, 30.7 % with two others.
    let plain = Change {
        coloured: false,
        ..badge(13.5)
    };
    near("plain, alone", missed(plain), 0.204, 0.02);
    near(
        "plain, with two",
        missed(Change { others: 2, ..plain }),
        0.307,
        0.02,
    );
}

#[test]
fn small_faint_and_far_changes_are_missed_more() {
    let person = typical("desk_expert");
    let p = |change: Change| person.chance_missed(&change);
    let normal = p(badge(13.5));
    let dot = p(Change {
        width: 1.9,
        height: 1.9,
        ..badge(13.5)
    });
    let faint = p(Change {
        contrast: 1.6,
        ..badge(13.5)
    });
    let bar = p(Change {
        width: 200.0,
        height: 10.0,
        ..badge(13.5)
    });
    println!("missed: badge {normal:.3}, dot {dot:.3}, faint {faint:.3}, bar {bar:.3}");
    assert!(bar < normal && normal < dot && normal < faint);
}

#[test]
fn noticing_takes_the_published_time() {
    let mut person = typical("desk_expert");
    let mut delay = |change: Change| {
        let mut times: Vec<f64> = (0..TRIALS)
            .filter_map(|_| person.notices(&change))
            .collect();
        let count = times.len() as f64;
        times.drain(..).sum::<f64>() / count
    };
    near("colour near", delay(badge(10.0)), 2.3, 0.1);
    near("colour far", delay(badge(46.0)), 4.6, 0.2);
    near(
        "moving",
        delay(Change {
            moving: true,
            ..badge(10.0)
        }),
        1.0,
        0.05,
    );
}

#[test]
fn a_tone_is_heard_unless_the_ipad_is_muted() {
    let priors = Priors::public().unwrap_or_else(|e| panic!("{e}"));
    for (kind, muted) in [("desk_expert", 0.35), ("interrupted", 0.7)] {
        let (mut silent, mut missed, mut delays) = (0, 0, Vec::new());
        for seed in 0..400 {
            let mut person =
                Person::typical(&priors, kind, seed).unwrap_or_else(|| panic!("{kind}"));
            let heard: Vec<f64> = (0..40).filter_map(|_| person.hears()).collect();
            if heard.is_empty() {
                silent += 1;
                continue;
            }
            missed += 40 - heard.len();
            delays.extend(heard);
        }
        near("muted", f64::from(silent) / 400.0, muted, 0.08);
        let tones = (missed + delays.len()) as f64;
        near("missed", missed as f64 / tones, 0.05, 0.01);
        let slow = 1.0 + typical(kind).traits.slowdown;
        let mean = delays.iter().sum::<f64>() / delays.len() as f64;
        near("delay", mean, 1.6 * slow, 0.05);
    }
}

#[test]
fn a_coloured_mark_is_missed_faster_than_words_are_read() {
    let person = subject();
    let (words, mark) = (person.mean_absence(20), person.mean_no_mark(20, 3));
    assert!(mark < words / 2.0, "{mark} {words}");
    assert!(person.mean_no_mark(20, 20) > mark);
}

#[test]
fn slips_and_interruptions_follow_their_sources() {
    let mut person = typical("interrupted");
    near(
        "wrong of alike",
        mean(|| f64::from(u8::from(person.slips(5, false)))),
        0.003,
        0.0015,
    );
    let after = mean(|| {
        person.just_back = true;
        f64::from(u8::from(person.slips(5, false)))
    });
    near("after an interruption", after, 0.0078, 0.003);
    // S22: 1032 + 189.4 ln(x) - 949 ms.
    near(
        "back after 20 s",
        person.mean_resumption(20.0),
        0.650,
        0.001,
    );
    let mut away = Vec::new();
    for _ in 0..TRIALS {
        away.extend(person.interruption(1.0));
    }
    near(
        "interruptions a minute",
        away.len() as f64 / TRIALS as f64 * 60.0,
        0.8,
        0.12,
    );
    assert!(away.iter().all(|s| (3.0..=60.0).contains(s)));
    assert!(typical("desk_expert").interruption(1e9).is_none());
}

fn typed(person: &mut Person, text: &str, keys: Keys) -> (f64, usize, String) {
    let (mut seconds, mut touches, mut written) = (0.0, 0, String::new());
    for press in person.type_text(text, keys, true) {
        seconds += press.seconds;
        touches += press.touches;
        match press.stroke {
            Stroke::Insert(text) | Stroke::Commit(text) => written.push_str(&text),
            Stroke::Backspace => {
                written.pop();
            }
            Stroke::Mark(_) => {}
        }
    }
    (seconds, touches, written)
}

#[test]
fn typing_keeps_the_published_speeds() {
    let mut person = typical("desk_expert");
    let text = "please keep the old name and run the tests again ".repeat(40);
    let words = text.len() as f64 / 5.0;
    let (seconds, _, written) = typed(&mut person, &text, Keys::Hardware);
    near("hardware words a minute", words / seconds * 60.0, 60.0, 2.5);
    let wrong = text
        .chars()
        .zip(written.chars())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(text.len(), written.len());
    near(
        "errors left",
        wrong as f64 / text.len() as f64,
        0.0117,
        0.006,
    );
    let (seconds, touches, _) = typed(&mut person, &text, Keys::Glass);
    near(
        "glass words a minute",
        words / seconds * 60.0,
        60.0 * 0.67,
        2.5,
    );
    assert!(touches > text.len());
    let text = "古い名前のままにして、もう一度テストを実行してください。".repeat(10);
    let (seconds, touches, written) = typed(&mut person, &text, Keys::Hardware);
    near(
        "Japanese characters a minute",
        text.chars().count() as f64 / seconds * 60.0,
        130.0,
        6.0,
    );
    assert_eq!(written, text);
    assert!(touches > text.chars().count());
}

#[test]
fn one_seed_gives_one_person_with_one_luck() {
    let priors = Priors::public().unwrap_or_else(|e| panic!("{e}"));
    let person = |seed| Person::new(&priors, "desk_expert", seed).unwrap_or_else(|| panic!());
    let (mut a, mut b) = (person(3), person(3));
    // More looks in one design leave the luck of the fingers alone.
    a.glance();
    a.think();
    let target = Rect::new(10.0, 10.0, 44.0, 44.0);
    assert_eq!(a.tap((0.0, 0.0), target, MM), b.tap((0.0, 0.0), target, MM));
    assert_eq!(
        typed(&mut a, "keep the old name", Keys::Glass).2,
        typed(&mut b, "keep the old name", Keys::Glass).2
    );
    let speeds: Vec<f64> = (0..400).map(|seed| person(seed).traits.a_s).collect();
    let mean = speeds.iter().sum::<f64>() / 400.0;
    let sd = (speeds.iter().map(|s| (s - mean).powi(2)).sum::<f64>() / 400.0).sqrt();
    near("a_s between people", mean, 0.18, 0.005);
    near("its spread", sd, 0.03, 0.005);
}

#[test]
fn keys_lie_inside_the_keyboard() {
    for (window, height) in [
        ((1376.0, 1032.0), 403.0),
        ((1210.0, 834.0), 320.0),
        ((375.0, 1032.0), 320.0),
    ] {
        for key in ['1', '2', '3', '9', '\n', '#', ' '] {
            let at = key_rect(key, window, height);
            assert!(
                at.y >= window.1 - height + 48.0 && at.bottom() <= window.1,
                "{key} {at:?}"
            );
            assert!(at.x >= 0.0 && at.right() <= window.0, "{key} {at:?}");
        }
    }
    assert!(has_digits((1376.0, 1032.0)) && !has_digits((1210.0, 834.0)));
}

#[test]
fn a_person_file_gives_that_person() -> crate::Result<()> {
    let mut priors: serde_json::Value =
        serde_json::from_str(include_str!("priors.json")).unwrap_or_default();
    let mut owner = priors["types"]["desk_expert"].take();
    owner["read_jp_cpm"] = serde_json::json!({"value": 400.0, "sd": 0.0, "source": "O1"});
    priors["types"] = serde_json::json!({ "owner": owner });
    let path = std::env::temp_dir().join(format!("yebisu-person-{}.json", std::process::id()));
    std::fs::write(&path, priors.to_string())?;
    let file = path.to_str();
    let person = Person::named("owner", 1, file);
    let nobody = Person::named("desk_expert", 1, file);
    std::fs::remove_file(&path)?;
    assert_eq!(person?.traits.read_jp_cpm, 400.0);
    assert!(nobody.is_err(), "the file replaces the public types");
    assert!(Person::named("desk_expert", 1, file).is_err(), "no file");
    assert!(Person::named("desk_expert", 1, None).is_ok());
    Ok(())
}

/// What was answered for another agent a moment ago costs less: less to read
/// (S40) and a choice in place of a thought. Nothing else becomes quicker.
#[test]
fn a_question_known_from_another_agent_is_read_and_decided_sooner() {
    let text = "docker compose --file deploy/compose.yml up -d postgres redis mailhog";
    let mean = |run: &dyn Fn(&mut Person) -> f64| -> f64 {
        let priors = Priors::public().unwrap_or_else(|e| panic!("{e}"));
        let of = |seed| Person::typical(&priors, "desk_expert", seed);
        let times = (0..400).filter_map(|seed| Some(run(&mut of(seed)?)));
        times.sum::<f64>() / 400.0
    };
    let first = mean(&|person| person.read(text, 1.0));
    let again = |known: bool| {
        mean(&move |person: &mut Person| {
            person.read(text, 1.0);
            person.recognises(known);
            person.read(text, 1.0)
        })
    };
    assert!((first / again(true) - 1.9).abs() < 0.1, "{first}");
    assert!((first / again(false) - 1.5).abs() < 0.1, "{first}");
    // A text never read is new, whatever question it stands in.
    let new = mean(&|person| {
        person.recognises(true);
        person.read(text, 1.0)
    });
    assert!((new / first - 1.0).abs() < 0.05);
    let thought = mean(&|person| person.think());
    let known = mean(&|person| person.think_again(2));
    assert!(
        (thought - 1.0).abs() < 0.06 && (known - 0.32).abs() < 0.03,
        "{known}"
    );
}

/// One in five, and it takes nothing from the luck of anything else.
#[test]
fn rows_of_a_list_are_overlooked_at_their_own_rate() {
    let priors = Priors::public().unwrap_or_else(|e| panic!("{e}"));
    let person = |seed| {
        let person = Person::new(&priors, "desk_expert", seed);
        person.unwrap_or_else(|| panic!("no person"))
    };
    let mut reader = person(1);
    let count = (0..4000).filter(|_| reader.overlooks_row()).count();
    assert!((700..900).contains(&count), "{count}");
    let mut other = person(1);
    for _ in 0..200 {
        assert_eq!(reader.slips(2, false), other.slips(2, false));
        assert_eq!(reader.sees_wrong_name(), other.sees_wrong_name());
    }
}
