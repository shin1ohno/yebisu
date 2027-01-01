//! Output that the program drew for a new size, and the word on that size, in the
//! order in which the connection brings them and in the one they belong in.

use super::*;

/// A full screen of 200x120, then the size of a person who joins.
const SIZE: (u16, u16) = (90, 35);

fn size() -> Event {
    let (cols, rows) = SIZE;
    Event::Size { cols, rows }
}

/// What a program with the whole screen draws for this size.
fn page(rows: u16, what: &str) -> Vec<u8> {
    let row = |row| format!("\x1b[{row};1H{what} in row {row}\x1b[K");
    (1..=rows).map(row).collect::<String>().into_bytes()
}

fn full(page: &[u8]) -> Vec<u8> {
    [b"\x1b[?1049h", page].concat()
}

/// A full-screen program that has stood still since 1100.
fn full_screen() -> Play {
    let mut play = Play::new(None);
    play.begin();
    play.data(1100, 1, &full(&page(120, "before")));
    play.headless("90x35");
    play.events();
    play
}

impl Play {
    fn turn(&mut self, at: u64) {
        let (cols, rows) = SIZE;
        self.notice(at, "t1", Change::Size { cols, rows });
    }

    fn settled(&mut self, at: u64) {
        self.worker.work(Item::Settled { at: Moment(at) });
    }

    fn times(&mut self) -> Vec<(u64, Event)> {
        let events = self.shelf.events.lock();
        let mut events = events.unwrap_or_else(PoisonError::into_inner);
        events.drain(..).map(|(at, event)| (at.0, event)).collect()
    }

    /// Lets the worker compare with the core's drawing of this. What it says at once,
    /// and what of a difference that stays.
    fn judged(&mut self, theirs: &[u8]) -> [Vec<Event>; 2] {
        thread::sleep(Duration::from_millis(320));
        self.asked();
        self.quiet();
        assert!(self.asked().contains("terminal.attach"));
        self.channel += 1;
        let (cols, rows) = SIZE;
        let result = Ok(Box::new(Attached {
            channel: self.channel,
            terminal: Terminal {
                cols,
                rows,
                ..terminal("t1")
            },
            size_control: false,
        }));
        self.worker.work(Item::Attached {
            at: Moment(1300),
            asked: Moment(1300),
            address: "t1".to_owned(),
            opening: Opening::Check,
            result,
        });
        let drawing = [&PREFIX[..], theirs, b"\x1b[?9001l"].concat();
        self.data(1300, self.channel, &drawing);
        self.quiet();
        let at_once = self.events();
        thread::sleep(Duration::from_millis(520));
        self.quiet();
        [at_once, self.events()]
    }
}

#[test]
fn what_a_program_draws_for_a_new_size_is_recorded_behind_it() {
    let mut play = full_screen();
    let drawn = page(35, "after");
    play.bring(1150, 1, &drawn, 0);
    assert!(play.events().is_empty(), "a size may come");
    play.turn(1153);
    play.settled(1153);
    let wanted = [(1150, size()), (1150, Event::Output(drawn.clone()))];
    assert_eq!(play.times(), wanted);
    let [at_once, later] = play.judged(&full(&drawn));
    assert!(
        matches!(at_once[..], [Event::Compared { differed: 0, .. }]) && later.is_empty(),
        "{at_once:?} {later:?}"
    );
}

#[test]
fn what_is_held_is_recorded_as_soon_as_it_is_in_order() {
    let output = |text: &str| Event::Output(text.as_bytes().to_vec());
    let mut play = full_screen();
    // A part may be in order already.
    play.bring(1150, 1, b"ab", 1);
    assert_eq!(play.times(), [(1150, output("a"))]);
    play.settled(1155);
    assert_eq!(play.times(), [(1150, output("b"))]);
    // Later output says so as well, and so does another event.
    play.bring(1160, 1, b"c", 0);
    play.bring(1170, 1, b"de", 1);
    assert_eq!(play.times(), [(1160, output("c")), (1170, output("d"))]);
    play.notice(1175, "t1", Change::Title("t".to_owned()));
    let told = play.times();
    assert_eq!(told[0], (1170, output("e")));
    assert!(matches!(told[1..], [(1175, Event::Title(_))]), "{told:?}");
    // The size it has already moves nothing.
    play.bring(1180, 1, b"f", 0);
    let (cols, rows) = (200, 120);
    play.notice(1181, "t1", Change::Size { cols, rows });
    assert_eq!(play.times(), [(1180, output("f"))]);
    // The end, and a connection that is lost.
    play.bring(1190, 1, b"g", 0);
    play.worker.work(Item::Down { at: Moment(1191) });
    assert_eq!(play.times(), [(1190, output("g"))]);
}

#[test]
fn nothing_is_proven_of_output_that_is_held() {
    let mut play = full_screen();
    let heard = |play: &Play| {
        let heard = play.shelf.heard.lock();
        let heard = heard.unwrap_or_else(PoisonError::into_inner);
        heard.last().copied()
    };
    assert_eq!(heard(&play), Some(1100));
    play.bring(1150, 1, b"x", 0);
    play.prove(1160, 1);
    play.prove(1170, 1);
    assert_eq!(heard(&play), Some(1100));
    play.settled(1171);
    play.prove(1180, 1);
    assert_eq!(heard(&play), Some(1170));
}

#[test]
fn output_is_not_held_for_ever() {
    let mut play = full_screen();
    play.bring(1150, 1, b"x", 0);
    play.quiet();
    assert!(play.events().is_empty());
    thread::sleep(Duration::from_millis(2000));
    play.quiet();
    assert_eq!(play.events()[0], Event::Output(b"x".to_vec()));
}

/// The core's rows after both, with the change of size between them. When the second
/// draws only some rows, the order is to be seen.
fn core(old: &[u8], new: &[u8]) -> Vec<String> {
    let mut core = crate::capture::screen::Screen::new(200, 120);
    core.feed(&full(old));
    core.resize(SIZE.0, SIZE.1);
    core.feed(new);
    core.rows()
}

/// What a busy program printed before the change may come behind the word on it, or
/// what it printed afterwards before it. Nothing tells them apart but the screen.
#[test]
fn a_size_at_a_wrong_place_costs_a_drawing_and_no_gap() {
    let (old, new) = (page(120, "early"), page(20, "late"));
    let theirs: String = core(&old, &new)
        .iter()
        .enumerate()
        .map(|(row, text)| format!("\x1b[{};1H{text}", row + 1))
        .collect();
    for before in [true, false] {
        let mut play = full_screen();
        if before {
            // Silent for 10 ms and then 10 ms before the word: no answer to it.
            play.more(1140, 1, &old);
            play.bring(1150, 1, &new, 0);
            play.turn(1160);
        } else {
            play.turn(1150);
            play.more(1151, 1, &[&old[..], &new].concat());
        }
        play.events();
        let [at_once, later] = play.judged(&full(theirs.as_bytes()));
        let is_drawn = matches!(
            at_once[..],
            [
                Event::Compared { differed: 0, .. },
                Event::Paint {
                    reason: PaintReason::Redrawn,
                    ..
                }
            ]
        );
        assert!(is_drawn && later.is_empty(), "{before}: {at_once:?}");
    }
}

/// The same moments with a row that never came, or a part of one.
#[test]
fn a_loss_at_a_change_of_size_is_declared() {
    let (old, new) = (page(120, "before"), page(35, "after"));
    for (from, to) in [(0, 30), (100, 103), (new.len() - 40, new.len() - 10)] {
        let less = [&new[..from], &new[to..]].concat();
        for order in 0..3 {
            let mut play = full_screen();
            match order {
                // Held, behind its size, and before it by mistake.
                0 => {
                    play.bring(1150, 1, &less, 0);
                    play.turn(1151);
                }
                1 => {
                    play.turn(1150);
                    play.more(1151, 1, &less);
                }
                _ => {
                    play.more(1140, 1, &old);
                    play.bring(1141, 1, &less, 0);
                    play.turn(1160);
                }
            }
            play.events();
            let [at_once, later] = play.judged(&full(&new));
            assert!(at_once.is_empty(), "a difference has to stay: {at_once:?}");
            let gap = gap(GapCause::Unexplained, 995, 5000, None);
            assert!(
                matches!(later[0], Event::Compared { differed: 1.., .. }) && later[1] == gap,
                "{from}..{to} in order {order}: {later:?}"
            );
        }
    }
}

/// On the main screen two emulators wrap rows differently, and a program that goes up
/// some rows to wipe them wipes others. All that either shows was printed. What was not,
/// or not as often, is missing.
#[test]
fn rows_that_are_only_elsewhere_after_a_change_of_size_are_no_gap() {
    let status = "\x1b[1A\x1b[2Kthe state of the work\r\n";
    let left = |more: &str| format!("{}the state of the work\r\n{more}", lines(5..10));
    for (theirs, gaps) in [
        (left("the state of the work\r\n"), 0),
        (left("another state\r\n"), 1),
        (left(&"the state of the work\r\n".repeat(3)), 1),
    ] {
        let mut play = Play::new(None);
        play.begin();
        play.data(1100, 1, lines(0..10).as_bytes());
        play.headless("90x35");
        play.turn(1150);
        play.more(1160, 1, status.repeat(2).as_bytes());
        play.events();
        let [at_once, later] = play.judged(theirs.as_bytes());
        assert!(at_once.is_empty(), "it has to stay: {at_once:?}");
        let found = later.iter().filter(|e| matches!(e, Event::Gap(_)));
        assert_eq!(found.count(), gaps, "{theirs}: {later:?}");
        let drawn = matches!(later.last(), Some(Event::Paint { .. }));
        assert!(drawn, "{later:?}");
    }
}

/// A program that ends before its screen is compared: the core only has its text.
#[test]
fn a_last_screen_is_held_against_every_order_too() {
    let (old, new) = (page(120, "early"), page(20, "late"));
    let text = core(&old, &new).join("\n");
    for (from, to, gaps) in [(0, 0, 0), (90, 120, 1)] {
        let less = [&new[..from], &new[to..]].concat();
        let mut play = full_screen();
        play.more(1140, 1, &old);
        play.bring(1150, 1, &less, 0);
        play.turn(1160);
        play.close(1500, exit());
        play.read(1501, Reading::Last, &text);
        let events = play.events();
        let found = events.iter().filter(|e| matches!(e, Event::Gap(_)));
        assert_eq!(found.count(), gaps, "{events:?}");
        let drawn = events.iter().find_map(|event| match event {
            Event::Paint { reason, .. } => Some(*reason),
            _ => None,
        });
        let wanted = [PaintReason::Redrawn, PaintReason::AttachedAgain][gaps];
        assert_eq!(drawn, Some(wanted));
    }
}

/// To say that a screen was not compared for long is a fact of now, and output that
/// still waits came before it: that must not get a later moment for it.
#[test]
fn what_was_not_compared_is_not_said_while_output_waits() {
    let mut play = full_screen();
    let long_ago = Instant::now().checked_sub(Duration::from_secs(100));
    let long_ago = long_ago.unwrap_or_else(|| panic!("this host has just started"));
    play.more(1150, 1, b"x");
    play.events();
    let on = play.on(1);
    assert!(
        play.worker
            .queue
            .push_data(Moment(1160), on, b"waits", true)
    );
    for terminal in play.worker.terminals.values_mut() {
        (terminal.checked, terminal.told) = (long_ago, long_ago);
        // No comparison comes about.
        terminal.paused = Some(Instant::now() + Duration::from_secs(100));
    }
    play.worker.tick();
    assert!(play.events().is_empty());
    drop(play.worker.queue.pop(Duration::ZERO));
    play.worker.tick();
    let nothing = Event::Compared {
        rows: 0,
        differed: 0,
    };
    assert_eq!(play.times(), [(5000, nothing)]);
}
