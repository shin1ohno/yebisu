use super::*;

const NOW: Duration = Duration::ZERO;

fn channel(number: u32) -> Channel {
    Channel {
        generation: 1,
        number,
    }
}

fn data(queue: &Queue) -> Option<(u64, u32, usize)> {
    match queue.pop(NOW) {
        Popped::Item(item) => match item {
            Item::Data { at, channel, bytes } => Some((at.0, channel.number, bytes.len())),
            other => panic!("{other:?}"),
        },
        Popped::Idle | Popped::Closed => None,
    }
}

#[test]
fn output_of_one_moment_is_one_piece_and_never_passes_a_fact() {
    let queue = Queue::new(1 << 20);
    let output = |at, number, bytes: &[u8]| {
        assert!(queue.push_data(Moment(at), channel(number), bytes));
    };
    output(100, 1, b"ab");
    output(105, 2, b"other");
    output(106, 1, b"cd");
    output(140, 1, b"later");
    let found: Vec<_> = std::iter::from_fn(|| data(&queue)).collect();
    assert_eq!(found, [(100, 1, 4), (105, 2, 5), (140, 1, 5)]);
    output(141, 1, b"x");
    let clock = Item::Clock {
        at: Moment(141),
        wall: Moment(1),
    };
    queue.push(clock, 0).unwrap_or_else(|e| panic!("{e}"));
    output(142, 1, b"y");
    output(143, 1, b"z");
    assert_eq!(data(&queue), Some((141, 1, 1)));
    assert!(matches!(queue.pop(NOW), Popped::Item(Item::Clock { .. })));
    assert_eq!(data(&queue), Some((142, 1, 2)));
    assert_eq!(queue.waiting(), 0);
    assert!(queue.lock().streams.is_empty());
}

#[test]
fn a_flood_is_refused_and_costs_only_its_own_stream() {
    let queue = Queue::new(1 << 20);
    let piece = [0; 64 << 10];
    let taken = (0..100).filter(|_| queue.push_data(Moment(1), channel(1), &piece));
    assert_eq!(taken.count(), 7, "half of the queue");
    assert!(queue.push_data(Moment(1), channel(2), b"quiet"));
    let fact = || Item::Dropped {
        at: Moment(1),
        channel: channel(1),
    };
    queue.push(fact(), 100).unwrap_or_else(|e| panic!("{e}"));
    assert!(queue.push(fact(), 1 << 20).is_err());
    let down = Item::Down { at: Moment(1) };
    queue.push(down, 1 << 30).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn a_closed_queue_is_emptied_first() {
    let queue = Queue::new(1 << 20);
    assert!(matches!(queue.pop(NOW), Popped::Idle));
    queue.push_data(Moment(1), channel(1), b"x");
    queue.close();
    assert_eq!(data(&queue), Some((1, 1, 1)));
    assert!(matches!(queue.pop(NOW), Popped::Closed));
}

#[test]
fn a_queue_knows_whose_output_waits() {
    let queue = Queue::new(1 << 20);
    queue.push_data(Moment(1), channel(1), b"x");
    assert!(queue.holds(channel(1)) && !queue.holds(channel(2)));
    assert_eq!(data(&queue), Some((1, 1, 1)));
    assert!(!queue.holds(channel(1)));
}
