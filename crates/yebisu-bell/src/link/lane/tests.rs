use super::*;
use std::time::Duration;
use yebisu_bell_core::{
    answer::Answer,
    id::{DeviceId, Digest, HostId, QuestionId, RequestId},
    trust::Level,
};

fn answer(number: u8) -> Box<Answer> {
    Box::new(Answer {
        v: 1,
        device: DeviceId::from_bytes([1; 16]),
        level: Level::Locked,
        question: QuestionId::from_bytes([1; 16]),
        host: HostId::from_bytes([1; 32]),
        digest: Digest::from_bytes([1; 32]),
        answers: Vec::new(),
        reply: None,
        request: RequestId::from_bytes([number; 16]),
        sent_ms: 0,
        surface: "notice".to_owned(),
        signature: String::new(),
    })
}

fn leaves(lane: &Lane, id: u64, over: u64, now_ms: u64) -> oneshot::Receiver<Outcome> {
    let (reply, told) = oneshot::channel();
    lane.leaves(id, answer(1), reply, over, now_ms);
    told
}

#[tokio::test(start_paused = true)]
async fn an_answer_goes_over_the_next_connection_while_its_person_waits() {
    let lane = Arc::new(Lane::default());
    let (first, second) = (lane.number(), lane.number());
    let mut old = leaves(&lane, 10, first, 0);
    let mut young = leaves(&lane, 11, first, 4_000);
    Arc::clone(&lane).ended(first);
    let again = lane.again(second, 7_000);
    assert_eq!(again.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [11]);
    tokio::time::sleep(AGAIN + Duration::from_secs(1)).await;
    // Nobody ever says what became of the old one.
    assert!(matches!(
        old.try_recv(),
        Err(oneshot::error::TryRecvError::Closed)
    ));
    assert!(matches!(
        young.try_recv(),
        Err(oneshot::error::TryRecvError::Empty)
    ));
    lane.decided(11, Outcome::Applied);
    assert_eq!(young.try_recv(), Ok(Outcome::Applied));
    assert!(lane.lock().sent.is_empty());
}

/// The satellite refuses the second copy because it is too busy. The first one
/// may still have been applied.
#[test]
fn a_refusal_of_a_copy_says_nothing_about_the_first() {
    let lane = Lane::default();
    let mut once = leaves(&lane, 1, 1, 0);
    lane.decided(1, Outcome::HostUnreachable);
    assert_eq!(once.try_recv(), Ok(Outcome::HostUnreachable));
    let mut twice = leaves(&lane, 2, 1, 0);
    assert_eq!(lane.again(2, 10).len(), 1);
    lane.decided(2, Outcome::HostUnreachable);
    assert_eq!(twice.try_recv(), Ok(Outcome::Unknown));
    // A reply to nothing is nothing.
    lane.decided(2, Outcome::Applied);
}

#[test]
fn whoever_gave_up_leaves_no_trace() {
    let lane = Lane::default();
    for id in 0..100 {
        drop(leaves(&lane, id, 1, 0));
    }
    assert_eq!(lane.lock().sent.len(), 1);
}
