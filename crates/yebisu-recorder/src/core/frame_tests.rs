use super::*;

/// Hands out its bytes `step` at a time, as a busy socket does.
struct Drip<'a>(&'a [u8], usize);

impl Read for Drip<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let step = self.1.min(self.0.len()).min(into.len());
        let (now, later) = self.0.split_at(step);
        into[..step].copy_from_slice(now);
        self.0 = later;
        Ok(step)
    }
}

fn encoded(channel: u32, kind: u8, payload: &[u8]) -> Vec<u8> {
    encode(channel, kind, payload).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn a_line_and_then_frames_survive_any_way_the_socket_cuts_them() {
    let big = vec![b'x'; 600_000];
    let mut wire = b"{\"hello\":1}\n".to_vec();
    wire.extend(encoded(7, DATA, b"one"));
    wire.extend(encoded(9, CLOSE, b""));
    wire.extend(encoded(7, DATA, &big));
    wire.extend(encoded(0, DATA, b"end"));
    for step in [1, 5, 9, 4096, 300_000, usize::MAX] {
        let (mut from, mut split) = (Drip(&wire, step), Splitter::default());
        let mut line = None;
        let mut frames = Vec::new();
        while split.fill(&mut from).unwrap_or_else(|e| panic!("{e}")) > 0 {
            if line.is_none() {
                line = split.line(100).unwrap_or_else(|e| panic!("{e}"));
            }
            while line.is_some()
                && let Some(frame) = split.frame().unwrap_or_else(|e| panic!("{e}"))
            {
                frames.push((frame.channel, frame.kind, frame.payload.to_vec()));
            }
        }
        assert_eq!(line.as_deref(), Some(&b"{\"hello\":1}"[..]));
        let short: Vec<_> = frames.iter().map(|(c, k, p)| (*c, *k, p.len())).collect();
        assert_eq!(
            short,
            [
                (7, DATA, 3),
                (9, CLOSE, 0),
                (7, DATA, 600_000),
                (0, DATA, 3)
            ],
            "step {step}"
        );
        assert!(frames[2].2 == big);
    }
}

#[test]
fn a_length_no_core_sends_is_refused_before_anything_is_allocated() {
    let mut wire = 1_u32.to_le_bytes().to_vec();
    wire.push(DATA);
    wire.extend(u32::MAX.to_le_bytes());
    let mut split = Splitter::default();
    split.fill(&mut &wire[..]).unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(split.frame(), Err(Error::Protocol(_))));
    split.fill(&mut &wire[..]).unwrap_or_else(|e| panic!("{e}"));
    assert!(split.buffer.len() <= 2 * READ);
    assert!(encode(1, DATA, &vec![0; MAX_PAYLOAD + 1]).is_err());
}

#[test]
fn a_line_without_an_end_is_refused_at_its_limit() {
    let mut split = Splitter::default();
    split
        .fill(&mut &[b'x'; 50][..])
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(split.line(50), Ok(None)));
    assert!(split.line(49).is_err());
}
