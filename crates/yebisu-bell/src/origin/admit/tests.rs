use super::*;
use yebisu_bell_core::{
    card::{Choice, Kind},
    id::{HostId, QuestionId},
};

fn stamp() -> Stamp<'static> {
    Stamp {
        question: QuestionId::from_bytes([1; 16]),
        host: HostId::from_bytes([2; 32]),
        host_name: "h",
        asked_ms: 1,
        expires_ms: 2,
    }
}

fn plan(text: &str) -> Ask {
    let choice = |id: &str, effect| Choice {
        id: id.to_owned(),
        label: id.to_owned(),
        effect,
        need: Level::Locked,
    };
    Ask {
        agent: "claude".to_owned(),
        place: "p".to_owned(),
        kind: Kind::Plan,
        title: "Plan".to_owned(),
        body: "b".to_owned(),
        parts: vec![Part {
            header: String::new(),
            text: "OK?".to_owned(),
            multi: false,
            custom: true,
            choices: vec![
                choice("go", Effect::Allow),
                choice("more", Effect::AllowMore),
                choice("no", Effect::Deny),
            ],
        }],
        reply: Reply::Unlocked,
        evidence: text.to_owned(),
    }
}

fn needs(admitted: &Admitted) -> Vec<Level> {
    let parts = &admitted.card.parts;
    let choices = parts.iter().flat_map(|part| &part.choices);
    choices.map(|choice| choice.need).collect()
}

#[test]
fn a_good_ask_keeps_everything() -> Result<()> {
    let admitted = admit(plan("the plan"), true, stamp())?;
    assert!(admitted.answerable);
    assert_eq!(&*admitted.evidence, "the plan");
    // Writing a lasting permission needs presence, whatever the adapter said.
    let expected = [Level::Locked, Level::Presence, Level::Locked];
    assert_eq!(needs(&admitted), expected);
    admitted.card.check()
}

#[test]
fn long_evidence_raises_what_allows() -> Result<()> {
    let whole = admit(plan(&"y".repeat(MAX_EVIDENCE)), true, stamp())?;
    assert_eq!(needs(&whole)[0], Level::Locked);
    let cut = admit(plan(&"y".repeat(MAX_EVIDENCE + 1)), true, stamp())?;
    assert!(cut.evidence.len() <= MAX_EVIDENCE);
    let expected = [Level::Presence, Level::Presence, Level::Locked];
    assert_eq!(needs(&cut), expected);
    Ok(())
}

#[test]
fn nothing_is_offered_that_nobody_could_deliver() -> Result<()> {
    let admitted = admit(plan("p"), false, stamp())?;
    assert!(!admitted.answerable);
    assert_eq!(admitted.card.reply, Reply::None);
    assert!(needs(&admitted).is_empty());
    assert_eq!(admitted.card.parts[0].text, "OK?", "the question stays");

    let mut broken = plan("p");
    broken.parts[0].choices[0].id = "not an id".to_owned();
    let admitted = admit(broken, true, stamp())?;
    assert!(!admitted.answerable && needs(&admitted).is_empty());
    admitted.card.check()
}
