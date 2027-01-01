use super::*;
use std::time::Duration;
use yebisu_bell_core::{
    card::{Draft, Kind, Reply},
    id::{EvidenceHash, HostId},
};

const SENT: End = End {
    reached: true,
    again: Again::Never,
};
const LOST: End = End {
    reached: false,
    again: Again::Later(Trouble::Apple),
};
const LIMITED: End = End {
    reached: false,
    again: Again::Later(Trouble::Device),
};
const REFUSED: End = End {
    reached: false,
    again: Again::Never,
};
const REPLACED: End = End {
    reached: false,
    again: Again::Anew,
};

fn card(number: u8) -> Arc<Card> {
    let draft = Draft {
        question: QuestionId::from_bytes([number; 16]),
        host: HostId::from_bytes([1; 32]),
        host_name: "host".to_owned(),
        agent: "claude".to_owned(),
        place: "place".to_owned(),
        kind: Kind::Text,
        title: "title".to_owned(),
        body: "body".to_owned(),
        parts: Vec::new(),
        reply: Reply::Unlocked,
        evidence: EvidenceHash::from_bytes([0; 32]),
        asked_ms: u64::from(number),
        expires_ms: 1_000_000,
    };
    Arc::new(draft.finish().unwrap())
}

fn next(queue: &mut Queue) -> Option<Notice> {
    queue.next(8).map(|next| next.notice)
}

#[test]
fn asks_leave_in_order_and_side_by_side_up_to_the_limit() {
    let mut queue = Queue::default();
    for number in 1..=4 {
        assert!(queue.ask(card(number), None));
    }
    // The same question twice is one notice.
    assert!(queue.ask(card(1), None));
    for number in 1..=3 {
        let next = queue.next(3).unwrap();
        assert_eq!(next.question, card(number).question);
        assert_eq!(next.notice, Notice::Ask(card(number)));
        assert!(!next.repeated);
    }
    assert!(queue.next(3).is_none());
    queue.finish(&card(2).question, SENT, Instant::now(), &Pace::default());
    assert_eq!(queue.next(3).unwrap().notice, Notice::Ask(card(4)));
}

#[test]
fn the_end_waits_for_the_question() {
    let (mut queue, pace) = (Queue::default(), Pace::default());
    let card = card(1);
    queue.ask(card.clone(), None);
    let Next { question, stop, .. } = queue.next(8).unwrap();
    assert!(!stop.is_requested());
    assert_eq!(queue.close(&question, Closed::Answered), Closing::Settled);
    assert!(stop.is_requested(), "no further attempts");
    assert_eq!(next(&mut queue), None);
    queue.finish(&question, SENT, Instant::now(), &pace);
    let gone = Notice::Gone(card, Closed::Answered);
    assert_eq!(next(&mut queue), Some(gone));
    // A second reason changes nothing.
    assert_eq!(queue.close(&question, Closed::Expired), Closing::Settled);
    queue.finish(&question, SENT, Instant::now(), &pace);
    assert_eq!(next(&mut queue), None);
    assert!(queue.entries.is_empty() && queue.is_idle());
}

#[test]
fn a_question_that_closed_in_line_is_reported_and_never_sent() {
    let mut queue = Queue::default();
    queue.ask(card(1), None);
    queue.ask(card(2), None);
    assert_eq!(
        queue.close(&card(1).question, Closed::AnsweredAtTerminal),
        Closing::NeverSent(card(1))
    );
    assert_eq!(next(&mut queue), Some(Notice::Ask(card(2))));
    assert_eq!(next(&mut queue), None);
    assert_eq!(
        queue.close(&card(1).question, Closed::Expired),
        Closing::Settled
    );
}

#[test]
fn a_device_that_never_had_the_question_is_not_told_its_end() {
    for end in [LOST, REFUSED] {
        // Closed after the last attempt.
        let (mut queue, pace) = (Queue::default(), Pace::default());
        queue.ask(card(1), None);
        next(&mut queue);
        queue.finish(&card(1).question, end, Instant::now(), &pace);
        assert_eq!(
            queue.close(&card(1).question, Closed::Expired),
            Closing::Settled
        );
        assert!(queue.entries.is_empty());
        // Closed before it.
        queue.ask(card(2), None);
        next(&mut queue);
        queue.close(&card(2).question, Closed::Expired);
        queue.finish(&card(2).question, end, Instant::now(), &pace);
        assert!(queue.entries.is_empty() && next(&mut queue).is_none());
    }
}

#[test]
fn rounds_get_longer_and_then_repeat() {
    let (mut queue, pace) = (Queue::default(), Pace::default());
    let mut now = Instant::now();
    queue.ask(card(1), None);
    for (round, pause) in [15, 30, 60, 60, 60].into_iter().enumerate() {
        let next = queue.next(8).unwrap();
        assert_eq!(next.notice, Notice::Ask(card(1)));
        assert_eq!(next.repeated, round > 0);
        queue.finish(&card(1).question, LOST, now, &pace);
        let due = now + Duration::from_secs(pause);
        assert_eq!(queue.next_wake(), Some(due));
        queue.wake(due - Duration::from_millis(1));
        assert!(queue.next(8).is_none());
        queue.wake(due);
        now = due;
    }
    // Nothing more once Apple took it.
    next(&mut queue);
    queue.finish(&card(1).question, SENT, now, &pace);
    assert_eq!(queue.next_wake(), None);
}

#[test]
fn the_end_of_a_question_is_given_up_after_some_rounds() {
    let (mut queue, pace) = (Queue::default(), Pace::default());
    let mut now = Instant::now();
    queue.ask(card(1), None);
    next(&mut queue);
    queue.finish(&card(1).question, SENT, now, &pace);
    queue.close(&card(1).question, Closed::Answered);
    let mut rounds = 0;
    while next(&mut queue).is_some() {
        rounds += 1;
        queue.finish(&card(1).question, LOST, now, &pace);
        now += Duration::from_secs(300);
        queue.wake(now);
    }
    assert_eq!(rounds, GONE_ROUNDS + 1);
    assert!(queue.entries.is_empty());
}

#[test]
fn a_new_token_gets_what_the_old_one_never_brought() {
    let (mut queue, pace) = (Queue::default(), Pace::default());
    for number in 1..=3 {
        queue.ask(card(number), None);
        next(&mut queue);
    }
    let now = Instant::now();
    queue.finish(&card(3).question, REFUSED, now, &pace);
    queue.finish(&card(2).question, SENT, now, &pace);
    queue.finish(&card(1).question, LOST, now, &pace);
    queue.token_changed();
    assert_eq!(next(&mut queue), Some(Notice::Ask(card(1))));
    assert_eq!(next(&mut queue), Some(Notice::Ask(card(3))));
    assert_eq!(next(&mut queue), None);
}

#[test]
fn what_failed_at_a_replaced_token_goes_to_the_new_one_at_once() {
    let (mut queue, pace) = (Queue::default(), Pace::default());
    let now = Instant::now();
    queue.ask(card(1), None);
    // After a failed round, so that the new token gets all attempts again.
    next(&mut queue);
    queue.finish(&card(1).question, LOST, now, &pace);
    queue.wake(now + Duration::from_secs(15));
    assert!(queue.next(8).unwrap().repeated);
    queue.token_changed();
    assert_eq!(next(&mut queue), None, "one at a time");
    queue.finish(&card(1).question, REPLACED, now, &pace);
    let again = queue.next(8).unwrap();
    assert_eq!(again.notice, Notice::Ask(card(1)));
    assert!(!again.repeated);
    // The end of a question takes the same way.
    queue.finish(&card(1).question, SENT, now, &pace);
    queue.close(&card(1).question, Closed::Answered);
    let gone = Notice::Gone(card(1), Closed::Answered);
    assert_eq!(next(&mut queue), Some(gone.clone()));
    queue.finish(&card(1).question, REPLACED, now, &pace);
    assert_eq!(next(&mut queue), Some(gone));
    queue.finish(&card(1).question, SENT, now, &pace);
    assert!(queue.entries.is_empty() && queue.is_idle());
}

#[test]
fn the_end_of_an_outage_ends_its_pauses_and_no_others() {
    let (mut queue, pace) = (Queue::default(), Pace::default());
    let now = Instant::now();
    for (number, end) in [(1, LOST), (2, LIMITED), (3, LOST), (4, REFUSED)] {
        queue.ask(card(number), None);
        next(&mut queue);
        queue.finish(&card(number).question, end, now, &pace);
    }
    assert_eq!(next(&mut queue), None);
    queue.way_found();
    assert!(queue.next(8).is_none(), "nothing waited for a way");
    queue.outage_over();
    assert_eq!(next(&mut queue), Some(Notice::Ask(card(1))));
    assert_eq!(next(&mut queue), Some(Notice::Ask(card(3))));
    assert_eq!(next(&mut queue), None);
    // The one that Apple called too much for this device keeps its pause.
    let due = now + Duration::from_secs(15);
    assert_eq!(queue.next_wake(), Some(due));
    queue.wake(due);
    assert_eq!(next(&mut queue), Some(Notice::Ask(card(2))));
}

#[test]
fn a_full_queue_says_so() {
    let mut queue = Queue::default();
    for number in 0..MAX_NOTICES {
        let mut other = Card::clone(&card(1));
        let mut bytes = [0; 16];
        bytes[..8].copy_from_slice(&number.to_be_bytes());
        other.question = QuestionId::from_bytes(bytes);
        assert!(queue.ask(Arc::new(other), None));
    }
    assert!(!queue.ask(card(1), None));
}

/// Small and repeatable; quality does not matter here.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

/// Any mix of questions, ends, answers and failures: what the device was sent
/// about one question is always asks and then at most ends, and in the end the
/// device was told the end of every question it may have seen.
#[test]
fn no_schedule_leaves_an_old_question_or_reorders_one() {
    let cards: Vec<Arc<Card>> = (0..=40).map(card).collect();
    let card = |number: u8| cards[usize::from(number)].clone();
    let (mut ends_told, mut never_left) = (0, 0);
    for seed in 1..=500 {
        let mut dice = Dice(seed * 0x9e37_79b9);
        let (mut queue, pace) = (Queue::default(), Pace::default());
        let mut now = Instant::now();
        let mut under_way: Vec<(QuestionId, bool)> = Vec::new();
        let mut asked = 0_u8;
        let mut closed: Vec<u8> = Vec::new();
        let mut never_sent: Vec<QuestionId> = Vec::new();
        // Per question: reached by an ask, told the end.
        let mut device: HashMap<QuestionId, (bool, bool)> = HashMap::new();
        let mut gone_rounds: HashMap<QuestionId, usize> = HashMap::new();
        for step in 0..400 {
            let draining = step >= 200;
            match dice.roll(if draining { 2 } else { 5 }) {
                0 => {
                    if let Some(Next {
                        question, notice, ..
                    }) = queue.next(3)
                    {
                        assert!(under_way.iter().all(|(other, _)| *other != question));
                        assert!(!never_sent.contains(&question));
                        let gone = matches!(notice, Notice::Gone(..));
                        let known = device.entry(question).or_default();
                        assert!(!known.1, "nothing follows a delivered end");
                        assert!(!gone || known.0, "an end only after an ask");
                        under_way.push((question, gone));
                    } else {
                        now += Duration::from_secs(400);
                        queue.wake(now);
                    }
                }
                1 => {
                    if !under_way.is_empty() {
                        let index = usize::try_from(dice.roll(under_way.len() as u64)).unwrap();
                        let (question, gone) = under_way.swap_remove(index);
                        let end = if draining {
                            SENT
                        } else {
                            [SENT, LOST, REFUSED, REPLACED, LIMITED]
                                [usize::try_from(dice.roll(5)).unwrap()]
                        };
                        let known = device.entry(question).or_default();
                        if gone {
                            let round = gone_rounds.entry(question).or_insert(0);
                            *round += 1;
                            known.1 |=
                                end.reached || end.again == Again::Never || *round > GONE_ROUNDS;
                        } else {
                            known.0 |= end.reached;
                        }
                        queue.finish(&question, end, now, &pace);
                    }
                }
                2 | 3 => {
                    if asked < 40 {
                        asked += 1;
                        queue.ask(card(asked), None);
                    }
                }
                _ => {
                    if asked > 0 {
                        let number = u8::try_from(dice.roll(u64::from(asked))).unwrap() + 1;
                        if let Closing::NeverSent(card) =
                            queue.close(&card(number).question, Closed::Answered)
                        {
                            never_sent.push(card.question);
                        }
                        closed.push(number);
                    }
                }
            }
        }
        never_left += never_sent.len();
        while let Some(Next {
            question, notice, ..
        }) = queue.next(8)
        {
            let known = device.entry(question).or_default();
            match notice {
                Notice::Ask(_) => known.0 = true,
                Notice::Gone(..) | Notice::Farewell(_) => known.1 = true,
            }
            queue.finish(&question, SENT, now, &pace);
        }
        for number in 1..=asked {
            let question = card(number).question;
            let (reached, told) = device.get(&question).copied().unwrap_or_default();
            if closed.contains(&number) {
                assert_eq!(reached, told, "seed {seed}: an old notice stays");
                ends_told += usize::from(told);
            } else {
                assert!(!told, "seed {seed}: an open question was called ended");
            }
        }
    }
    // The schedules were not all of one kind.
    assert!(ends_told > 1_000 && never_left > 1_000);
}
