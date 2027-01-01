use super::*;

fn ok<T>(result: Result<T>) -> T {
    result.unwrap_or_else(|error| panic!("{error}"))
}

/// The fact as a reader gets it.
fn written<T: Shorten>(fact: &T) -> T {
    let mut out = vec![7];
    ok(write(fact, &mut out));
    assert_eq!(out[0], 7);
    ok(parse(&out[1..], "fact"))
}

fn json(text: &str) -> usize {
    serde_json::to_string(text).map_or(0, |json| json.len())
}

#[test]
fn a_fact_that_fits_is_not_touched() {
    // 15 arguments of 64 KiB are just below 1 MiB.
    let record = Record {
        argv: vec!["x".repeat(MAX_TEXT); 15],
        ..Record::default()
    };
    assert!(written(&record) == record);
}

#[test]
fn an_argument_vector_that_is_too_long_ends_in_what_it_lacks() {
    let mut argv = vec!["claude".to_owned(), "-p".to_owned()];
    argv.extend(vec!["x".repeat(MAX_TEXT); 18]);
    let record = Record {
        address: "t7".into(),
        argv: argv.clone(),
        labels: [("task".to_owned(), "夜の作業".to_owned())].into(),
        cols: 120,
        ..Record::default()
    };
    let read = written(&record);
    let kept = read.argv.len() - 1;
    // 448 KiB hold six of them whole, and not seven.
    assert_eq!(kept, 2 + 6);
    assert!(read.argv[..kept] == argv[..kept]);
    assert_eq!(read.argv[kept], "…+12");
    assert_eq!(Record { argv, ..read }, record);
}

#[test]
fn labels_that_are_too_many_end_in_what_they_lack() {
    let labels: BTreeMap<String, String> = (0..MAX_TEXT)
        .map(|at| (format!("題{at:05}"), "値".repeat(10)))
        .collect();
    let read = written(&Record {
        labels: labels.clone(),
        ..Record::default()
    });
    let kept = read.labels.len() - 1;
    assert!(kept > 1_000);
    assert!(read.labels.iter().take(kept).eq(labels.iter().take(kept)));
    let mark = read.labels.last_key_value();
    let mark = mark.map(|(name, value)| (name.as_str(), value.as_str()));
    let name = format!("題{:05}…", kept - 1);
    let value = format!("…+{}", labels.len() - kept);
    assert_eq!(mark, Some((name.as_str(), value.as_str())));
}

#[test]
fn a_text_is_cut_at_a_character_and_says_so() {
    for character in ["a", "あ", "\u{1}", "\"", "𠮷"] {
        let width = json(character) - 2;
        let whole = character.repeat(TEXT / width);
        assert!(clip(&whole) == whole);
        let cut = clip(&(whole + character));
        assert!(cut.ends_with(MARK) && json(&cut) - 2 <= TEXT);
        // Not a character less than necessary.
        assert!(json(&cut) - 2 > TEXT - MARK.len() - width);
        assert!(
            cut.trim_end_matches(MARK)
                .chars()
                .all(|c| character.contains(c))
        );
    }
}

#[test]
fn sizes_are_those_of_the_json_that_is_written() {
    let characters = ('\0'..='\u{ff}').chain("…あ\u{2028}\u{fffd}𠮷".chars());
    for character in characters {
        let text = character.to_string();
        assert_eq!(width(character), json(&text) - 2, "{character:?}");
    }
}

#[test]
fn a_fact_of_any_size_takes_no_more_room_than_one_that_fits() {
    let mut out = Vec::new();
    let huge = vec!["x".repeat(MAX_TEXT); 64];
    assert!(!ok(append(&huge, &mut out)));
    assert!(out.is_empty() && out.capacity() <= 2 * MAX_FACT);
}
