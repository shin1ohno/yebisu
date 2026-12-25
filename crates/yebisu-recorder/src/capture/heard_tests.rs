//! Where a gap begins: at the last proof that the terminal was heard, and never
//! a moment later than that proves.

use super::*;
use crate::capture::heard::Heard;

impl Play {
    /// The core restarts. Returns where the gap begins.
    fn gap_after_a_restart(&mut self) -> u64 {
        self.events();
        self.worker.work(Item::Down { at: Moment(9000) });
        let (core, wire) = core(self.state.path(), "core", 2);
        self.wire = wire;
        self.worker.work(Item::Up {
            at: Moment(9100),
            core,
            terminals: vec![terminal("t1")],
        });
        self.attach(9200, Opening::First, &paint("", "something else"));
        self.first_gap()
    }

    fn first_gap(&mut self) -> u64 {
        let events = self.events();
        let gap = events.iter().find_map(|event| match event {
            Event::Gap(gap) => Some(gap.from.0),
            _ => None,
        });
        gap.unwrap_or_else(|| panic!("no gap in {events:?}"))
    }

    fn heard(&self) -> Vec<u64> {
        let heard = self.shelf.heard.lock();
        heard.unwrap_or_else(PoisonError::into_inner).clone()
    }
}

#[test]
fn a_gap_begins_at_the_last_proof_that_another_one_confirmed() {
    let mut play = Play::new(None);
    play.begin();
    play.data(1100, 1, b"hello\r\n");
    // An hour of nothing.
    for at in [2000, 3000, 4000] {
        play.prove(at, 1);
    }
    assert_eq!(play.gap_after_a_restart(), 3000);
}

#[test]
fn output_confirms_every_proof_before_it() {
    let mut play = Play::new(None);
    play.begin();
    play.prove(2000, 1);
    play.more(2100, 1, b"hello\r\n");
    // This has not been proven to be all.
    play.more(2900, 1, b"again\r\n");
    assert_eq!(play.gap_after_a_restart(), 2000);
}

#[test]
fn without_any_proof_a_gap_begins_where_the_stream_was_asked_for() {
    let mut play = Play::new(None);
    play.notice(4000, "t1", Change::Created(Box::new(terminal("t1"))));
    play.worker.work(Item::Attached {
        at: Moment(4500),
        asked: Moment(4100),
        address: "t1".to_owned(),
        opening: Opening::First,
        result: Ok(Box::new(Attached {
            channel: 1,
            terminal: terminal("t1"),
            size_control: false,
        })),
    });
    play.channel = 1;
    play.more(4500, 1, &paint("", "$ "));
    // What was printed just before may still have been on its way to the core.
    assert_eq!(play.gap_after_a_restart(), 3100);
}

/// While the core drops output its stream has nothing for a moment.
#[test]
fn the_proof_before_a_drawing_in_the_stream_does_not_count() {
    for direct in [false, true] {
        let mut play = Play::new(None);
        play.begin();
        play.data(1100, 1, b"hello\r\n");
        play.prove(2000, 1);
        play.prove(3000, 1);
        if direct {
            // A second time so soon it is not asked for history.
            play.more(3001, 1, &paint("", "one"));
            play.attach(3002, Opening::Again, &paint("", "one"));
            assert_eq!(play.first_gap(), 2000);
            play.prove(4000, play.channel);
            play.prove(5000, play.channel);
            play.more(5001, play.channel, &paint("", "two"));
            assert_eq!(play.first_gap(), 4000);
            // Nobody says when the core drew that.
            play.more(5002, play.channel, &paint("", "three"));
            assert_eq!(play.first_gap(), 4000);
        } else {
            play.more(3001, 1, &paint("", "dropped"));
            play.attach(3002, Opening::Again, &paint("", "dropped"));
            assert_eq!(play.first_gap(), 2000);
        }
    }
}

/// Somebody may have it scrolled for its history, and then its output is withheld.
#[test]
fn a_program_that_can_be_scrolled_is_believed_only_after_a_while_or_with_output() {
    let mut play = Play::new(None);
    play.begin();
    // One that does not take the wheel is not scrolled.
    play.data(1100, 1, b"\x1b[?1049hhello\r\n");
    play.prove(1200, 1);
    play.prove(1300, 1);
    assert_eq!(play.heard().last(), Some(&1200));
    play.data(1400, 1, b"\x1b[?1000h");
    let sure = play.heard();
    for at in [2000, 3000, 4000] {
        play.prove(at, 1);
    }
    assert_eq!(play.heard(), sure);
    play.more(4100, 1, b"more\r\n");
    assert_eq!(play.heard().last(), Some(&4000));
    play.prove(5000, 1);
    play.prove(6000, 1);
    assert_eq!(play.gap_after_a_restart(), 4000);

    let start = Instant::now();
    let after = |seconds| start + Duration::from_secs(seconds);
    let mut heard = Heard::default();
    for second in 0..60 {
        heard.proof(Moment(second * 1000), after(second), true);
        assert_eq!(heard.until().0, second.saturating_sub(45) * 1000);
    }
}

#[test]
fn a_proof_counts_only_for_what_is_recorded() {
    let mut play = Play::new(None);
    play.begin();
    play.data(1100, 1, b"hello\r\n");
    let sure = play.heard();
    // Of another stream.
    play.prove(2000, 7);
    play.prove(2000, 7);
    // While bytes are held back that may begin a drawing.
    play.more(2100, 1, &PREFIX[..40]);
    play.prove(2200, 1);
    play.prove(2300, 1);
    assert_eq!(play.heard(), sure);
    // While an interruption is open.
    play.more(2400, 1, &paint("", "dropped")[40..]);
    play.prove(2500, 1);
    play.prove(2600, 1);
    assert_eq!(play.heard(), sure);
    play.attach(2700, Opening::Again, &paint("", "dropped"));
    assert_eq!(play.first_gap(), 1100);
    // Of the stream before this one.
    let sure = play.heard();
    play.prove(3000, 1);
    play.prove(3100, 1);
    assert_eq!(play.heard(), sure);
}

#[test]
fn the_sink_hears_of_every_proof_after_the_events_it_is_about() {
    let mut play = Play::new(None);
    play.begin();
    play.prove(2000, 1);
    play.prove(3000, 1);
    assert_eq!(play.heard().last(), Some(&2000));
    // The sink refuses; what it says is missing begins there.
    *play
        .shelf
        .full
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = true;
    play.more(3100, 1, b"refused\r\n");
    play.prove(4000, 1);
    play.prove(5000, 1);
    assert_eq!(play.heard().last(), Some(&2000));
    *play
        .shelf
        .full
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = false;
    play.worker
        .terminals
        .values_mut()
        .for_each(Tracked::recover);
    play.quiet();
    play.attach(5100, Opening::Again, &paint("", "refused"));
    assert_eq!(play.first_gap(), 2000);
}

#[test]
fn a_recorder_that_comes_back_begins_where_it_was_heard_last() {
    let known = Known {
        last: yebisu_recall::event_code::Cursor {
            at: Moment(1000),
            seq: 40,
        },
        at: Moment(3000),
        tail: vec!["hello".to_owned()],
        cols: 200,
        rows: 120,
        ended: false,
    };
    let mut play = Play::new(Some(known));
    let (core, wire) = core(play.state.path(), "core", 1);
    play.wire = wire;
    play.worker.work(Item::Up {
        at: Moment(4000),
        core,
        terminals: vec![terminal("t1")],
    });
    play.attach(4001, Opening::First, &paint("", "hello, world"));
    assert_eq!(play.first_gap(), 3000);
}
