use super::*;

const HEAD: &str = "PARTICIPANT_ID\tTEST_SECTION_ID\tSENTENCE\tUSER_INPUT\tKEYSTROKE_ID\tPRESS_TIME\tRELEASE_TIME\tLETTER\tKEYCODE\n";

fn typist(rows: &[(&str, u64, u64, &str, u32)]) -> Typist {
    let rows: String = rows
        .iter()
        .map(|(section, press, release, letter, code)| {
            format!("7\t{section}\tHi.\tHi.\t0\t{press}\t{release}\t{letter}\t{code}\n")
        })
        .collect();
    Typist::parse(&format!("{HEAD}{rows}")).unwrap_or_else(|| panic!("nothing read"))
}

#[test]
fn a_sentence_is_what_was_typed_when() {
    let typist = typist(&[
        ("1", 1000, 1200, "SHIFT", 16),
        ("1", 1100, 1150, "H", 72),
        ("1", 1250, 1300, "o", 79),
        ("1", 1400, 1450, "BKSP", 8),
        ("1", 1430, 1500, "i", 73),
        ("2", 9000, 9100, "x", 88),
    ]);
    assert_eq!(typist.id, "7");
    assert_eq!(
        typist.sentences[0].presses,
        [
            (0, keys::text("H")),
            (150_000, keys::text("o")),
            (150_000, keys::key(ClientKeyCode::Backspace, 0)),
            (30_000, keys::text("i")),
        ]
    );
    assert_eq!(typist.sentences.len(), 2);
    assert_eq!(typist.intervals(), [150_000, 150_000, 30_000]);
}

#[test]
fn characters_the_browser_did_not_report_come_from_the_key_code() {
    let typist = typist(&[
        ("1", 1000, 1200, "SHIFT", 16),
        ("1", 1100, 1150, "", 72),
        ("1", 1300, 1350, "", 72),
        ("1", 1400, 1450, "", 222),
        ("1", 1500, 1950, "CTRL", 17),
        ("1", 1600, 1650, "", 65),
    ]);
    let typed: Vec<_> = typist.sentences[0]
        .presses
        .iter()
        .map(|(_, event)| event.clone())
        .collect();
    assert_eq!(typed, ["H", "h", "'"].map(keys::text));
}
