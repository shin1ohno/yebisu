//! The words of a dictation, with the habits of Apple's recognizer.
use yebisu_parity::{Result, compose::Transcript};

fn heard(results: &[(&str, bool)]) -> Result<String> {
    let mut words = Transcript::default();
    for (text, end) in results {
        words.partial(text, *end)?;
    }
    Ok(words.text())
}

#[test]
fn a_later_result_replaces_the_one_before() -> Result<()> {
    assert_eq!(heard(&[("the", false), ("the test", false)])?, "the test");
    assert_eq!(
        heard(&[("I scream", false), ("Ice cream", false)])?,
        "Ice cream"
    );
    assert_eq!(heard(&[("てすと", false), ("テスト", false)])?, "テスト");
    // The recognizer takes its words back.
    assert_eq!(heard(&[("the test", false), ("", false)])?, "");
    Ok(())
}

#[test]
fn words_stay_when_the_recognizer_starts_again_after_a_pause() -> Result<()> {
    assert_eq!(
        heard(&[
            ("fix the failing test", false),
            ("and", false),
            ("and then run it", false),
        ])?,
        "fix the failing test and then run it"
    );
    assert_eq!(
        heard(&[
            ("このテストを直してください", false),
            ("それから", false),
            ("それから実行して", false),
        ])?,
        "このテストを直してくださいそれから実行して"
    );
    Ok(())
}

#[test]
fn an_utterance_that_ended_is_not_repeated_when_it_goes_on() -> Result<()> {
    assert_eq!(
        heard(&[
            ("Fix it.", true),
            ("Fix it. Then", false),
            ("Fix it. Then run it.", true),
            ("Thanks", false),
        ])?,
        "Fix it. Then run it. Thanks"
    );
    // A new utterance only follows.
    assert_eq!(
        heard(&[("One", true), ("Two", true), ("", true)])?,
        "One Two"
    );
    Ok(())
}

#[test]
fn a_correction_that_shortens_the_text_is_no_new_start() -> Result<()> {
    assert_eq!(
        heard(&[("fix the test for me", false), ("fix the te", false)])?,
        "fix the te"
    );
    Ok(())
}
