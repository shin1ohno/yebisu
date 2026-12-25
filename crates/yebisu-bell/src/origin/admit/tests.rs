use super::*;
use yebisu_bell_core::{
    card::Choice,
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
    let call = |evidence: String| Ask {
        kind: Kind::Approval,
        ..plan(&evidence)
    };
    let whole = admit(call("y".repeat(MAX_EVIDENCE)), true, stamp())?;
    assert_eq!(needs(&whole)[0], Level::Locked);
    let cut = admit(call("y".repeat(MAX_EVIDENCE + 1)), true, stamp())?;
    assert!(cut.evidence.len() <= MAX_EVIDENCE);
    let expected = [Level::Presence, Level::Presence, Level::Locked];
    assert_eq!(needs(&cut), expected);
    // Approving a plan runs nothing, so a cut one needs no more.
    let cut = admit(plan(&"y".repeat(MAX_EVIDENCE + 1)), true, stamp())?;
    assert_eq!(needs(&cut)[0], Level::Locked);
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

/// An answer needs a choice or words for every part. When one part takes none,
/// each button of the others leads to a refusal.
#[test]
fn a_part_that_takes_nothing_costs_all_buttons() -> Result<()> {
    let mut mixed = plan("p");
    mixed.kind = Kind::Choice;
    mixed.reply = Reply::None;
    let mut silent = mixed.parts[0].clone();
    silent.choices.clear();
    silent.custom = false;
    mixed.parts.push(silent);
    let admitted = admit(mixed.clone(), true, stamp())?;
    assert!(!admitted.answerable && needs(&admitted).is_empty());
    assert_eq!(admitted.card.parts.len(), 2, "both texts stay");
    // Own words count as a way to answer, for a part or for the whole.
    mixed.parts[1].custom = true;
    assert!(admit(mixed.clone(), true, stamp())?.answerable);
    mixed.parts[1].custom = false;
    mixed.reply = Reply::Unlocked;
    let admitted = admit(mixed, true, stamp())?;
    assert!(admitted.answerable && needs(&admitted).len() == 3);
    Ok(())
}
