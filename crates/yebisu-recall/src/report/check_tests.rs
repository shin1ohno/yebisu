use super::*;
use crate::{
    Result,
    extract::Line,
    model::{Entry, Moment, TerminalUid},
    report::Known,
};

/// Screens by the second at which they stood.
struct Shown(Vec<&'static str>);

impl Source for Shown {
    fn terminals(&mut self) -> Vec<Known> {
        Vec::new()
    }

    fn entries(
        &mut self,
        _: TerminalUid,
        _: Moment,
        _: Moment,
        _: &mut dyn FnMut(&Entry),
    ) -> Result<()> {
        Ok(())
    }

    fn lines(&mut self, _: TerminalUid, _: Moment, _: Moment) -> Result<Vec<Line>> {
        Ok(Vec::new())
    }

    fn screen(&mut self, place: Place) -> Option<Vec<String>> {
        let text = self.0.get(usize::try_from(place.at.0).ok()?)?;
        Some(text.lines().map(str::to_owned).collect())
    }
}

fn at(second: u64) -> Place {
    Place {
        uid: TerminalUid([1; 16]),
        at: Moment(second),
        seq: second,
    }
}

fn full() -> Fact {
    Fact::Error {
        said: "the disk is full".to_owned(),
    }
}

/// What stands on the screen proves only what it says.
#[test]
fn other_words_prove_nothing() {
    let mut source = Shown(vec!["All good so far.", "fatal: the disk is full"]);
    let mut screens = Screens::new(&mut source);
    for quote in ["All good so far.", "", "the disk is full"] {
        let draft = Draft::new(full()).shown(at(0), quote);
        assert!(screens.prove(draft).is_none(), "{quote:?}");
    }
    let draft = Draft::new(full())
        .shown(at(0), "All good so far.")
        .shown(at(1), "the disk is full");
    let proved = screens.prove(draft).map(|one| one.evidence);
    assert_eq!(
        proved.map(|one| (one.place, one.by)),
        Some((at(1), By::Screen))
    );
    // Its own report proves it without a word on the screen, and says so.
    let draft = Draft::new(full()).by(By::Status, at(0), Some("no such row".to_owned()));
    let proved = screens.prove(draft).map(|one| one.evidence);
    let Some(Evidence { quote, by, .. }) = proved else {
        panic!("a report is evidence");
    };
    assert_eq!((quote.as_str(), by), ("", By::Status));
}

/// Two dialogs ask the same; the words beside the question tell them apart.
#[test]
fn a_question_is_proved_beside_its_command() {
    let mut source = Shown(vec![
        "git tag v2.0\nDo you want to proceed?",
        "npm publish\nDo you want to proceed?",
    ]);
    let mut screens = Screens::new(&mut source);
    let question = "Do you want to proceed?";
    let draft = Draft::new(Fact::Asks {
        question: question.to_owned(),
        choices: Vec::new(),
    })
    .shown_with(at(0), question, "npm publish")
    .shown_with(at(1), question, "npm publish");
    let proved = screens.prove(draft).map(|one| one.evidence.place);
    assert_eq!(proved, Some(at(1)));
}
