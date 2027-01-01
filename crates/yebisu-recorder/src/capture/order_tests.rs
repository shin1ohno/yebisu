use super::*;

const WIDE: (u16, u16) = (100, 40);
const SMALL: (u16, u16) = (60, 20);

/// Numbers that look random and are the same for the same seed.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % sides
    }
}

/// What a program with the whole screen draws for a size: each row in its place.
fn page((cols, rows): (u16, u16), turn: usize) -> Vec<u8> {
    let row = |row: usize| {
        let text = format!("turn {turn} row {row} {}", "abcdefghij".repeat(12));
        let text: String = text.chars().take(usize::from(cols) - 1).collect();
        format!("\x1b[{row};1H{text}\x1b[K")
    };
    (1..=usize::from(rows)).map(row).collect::<String>().into()
}

fn small(screen: &mut Screen) -> Vec<String> {
    screen.rows()
}

/// The core's screen: the size changes between the two.
fn core(before: &[u8], behind: &[u8]) -> Vec<String> {
    let mut screen = Screen::new(WIDE.0, WIDE.1);
    screen.feed(b"\x1b[?1049h");
    screen.feed(before);
    screen.set_size(SMALL.0, SMALL.1);
    screen.feed(behind);
    small(&mut screen)
}

/// The recorded one: the size stands behind `late` bytes that came after it, or
/// before so many that came first.
fn recorded(before: &[u8], behind: &[u8], late: isize) -> Screen {
    let mut screen = Screen::new(WIDE.0, WIDE.1);
    screen.feed(b"\x1b[?1049h");
    let all = [before, behind].concat();
    let at = before.len().saturating_add_signed(late);
    let from = before.len().min(at);
    screen.feed(&all[..from]);
    screen.doubt();
    screen.feed(&all[from..at]);
    screen.resize(SMALL.0, SMALL.1);
    screen.feed(&all[at..]);
    screen
}

#[test]
fn a_size_at_a_wrong_place_is_found_wherever_it_belongs() {
    let mut dice = Dice(7);
    let mut wrong = 0;
    for _ in 0..60 {
        let before: Vec<u8> = (0..1 + dice.roll(3))
            .flat_map(|turn| page(WIDE, turn))
            .collect();
        // Most programs draw everything for the new size, some only a part of it.
        let behind = page(SMALL, 9);
        let behind = &behind[..behind.len() / (1 + dice.roll(3))];
        let theirs = core(&before, behind);
        let late = if dice.roll(2) == 0 {
            dice.roll(behind.len() + 1) as isize
        } else {
            -(dice.roll(before.len().min(3000)) as isize)
        };
        let mut ours = recorded(&before, behind, late);
        if small(&mut ours) == theirs {
            continue;
        }
        wrong += 1;
        let found = ours.in_other_order(|screen| small(screen) == theirs);
        assert!(found.is_some(), "{late} of {}", behind.len());
    }
    assert!(wrong > 20, "{wrong} were drawn wrongly");
}

#[test]
fn bytes_that_are_missing_around_a_change_are_not_found_in_any_order() {
    let mut dice = Dice(11);
    let mut lost = 0;
    for _ in 0..40 {
        let (before, behind) = (page(WIDE, 1), page(SMALL, 2));
        let theirs = core(&before, &behind);
        let from = dice.roll(behind.len() - 120);
        let hole = from..from + 60 + dice.roll(60);
        let less = [&behind[..hole.start], &behind[hole.end..]].concat();
        let late = dice.roll(less.len());
        let mut ours = recorded(&before, &less, late as isize);
        assert_ne!(small(&mut ours), theirs, "the loss shows");
        lost += 1;
        assert!(
            ours.in_other_order(|screen| small(screen) == theirs)
                .is_none(),
            "{hole:?} late {late}"
        );
    }
    assert_eq!(lost, 40);
}

#[test]
fn changes_that_follow_each_other_are_moved_together() {
    let sizes = [WIDE, SMALL, (80, 30), (70, 24), SMALL];
    // None of them draws all: what an earlier one left is still to be seen.
    let part = |at: usize| {
        let page = page(sizes[at], at);
        page[..page.len() * (6 - at) / 7].to_vec()
    };
    let mut theirs = Screen::new(WIDE.0, WIDE.1);
    let mut ours = Screen::new(WIDE.0, WIDE.1);
    for screen in [&mut theirs, &mut ours] {
        screen.feed(b"\x1b[?1049h");
        screen.feed(&part(0));
    }
    for (at, (cols, rows)) in sizes.iter().enumerate().skip(1) {
        theirs.set_size(*cols, *rows);
        theirs.feed(&part(at));
        // The word on every second one came too late.
        ours.doubt();
        if at % 2 == 0 {
            ours.feed(&part(at));
            ours.resize(*cols, *rows);
        } else {
            ours.resize(*cols, *rows);
            ours.feed(&part(at));
        }
    }
    let theirs = theirs.rows();
    assert_ne!(ours.rows(), theirs);
    assert!(
        ours.in_other_order(|screen| screen.rows() == theirs)
            .is_some()
    );
}

#[test]
fn what_is_kept_is_bounded_and_a_search_ends() {
    let mut screen = Screen::new(WIDE.0, WIDE.1);
    for _ in 0..CHANGES {
        screen.doubt();
        screen.feed(b"\x1b[1mx\r\n");
        screen.resize(SMALL.0, SMALL.1);
    }
    let mut tried = 0;
    let found = screen.in_other_order(|_| {
        tried += 1;
        false
    });
    assert!(found.is_none() && (2..=PLACES + 32).contains(&tried));
    screen.resize(WIDE.0, WIDE.1);
    assert!(screen.in_other_order(|_| true).is_none(), "too many");
    screen.doubt();
    screen.feed(b"a");
    screen.resize(SMALL.0, SMALL.1);
    assert!(screen.in_other_order(|_| true).is_some());
    let block = b"\x1b[1m0123456789abcde\n".repeat(MOST / 20 - 10);
    screen.feed(&block);
    let (mut tried, since) = (0, Instant::now());
    screen.in_other_order(|_| {
        tried += 1;
        false
    });
    println!("{tried} tried in {:?}", since.elapsed());
    assert!(tried <= DRAWN / block.len());
    screen.feed(&block);
    assert!(screen.in_other_order(|_| true).is_none(), "too much");
}
