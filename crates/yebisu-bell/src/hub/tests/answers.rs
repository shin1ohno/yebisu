//! Presses on their way to a host, and what is remembered of them.

use super::*;
use crate::hub::answers::{PATIENCE, Presses};
use tokio::sync::oneshot;

/// The agent takes its time. The device is told to ask again, not that the
/// answer failed, and the origin still gets to finish.
#[tokio::test(start_paused = true)]
async fn a_decision_that_takes_too_long_is_undecided_not_refused() {
    let bench = bench();
    let (handle, mut requests) = OriginHandle::new(HOST);
    let (_events, receiver) = mpsc::channel(4);
    bench.hub.attach(handle, receiver).unwrap();
    let hub = bench.hub.clone();
    let waiting = tokio::spawn(async move { hub.answer(answer(1)).await });
    let Some(OriginRequest::Answer { reply, .. }) = requests.recv().await else {
        panic!("no answer arrived");
    };
    assert!(matches!(waiting.await.unwrap(), Err(Error::Undecided)));
    reply.send(Outcome::Applied).unwrap();
}

#[tokio::test(start_paused = true)]
async fn only_so_many_answers_are_under_way() {
    let bench = bench();
    let (handle, _requests) = OriginHandle::new(HOST);
    let (_events, receiver) = mpsc::channel(4);
    bench.hub.attach(handle, receiver).unwrap();
    let mut waiting = tokio::task::JoinSet::new();
    for number in 0..65 {
        let hub = bench.hub.clone();
        waiting.spawn(async move { hub.answer(answer(number)).await });
    }
    let mut busy = 0;
    while let Some(outcome) = waiting.join_next().await {
        busy += usize::from(matches!(outcome.unwrap(), Err(Error::Busy)));
    }
    assert_eq!(busy, 1);
    assert!(matches!(
        bench.hub.answer(answer(70)).await,
        Err(Error::Busy)
    ));
    // An origin that never decides does not hold the places forever.
    tokio::time::sleep(PATIENCE).await;
    let outcome = bench.hub.answer(answer(70)).await;
    assert!(matches!(outcome, Err(Error::Undecided)));
}

/// One connection of a satellite; dropping it breaks the link.
struct Link {
    requests: mpsc::Receiver<OriginRequest>,
    _events: mpsc::Sender<OriginEvent>,
}

impl Link {
    async fn up(hub: &Hub) -> Self {
        let (handle, requests) = OriginHandle::new(SATELLITE);
        let (events, receiver) = mpsc::channel(4);
        hub.attach(handle, receiver).unwrap();
        events.send(snapshot("studio", Vec::new())).await.unwrap();
        settle().await;
        Self {
            requests,
            _events: events,
        }
    }

    async fn down(self) {
        drop(self);
        settle().await;
    }

    async fn asked(&mut self) -> oneshot::Sender<Outcome> {
        match self.requests.recv().await {
            Some(OriginRequest::Answer { reply, .. }) => reply,
            other => panic!("no answer arrived: {other:?}"),
        }
    }
}

fn send(hub: &Hub, answer: Answer) -> tokio::task::JoinHandle<Result<Outcome>> {
    let hub = hub.clone();
    tokio::spawn(async move { hub.answer(answer).await })
}

/// What the lines say about presses.
fn lines(record: &Lines) -> Vec<Option<Outcome>> {
    let of = |line| match line {
        Event::AnswerReceived { .. } => Some(None),
        Event::AnswerDecided { outcome, .. } => Some(Some(outcome)),
        _ => None,
    };
    record.all().into_iter().filter_map(of).collect()
}

/// The satellite sees one request, and everybody who sent it hears the end.
#[tokio::test(start_paused = true)]
async fn copies_wait_for_the_one_that_is_under_way() {
    let bench = bench();
    let mut link = Link::up(&bench.hub).await;
    let press = answer_to(SATELLITE, 1);
    let copies: Vec<_> = (0..100).map(|_| send(&bench.hub, press.clone())).collect();
    let reply = link.asked().await;
    settle().await;
    reply.send(Outcome::Applied).unwrap();
    for copy in copies {
        assert_eq!(copy.await.unwrap().unwrap(), Outcome::Applied);
    }
    assert!(link.requests.try_recv().is_err());
    // The first word stands, also when the host is away by now.
    link.down().await;
    assert_eq!(
        bench.hub.answer(press).await.unwrap(),
        Outcome::Applied,
        "it was applied, so nobody may call it unreachable"
    );
    assert_eq!(lines(&bench.record), [None, Some(Outcome::Applied)]);
}

/// Another envelope with the number of an earlier press is nobody's retry.
#[tokio::test(start_paused = true)]
async fn a_used_number_means_the_first_envelope_only() {
    let bench = bench();
    let first = answer_to(SATELLITE, 1);
    let mut second = answer_to(SATELLITE, 2);
    second.request = first.request;
    second.signature = sign(&key(), &second.signed_bytes());
    let unreachable = Outcome::HostUnreachable;
    assert_eq!(bench.hub.answer(first.clone()).await.unwrap(), unreachable);
    let _link = Link::up(&bench.hub).await;
    assert_eq!(bench.hub.answer(second).await.unwrap(), Outcome::Malformed);
    assert_eq!(bench.hub.answer(first).await.unwrap(), unreachable);
    assert_eq!(lines(&bench.record), [None, Some(unreachable)]);
}

/// The satellite has the answer and says nothing, then the link breaks. The
/// agent may have it, so nobody may call this press refused.
#[tokio::test(start_paused = true)]
async fn a_press_that_left_is_not_called_refused() {
    let bench = bench();
    let press = answer_to(SATELLITE, 1);
    let mut link = Link::up(&bench.hub).await;
    let first = send(&bench.hub, press.clone());
    let held = link.asked().await;
    assert!(matches!(first.await.unwrap(), Err(Error::Undecided)));
    tokio::time::sleep(PATIENCE).await;
    link.down().await;
    let again = bench.hub.answer(press.clone()).await;
    assert!(matches!(again, Err(Error::Undecided)), "{again:?}");
    drop(held);

    let mut link = Link::up(&bench.hub).await;
    let again = send(&bench.hub, press);
    link.asked().await.send(Outcome::Applied).unwrap();
    assert_eq!(again.await.unwrap().unwrap(), Outcome::Applied);
    settle().await;
    assert_eq!(lines(&bench.record), [None, Some(Outcome::Applied)]);
}

/// The link breaks with the answer on it, and the person is sent to the
/// terminal. A copy must not act behind their back afterwards.
#[tokio::test(start_paused = true)]
async fn an_answer_lost_on_the_way_stays_unknown() {
    let bench = bench();
    let press = answer_to(SATELLITE, 1);
    let mut link = Link::up(&bench.hub).await;
    let sent = send(&bench.hub, press.clone());
    drop(link.asked().await);
    assert_eq!(sent.await.unwrap().unwrap(), Outcome::Unknown);
    link.down().await;
    let mut link = Link::up(&bench.hub).await;
    assert_eq!(bench.hub.answer(press).await.unwrap(), Outcome::Unknown);
    assert!(link.requests.try_recv().is_err());
    assert_eq!(lines(&bench.record), [None, Some(Outcome::Unknown)]);
}

/// After a restart the hub knows only what is in the record. So it does not say
/// "refused" when it cannot write that down.
#[tokio::test(start_paused = true)]
async fn a_refusal_that_cannot_be_written_is_not_given() {
    let bench = bench();
    let press = answer_to(SATELLITE, 1);
    for broken in [&bench.record.full, &bench.record.undecided] {
        broken.store(true, Ordering::SeqCst);
        let failed = bench.hub.answer(press.clone()).await;
        assert!(matches!(failed, Err(Error::Stopped(_))), "{failed:?}");
        broken.store(false, Ordering::SeqCst);
    }
    let mut link = Link::up(&bench.hub).await;
    let again = send(&bench.hub, press);
    link.asked().await.send(Outcome::Applied).unwrap();
    assert_eq!(again.await.unwrap().unwrap(), Outcome::Applied);
    settle().await;
    assert_eq!(lines(&bench.record), [None, Some(Outcome::Applied)]);
}

/// The same for an answer that was lost on the way. The satellite may have it,
/// so the device is told to ask again and gets the satellite's word.
#[tokio::test(start_paused = true)]
async fn a_loss_that_cannot_be_written_is_not_reported() {
    let bench = bench();
    let press = answer_to(SATELLITE, 1);
    let mut link = Link::up(&bench.hub).await;
    bench.record.undecided.store(true, Ordering::SeqCst);
    let sent = send(&bench.hub, press.clone());
    drop(link.asked().await);
    let sent = sent.await.unwrap();
    assert!(matches!(sent, Err(Error::Undecided)), "{sent:?}");
    bench.record.undecided.store(false, Ordering::SeqCst);
    let again = send(&bench.hub, press);
    link.asked().await.send(Outcome::Applied).unwrap();
    assert_eq!(again.await.unwrap().unwrap(), Outcome::Applied);
    settle().await;
    assert_eq!(lines(&bench.record), [None, Some(Outcome::Applied)]);
}

/// The hub was restarted between a refusal and a late copy of the same press.
#[tokio::test(start_paused = true)]
async fn a_refusal_of_an_earlier_run_still_counts() {
    let (before, after) = (bench(), bench());
    let press = answer_to(SATELLITE, 1);
    let refused = before.hub.answer(press.clone()).await.unwrap();
    assert_eq!(refused, Outcome::HostUnreachable);
    let read = before.record.all().into_iter().filter_map(|line| {
        let Event::AnswerDecided {
            device,
            request,
            content,
            outcome,
            ..
        } = line
        else {
            return None;
        };
        let content = *Digest::parse(&content).unwrap().as_bytes();
        Some((device, request, content, outcome))
    });
    after.hub.remember_answers(read);
    let mut link = Link::up(&after.hub).await;
    assert_eq!(after.hub.answer(press).await.unwrap(), refused);
    assert!(link.requests.try_recv().is_err());
    assert!(lines(&after.record).is_empty());
}

/// The hub was killed right after it had passed an answer on. Its next run finds
/// the link down, and must not say that the press failed: it may have been
/// applied.
#[tokio::test(start_paused = true)]
async fn a_press_of_a_killed_hub_is_not_called_refused() {
    let (before, after) = (bench(), bench());
    let press = answer_to(SATELLITE, 1);
    let mut link = Link::up(&before.hub).await;
    let _lost = send(&before.hub, press.clone());
    let _held = link.asked().await;
    let read = before
        .record
        .all()
        .into_iter()
        .filter_map(|line| match line {
            Event::AnswerReceived {
                device, request, ..
            } => Some((device, request)),
            _ => None,
        });
    after.hub.remember_undecided(read);
    let away = after.hub.answer(press.clone()).await;
    assert!(matches!(away, Err(Error::Undecided)), "{away:?}");
    let mut link = Link::up(&after.hub).await;
    let again = send(&after.hub, press);
    link.asked().await.send(Outcome::Applied).unwrap();
    assert_eq!(again.await.unwrap().unwrap(), Outcome::Applied);
    settle().await;
    // It was received by the run before.
    assert_eq!(lines(&after.record), [Some(Outcome::Applied)]);
}

/// This host's origin writes its own lines into the same record. Only what
/// never reached it is left to the hub.
#[tokio::test(start_paused = true)]
async fn the_lines_of_this_host_are_left_to_its_origin() {
    let bench = bench();
    let (handle, mut requests) = OriginHandle::new(HOST);
    let (_events, receiver) = mpsc::channel(4);
    bench.hub.attach(handle, receiver).unwrap();
    let sent = send(&bench.hub, answer(1));
    let Some(OriginRequest::Answer { reply, .. }) = requests.recv().await else {
        panic!("no answer arrived");
    };
    reply.send(Outcome::Applied).unwrap();
    assert_eq!(sent.await.unwrap().unwrap(), Outcome::Applied);
    assert!(lines(&bench.record).is_empty());
    drop(requests);
    let gone = bench.hub.answer(answer(2)).await.unwrap();
    assert_eq!(gone, Outcome::HostUnreachable);
    assert_eq!(lines(&bench.record), [None, Some(gone)]);
}

/// Each host has its own places. A device can invent hosts, so all that are not
/// linked have the places of one.
#[tokio::test(start_paused = true)]
async fn places_are_counted_per_host() {
    let bench = bench();
    let _link = Link::up(&bench.hub).await;
    let mut sent = Vec::new();
    for number in 0..65 {
        sent.push(send(&bench.hub, answer_to(SATELLITE, number)));
    }
    settle().await;
    let busy = bench.hub.answer(answer_to(SATELLITE, 99)).await;
    assert!(matches!(busy, Err(Error::Busy)));
    let elsewhere = bench.hub.answer(answer(98)).await.unwrap();
    assert_eq!(elsewhere, Outcome::HostUnreachable);

    let mut presses = Presses::default();
    for number in 0..64u8 {
        let press = (DEVICE, RequestId::from_bytes([number; 16]));
        assert!(presses.arrived(press, [0; 32], None).is_ok());
    }
    let one_more = (DEVICE, RequestId::from_bytes([64; 16]));
    assert!(matches!(
        presses.arrived(one_more, [0; 32], None),
        Err(Error::Busy)
    ));
    assert!(presses.arrived(one_more, [0; 32], Some(SATELLITE)).is_ok());
}

#[tokio::test]
async fn the_memory_for_presses_is_bounded() {
    let bench = bench();
    let decided = (0..10_000u32).map(|number| {
        let mut request = [0; 16];
        request[..4].copy_from_slice(&number.to_be_bytes());
        let request = RequestId::from_bytes(request);
        (DEVICE, request, [1; 32], Outcome::HostUnreachable)
    });
    bench.hub.remember_answers(decided.clone());
    bench.hub.remember_answers(decided);
    assert_eq!(lock(&bench.hub.0.presses).sizes(), (4_096, 4_096, 0));
    for _ in 0..3 {
        bench.hub.answer(answer(1)).await.unwrap();
    }
    assert_eq!(lock(&bench.hub.0.presses).sizes(), (4_096, 4_096, 0));
}
