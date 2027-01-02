use super::*;
use yebisu_bell_core::{
    Result,
    card::{Draft, Kind, Reply},
    id::{EvidenceHash, HostId},
};

fn live(number: u8, evidence: usize, expires_at: u64) -> Result<Live> {
    let card = Draft {
        question: QuestionId::from_bytes([number; 16]),
        host: HostId::from_bytes([0; 32]),
        host_name: String::new(),
        agent: String::new(),
        place: String::new(),
        kind: Kind::Text,
        title: String::new(),
        body: String::new(),
        parts: Vec::new(),
        reply: Reply::None,
        evidence: EvidenceHash::from_bytes([0; 32]),
        asked_ms: 1,
        expires_ms: 2,
    }
    .finish()?;
    Ok(Live {
        card,
        episode: (SourceName::Codex, Episode(u64::from(number))),
        place: Place::default(),
        evidence: Some("e".repeat(evidence).into()),
        channel: None,
        expires_at,
        press: None,
        resumed: None,
        proved: None,
        abandoned: false,
    })
}

fn id(number: u8) -> QuestionId {
    QuestionId::from_bytes([number; 16])
}

#[test]
fn evidence_in_memory_is_bounded_and_the_oldest_goes_first() -> Result<()> {
    let mut questions = Questions::default();
    let eighth = MAX_EVIDENCE / 8;
    for number in 0..8 {
        questions.open(live(number, eighth, 100)?);
    }
    questions.end(&id(5), 50);
    assert!((0..8).all(|number| questions.evidence(&id(number)).is_some()));
    // One too many: the ended question gives way before any open one.
    questions.open(live(8, eighth, 100)?);
    assert!(questions.evidence(&id(5)).is_none());
    questions.open(live(9, 1, 100)?);
    assert!(questions.evidence(&id(0)).is_none());
    assert!((1..5).all(|number| questions.evidence(&id(number)).is_some()));
    assert!(questions.place(&id(0)).is_some(), "only its text is gone");
    Ok(())
}

#[test]
fn wakes_for_the_next_expiry_or_forgetting() -> Result<()> {
    let mut questions = Questions::default();
    assert_eq!(questions.next(), None);
    questions.open(live(1, 1, 300)?);
    questions.open(live(2, 1, 200)?);
    assert_eq!(questions.next(), Some(200));
    // One that is being handed over does not expire.
    if let Some(live) = questions.get_mut(&id(2)) {
        live.press = Some(Press {
            device: DeviceId::from_bytes([1; 16]),
            request: RequestId::from_bytes([1; 16]),
            content: String::new(),
        });
    }
    assert_eq!(questions.next(), Some(300));
    questions.end(&id(2), 250);
    assert_eq!(questions.next(), Some(250));
    questions.forget(249);
    assert!(questions.evidence(&id(2)).is_some());
    questions.forget(250);
    assert!(questions.evidence(&id(2)).is_none());
    assert_eq!(questions.next(), Some(300));
    Ok(())
}

#[test]
fn remembers_a_bounded_number_of_ended_questions() -> Result<()> {
    let mut questions = Questions::default();
    for number in 0..2_000_u64 {
        let mut next = live(1, 1, 1)?;
        next.episode.1 = Episode(number);
        questions.open(next);
        questions.end(&id(1), u64::MAX);
    }
    assert_eq!(questions.ended.len(), MAX_ENDED);
    let episode = |number| (SourceName::Codex, Episode(number));
    assert_eq!(questions.resumed(episode(1)), None);
    assert_eq!(questions.resumed(episode(1_999)), Some(id(1)));
    assert_eq!(questions.resumed(episode(1_999)), None, "only once");
    Ok(())
}
