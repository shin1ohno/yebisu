use super::super::tests::{content, ok};
use super::*;

const LABEL: &str = "t/live";

/// A live file, what went into it, and where each append ends.
struct Live {
    key: Key,
    bytes: Vec<u8>,
    plain: Vec<Vec<u8>>,
    ends: Vec<usize>,
}

fn live(sizes: &[usize]) -> Live {
    let key = ok(Key::generate());
    let mut appender = ok(Appender::new(&key, LABEL));
    let mut bytes = appender.header();
    let mut ends = Vec::new();
    let plain: Vec<Vec<u8>> = sizes.iter().map(|size| content(*size)).collect();
    for plain in &plain {
        bytes.extend(ok(appender.block(plain)));
        ends.push(bytes.len());
    }
    Live {
        key,
        bytes,
        plain,
        ends,
    }
}

impl Live {
    fn recover(&self, bytes: &[u8]) -> Result<(Vec<Vec<u8>>, Appender, usize)> {
        Appender::recover(&self.key, LABEL, bytes)
    }

    fn salvage(&self, bytes: &[u8]) -> Salvaged {
        ok(Appender::salvage(&self.key, LABEL, bytes))
    }

    /// Where append `number` starts.
    fn start(&self, number: usize) -> usize {
        number.checked_sub(1).map_or(HEADER, |last| self.ends[last])
    }

    /// The file has lost the appends `lost` says and no other.
    fn holds_all_but(&self, bytes: &[u8], lost: impl Fn(usize) -> bool) {
        let found = self.salvage(bytes);
        let first = (0..self.plain.len()).find(|number| lost(*number));
        let first = first.unwrap_or(self.plain.len());
        assert!(found.appends == self.plain[..first]);
        assert_eq!(found.whole, self.start(first));
        let blocks = |number: usize| self.plain[number].len().div_ceil(BLOCK).max(1) as u64;
        let later: Vec<Later> = (first..self.plain.len())
            .filter(|number| !lost(*number))
            .map(|number| Later {
                number: (0..number).map(blocks).sum(),
                plain: self.plain[number].clone(),
            })
            .collect();
        assert!(found.later == later);
        if first == self.plain.len() {
            assert_eq!(found.damage, Damage::None);
        } else if !later.is_empty() {
            assert_eq!(found.damage, Damage::Inside);
        }
    }
}

#[test]
fn appends_come_back_in_order() {
    let live = live(&[5, 0, BLOCK, BLOCK + 1, 3 * BLOCK, 80]);
    let (plain, appender, whole) = ok(live.recover(&live.bytes));
    assert!(plain == live.plain);
    assert_eq!(whole, live.bytes.len());
    assert_eq!(appender.next, 1 + 1 + 1 + 2 + 3 + 1);
    let (none, _, whole) = ok(live.recover(&live.bytes[..HEADER]));
    assert_eq!((none.len(), whole), (0, HEADER));
}

#[test]
fn a_file_cut_anywhere_gives_the_whole_appends_before_the_cut() {
    let live = live(&[30, 0, 41, 7]);
    for cut in 0..live.bytes.len() {
        let recovered = live.recover(&live.bytes[..cut]);
        if cut < HEADER {
            assert!(recovered.is_err(), "{cut}");
            continue;
        }
        let count = live.ends.iter().filter(|end| **end <= cut).count();
        let (plain, _, whole) = ok(recovered);
        assert_eq!(plain, live.plain[..count], "{cut}");
        let end = count.checked_sub(1).map_or(HEADER, |last| live.ends[last]);
        assert_eq!(whole, end, "{cut}");
    }
}

#[test]
fn an_append_of_several_blocks_is_whole_or_absent() {
    let live = live(&[10, 2 * BLOCK + 100]);
    // Cut in the third block and right after the second.
    for cut in [live.bytes.len() - 1, live.bytes.len() - (HEAD + 100 + TAG)] {
        let (plain, _, whole) = ok(live.recover(&live.bytes[..cut]));
        assert_eq!((plain.len(), whole), (1, live.ends[0]));
    }
}

#[test]
fn a_flipped_bit_is_an_error_or_drops_only_the_last_append() {
    let live = live(&[30, 0, 41, 7]);
    let last = live.ends[2];
    for bit in 0..live.bytes.len() * 8 {
        let mut damaged = live.bytes.clone();
        damaged[bit / 8] ^= 1 << (bit % 8);
        let recovered = live.recover(&damaged);
        if bit / 8 < last {
            assert!(recovered.is_err(), "bit {bit}");
        } else {
            let (plain, _, whole) = ok(recovered);
            assert_eq!((plain, whole), (live.plain[..3].to_vec(), last), "{bit}");
        }
    }
}

#[test]
fn a_flipped_bit_costs_its_own_append_and_no_other() {
    let live = live(&[30, 0, 41, 7]);
    for bit in HEADER * 8..live.bytes.len() * 8 {
        let mut damaged = live.bytes.clone();
        damaged[bit / 8] ^= 1 << (bit % 8);
        let hit = live.ends.iter().filter(|end| **end <= bit / 8).count();
        live.holds_all_but(&damaged, |number| number == hit);
        let damage = live.salvage(&damaged).damage;
        let expected = if hit == 3 {
            Damage::End
        } else {
            Damage::Inside
        };
        assert_eq!(damage, expected, "{bit}");
    }
}

#[test]
fn a_flipped_bit_early_in_a_long_file_leaves_the_rest() {
    let live = live(&[400; 600]);
    for at in [0, 9, 590] {
        // In the head and in the content.
        for byte in [3, HEAD + 100] {
            let mut damaged = live.bytes.clone();
            damaged[live.start(at) + byte] ^= 1;
            live.holds_all_but(&damaged, |number| number == at);
        }
    }
    let mut damaged = live.bytes.clone();
    for at in [20, 21, 300] {
        damaged[live.start(at) + 200] ^= 1;
    }
    live.holds_all_but(&damaged, |number| [20, 21, 300].contains(&number));
}

/// A crash of the host stores the pages that were not synced in any order: each
/// one is there or reads as zeros.
#[test]
fn pages_that_were_never_stored_cost_the_appends_on_them_alone() {
    const PAGE: usize = 4 << 10;
    let sizes: Vec<usize> = (0..24)
        .map(|at| match at {
            3 => 0,
            9 => BLOCK + 11,
            _ => 700 + at * 97,
        })
        .collect();
    let live = live(&sizes);
    let pages = live.bytes.len().div_ceil(PAGE);
    let without = |missing: &dyn Fn(usize) -> bool| {
        let mut bytes = live.bytes.clone();
        // The first page is synced when the file is made.
        for page in (1..pages).filter(|page| missing(*page)) {
            let end = bytes.len().min((page + 1) * PAGE);
            bytes[page * PAGE..end].fill(0);
        }
        live.holds_all_but(&bytes, |number| {
            let first = (live.start(number) / PAGE).max(1);
            (first..=(live.ends[number] - 1) / PAGE).any(missing)
        });
    };
    for page in 1..pages {
        without(&|missing| missing == page);
    }
    for seed in 1..40_usize {
        // One page of 2 to 40 at places without a pattern.
        without(&|page| {
            page.wrapping_mul(2_654_435_761 + 2 * seed) >> 7 & 0xffff < 0xffff / (seed + 1)
        });
    }
}

#[test]
fn an_append_that_lacks_its_first_page_is_dropped_whole() {
    let mut sizes = vec![400; 50];
    sizes.push(200_000);
    let live = live(&sizes);
    let start = live.start(50);
    let mut torn = live.bytes.clone();
    torn[start..start.next_multiple_of(4 << 10)].fill(0);
    let found = live.salvage(&torn);
    assert!(found.appends == live.plain[..50]);
    assert_eq!((found.whole, found.damage), (start, Damage::Inside));
    // Three of its blocks are intact. They are not an append.
    assert!(found.later.is_empty());
    assert!(live.recover(&torn).is_err());
}

/// The numbers alone are right here: an append begins where the one before it
/// has not ended.
#[test]
fn an_append_that_never_ended_is_not_passed_over() {
    let key = ok(Key::generate());
    let mut appender = ok(Appender::new(&key, LABEL));
    let mut bytes = appender.header();
    let long = ok(appender.block(&content(2 * BLOCK)));
    bytes.extend_from_slice(&long[..HEAD + BLOCK + TAG]);
    appender.next = 1;
    bytes.extend(ok(appender.block(b"after")));
    let found = ok(Appender::salvage(&key, LABEL, &bytes));
    assert!(found.appends.is_empty());
    assert_eq!((found.whole, found.damage), (HEADER, Damage::Inside));
    assert_eq!(found.later.len(), 1);
    assert_eq!(
        (found.later[0].number, &found.later[0].plain[..]),
        (1, &b"after"[..])
    );
}

#[test]
fn a_damaged_file_goes_on_with_all_that_is_left_of_it() {
    let live = live(&[30, 41, 3 * BLOCK, 50, 60]);
    let mut damaged = live.bytes.clone();
    damaged[live.start(2) + BLOCK] ^= 1;
    let mut found = live.salvage(&damaged);
    assert_eq!(found.later.len(), 2);
    damaged.truncate(found.whole);
    for later in &found.later {
        damaged.extend(ok(found.appender.block(&later.plain)));
    }
    let (plain, _, whole) = ok(live.recover(&damaged));
    assert_eq!(whole, damaged.len());
    let [a, b, _, c, d] = &live.plain[..] else {
        panic!("five appends");
    };
    assert!(plain.iter().eq([a, b, c, d]));
}

/// What the format cannot tell. The recorder has to declare a gap after every
/// restart because of this, not only when there is damage.
#[test]
fn whole_appends_missing_at_the_end_do_not_show() {
    let live = live(&[30, 41, 50]);
    let found = live.salvage(&live.bytes[..live.ends[1]]);
    assert_eq!((found.appends.len(), found.damage), (2, Damage::None));
    assert_eq!(found.whole, live.ends[1]);
}

#[test]
fn a_file_that_a_crash_left_longer_than_its_content_is_cut_back() {
    let live = live(&[30, 41]);
    let mut longer = live.bytes.clone();
    longer.extend_from_slice(&[0; 5_000]);
    assert_eq!(ok(live.recover(&longer)).2, live.bytes.len());
    // The start of a block was stored, the page after it was not.
    let mut torn = live.bytes.clone();
    torn[live.ends[0] + 20..].fill(0);
    assert_eq!(ok(live.recover(&torn)).2, live.ends[0]);
}

#[test]
fn recording_continues_after_the_last_whole_append() {
    let live = live(&[30, 41, 3 * BLOCK]);
    let torn = &live.bytes[..live.bytes.len() - 9];
    let (_, mut appender, whole) = ok(live.recover(torn));
    let mut bytes = torn[..whole].to_vec();
    assert_eq!(appender.header(), bytes[..HEADER]);
    let again = ok(appender.block(&live.plain[2]));
    // The number of the torn block is used again; its key stream is not.
    assert_ne!(again[HEAD..HEAD + 64], live.bytes[whole + HEAD..][..64]);
    bytes.extend(again);
    bytes.extend(ok(appender.block(b"after")));
    let (plain, _, whole) = ok(live.recover(&bytes));
    assert_eq!((plain.len(), whole), (4, bytes.len()));
    assert_eq!(plain[3], b"after");
    // Continuing without the cut leaves damage in the middle, which is told.
    let mut uncut = torn.to_vec();
    let (_, mut appender, _) = ok(live.recover(torn));
    uncut.extend(ok(appender.block(b"one")));
    uncut.extend(ok(appender.block(b"two")));
    uncut.extend(ok(appender.block(b"three")));
    assert!(live.recover(&uncut).is_err());
    let found = live.salvage(&uncut);
    assert!(found.appends == live.plain[..2]);
    let later: Vec<(u64, &[u8])> = found
        .later
        .iter()
        .map(|later| (later.number, &later.plain[..]))
        .collect();
    assert_eq!(later, [(2, &b"one"[..]), (3, b"two"), (4, b"three")]);
}

#[test]
fn blocks_that_moved_or_are_missing_are_an_error() {
    let live = live(&[30, 30, 30]);
    let start = [HEADER, live.ends[0], live.ends[1]];
    let block = |number: usize| &live.bytes[start[number]..live.ends[number]];
    let header = &live.bytes[..HEADER];
    let ok_order = [header, block(0), block(1), block(2)].concat();
    assert_eq!(ok(live.recover(&ok_order)).0.len(), 3);
    for wrong in [
        [header, block(1), block(0), block(2)].concat(),
        [header, block(0), block(2)].concat(),
        [header, block(0), block(0), block(1)].concat(),
        [header, block(1)].concat(),
    ] {
        assert!(live.recover(&wrong).is_err());
        assert_eq!(live.salvage(&wrong).damage, Damage::Inside);
    }
    let numbers = |bytes: &[u8]| {
        let found = live.salvage(bytes);
        let later: Vec<u64> = found.later.iter().map(|later| later.number).collect();
        (found.appends.len(), later)
    };
    // One that is missing, and one that is there twice.
    assert_eq!(
        numbers(&[header, block(0), block(2)].concat()),
        (1, vec![2])
    );
    let twice = [header, block(0), block(0), block(1), block(2)].concat();
    assert_eq!(numbers(&twice), (1, vec![1, 2]));
}

#[test]
fn an_append_that_lacks_a_block_is_never_put_together() {
    let live = live(&[10, 3 * BLOCK, 20]);
    let block = |number: usize| {
        let start = live.start(1) + number * (HEAD + BLOCK + TAG);
        &live.bytes[start..start + HEAD + BLOCK + TAG]
    };
    let (before, after) = (&live.bytes[..live.start(1)], &live.bytes[live.start(2)..]);
    for left in [
        vec![block(1), block(2)],
        vec![block(0), block(2)],
        vec![block(0), block(1)],
        vec![block(0), block(0), block(2)],
        vec![block(2)],
    ] {
        let bytes = [before, &left.concat(), after].concat();
        live.holds_all_but(&bytes, |number| number == 1);
    }
}

#[test]
fn a_block_of_another_file_is_an_error() {
    let live = live(&[30, 30, 30]);
    let mut other = ok(Appender::new(&live.key, LABEL));
    let mut mixed = live.bytes.clone();
    let foreign = ok(other.block(&live.plain[0]));
    mixed[HEADER..live.ends[0]].copy_from_slice(&foreign);
    assert!(live.recover(&mixed).is_err());
}

#[test]
fn another_key_label_or_kind_is_an_error_and_not_an_empty_file() {
    let live = live(&[30]);
    assert!(Appender::recover(&live.key, "t/other", &live.bytes).is_err());
    assert!(Appender::recover(&ok(Key::generate()), LABEL, &live.bytes).is_err());
    assert!(super::super::Opened::open(&live.key, LABEL, &live.bytes).is_err());
    let file = ok(super::super::seal(&live.key, LABEL, b"text"));
    assert!(live.recover(&file).is_err());
}
