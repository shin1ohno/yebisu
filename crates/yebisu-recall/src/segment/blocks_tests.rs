use super::*;

/// A block header: size, kind and the last flag.
fn block(kind: u32, size: u32, last: bool, content: &[u8]) -> Vec<u8> {
    let mut out = (size << 3 | kind << 1 | u32::from(last)).to_le_bytes()[..3].to_vec();
    out.extend_from_slice(content);
    out
}

fn compressed(content: &[u8]) -> Vec<u8> {
    block(2, content.len() as u32, true, content)
}

fn unpacked(bytes: &[u8]) -> Result<usize> {
    Blocks::default().measure(bytes).map(|block| block.unpacked)
}

#[test]
fn stored_blocks_and_runs_say_their_size() {
    let stored = Blocks::default().measure(&block(0, 5, false, b"12345"));
    assert!(matches!(
        stored,
        Ok(Block {
            unpacked: 5,
            last: false
        })
    ));
    assert!(matches!(
        unpacked(&block(1, 131_072, true, b"x")),
        Ok(131_072)
    ));
    assert!(matches!(
        unpacked(&block(1, 131_073, true, b"x")),
        Err(Error::TooLarge { .. })
    ));
    assert!(unpacked(&block(3, 1, true, b"x")).is_err());
}

#[test]
fn literals_alone() {
    // Raw, 5-bit size; a run of 4,000 with a 12-bit size; no sequences.
    assert!(matches!(
        unpacked(&compressed(&[3 << 3, 1, 2, 3, 0])),
        Ok(3)
    ));
    let run = [
        (4_000_u32 << 4 | 1 << 2 | 1) as u8,
        (4_000 >> 4) as u8,
        7,
        0,
    ];
    assert!(matches!(unpacked(&compressed(&run)), Ok(4_000)));
}

#[test]
fn matches_add_to_the_literals_of_a_block() {
    // One literal, two sequences from one-symbol tables: match code 43 is 131
    // bytes and 7 more bits, here 1 and 2.
    let bits = (1_u16 << 14 | 1 << 7 | 2).to_le_bytes();
    let mut content = vec![1 << 3, b'x', 2, 0b01_01_01_00, 0, 0, 43];
    content.extend_from_slice(&bits);
    assert!(matches!(unpacked(&compressed(&content)), Ok(n) if n == 1 + 131 + 1 + 131 + 2));
    // The same with a bit too few for the second one.
    let at = content.len() - 2;
    content[at..].copy_from_slice(&(1_u16 << 13 | 1).to_le_bytes());
    assert!(matches!(
        unpacked(&compressed(&content)),
        Err(Error::Truncated(_))
    ));
}

/// Bits as a table description has them: the first one lowest.
fn described(fields: &[(u32, u32)]) -> Vec<u8> {
    let (mut bits, mut len) = (0_u64, 0);
    for (value, count) in fields {
        bits |= u64::from(*value) << len;
        len += count;
    }
    bits.to_le_bytes()[..len.div_ceil(8) as usize].to_vec()
}

#[test]
fn a_table_is_as_large_as_the_format_allows_and_no_larger() {
    // Each table gives all of its states to its first code: the share, written
    // with one bit more than the accuracy, is all ones.
    let block = |accuracies: [u32; 3]| {
        let mut content = vec![1 << 3, b'x', 1, 0b10_10_10_00];
        for accuracy in accuracies {
            content.extend(described(&[
                (accuracy - 5, 4),
                ((2 << accuracy) - 1, accuracy + 1),
            ]));
        }
        // The three first states, then the end mark. The first match code is
        // three bytes.
        let states: u32 = accuracies.iter().sum();
        content.extend_from_slice(&(1_u64 << states).to_le_bytes()[..=states as usize / 8]);
        compressed(&content)
    };
    assert!(matches!(unpacked(&block([9, 8, 9])), Ok(4)));
    for wrong in [[10, 8, 9], [9, 9, 9], [9, 8, 10]] {
        assert!(
            matches!(unpacked(&block(wrong)), Err(Error::Invalid(_))),
            "{wrong:?}"
        );
    }
}

#[test]
fn a_table_cannot_be_repeated_before_there_is_one() {
    let content = [1 << 3, b'x', 1, 0b11_11_11_00, 0x01];
    assert!(matches!(
        unpacked(&compressed(&content)),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn the_codes_are_those_of_the_format() {
    assert_eq!(MATCH_LENGTHS[31], (34, 0));
    assert_eq!(MATCH_LENGTHS[32], (35, 1));
    assert_eq!(MATCH_LENGTHS[42], (99, 5));
    assert_eq!(MATCH_LENGTHS[43], (131, 7));
    assert_eq!(MATCH_LENGTHS[52], (65_539, 16));
    for kind in [&LITERALS, &OFFSETS, &MATCHES] {
        let states: u16 = kind
            .predefined
            .iter()
            .map(|share| share.unsigned_abs())
            .sum();
        assert_eq!(states, 1 << kind.accuracy);
        assert!(kind.predefined.len() <= kind.symbols);
    }
}
