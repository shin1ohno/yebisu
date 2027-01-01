use super::*;

fn passed(pieces: &[&[u8]]) -> Position {
    let mut trace = Trace::default();
    for piece in pieces {
        trace.pass(piece);
    }
    trace.position()
}

#[test]
fn a_position_does_not_depend_on_the_pieces() {
    let bytes: Vec<u8> = (0..3_000_000_u32).map(|n| ((n * 31) >> 7) as u8).collect();
    let whole = passed(&[&bytes]);
    assert_eq!(whole.offset, 3_000_000);
    assert_eq!(whole.blocks.len(), 2);
    for size in [1, 7, 8, 1023, 1024, 1025, 65_537, 1 << 20] {
        let pieces: Vec<&[u8]> = bytes.chunks(size).collect();
        assert!(passed(&pieces) == whole, "{size}");
    }
}

#[test]
fn every_changed_byte_shows() {
    let bytes = vec![b'x'; 1_500_001];
    let whole = passed(&[&bytes]);
    for at in [
        0,
        5000,
        700_000,
        (1 << 20) - 1,
        1 << 20,
        1_400_000,
        1_500_000,
    ] {
        let mut changed = bytes.clone();
        changed[at] = b'y';
        let other = passed(&[&changed]);
        assert_ne!(other, whole, "{at}");
        // Its ends alone would not have told.
        let in_middle = (1024..1_500_001 - 1024).contains(&at);
        assert_eq!(
            (&other.head, &other.tail) == (&whole.head, &whole.tail),
            in_middle
        );
    }
    // Two words that change places.
    let mut swapped = bytes;
    swapped[8000..8016].copy_from_slice(b"aaaaaaaabbbbbbbb");
    let first = passed(&[&swapped]);
    swapped[8000..8016].copy_from_slice(b"bbbbbbbbaaaaaaaa");
    assert_ne!(passed(&[&swapped]), first);
}

#[test]
fn a_trace_goes_on_from_a_position() {
    let bytes: Vec<u8> = (0..1_200_003_u32).map(|n| (n >> 3) as u8).collect();
    let whole = passed(&[&bytes]);
    for at in [1, 9, 1000, 5001, 1 << 20, 1_100_001] {
        let (before, after) = bytes.split_at(at);
        let position = passed(&[before]);
        let head = before[..at.min(PROOF)].to_vec();
        let tail = before[at.saturating_sub(PROOF)..].to_vec();
        let block = &before[position.block() as usize..];
        let mut trace = Trace::from(&position, head, tail, block);
        assert!(trace.is_at(&position));
        trace.pass(after);
        assert!(trace.is_at(&whole), "{at}");
    }
}

#[test]
fn a_stored_position_does_not_say_what_was_read() {
    // One word is all there is, and the sum of one word can be undone.
    for text in ["hunter22", "hunter2\n", "secret"] {
        let stored = serde_json::to_string(&passed(&[text.as_bytes()]));
        let stored = stored.unwrap_or_else(|error| panic!("{error}"));
        let mut sum = Sum::default();
        sum.add(text.as_bytes());
        for raw in [sum.state, sum.word] {
            assert!(raw == 0 || !stored.contains(&raw.to_string()), "{stored}");
        }
    }
}
