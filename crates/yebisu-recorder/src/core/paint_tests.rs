use super::*;

const STATUS: &[u8] = b"\x1b]7501;state=working\x1b\\";

fn paint(body: &[u8]) -> Vec<u8> {
    [PREFIX, body, TRAILER, b"l"].concat()
}

/// The pieces of `stream`, cut into chunks of `step`, neighbours joined.
fn pieces(detector: &mut Detector, stream: &[u8], step: usize) -> Vec<Piece> {
    let mut found = Vec::new();
    for chunk in stream.chunks(step) {
        detector.feed(chunk, &mut found);
    }
    joined(found)
}

fn joined(found: Vec<Piece>) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    for piece in found {
        match (out.last_mut(), piece) {
            (Some(Piece::Output(before)), Piece::Output(now)) => before.extend(now),
            (_, piece) => out.push(piece),
        }
    }
    out
}

fn output(bytes: &[u8]) -> Piece {
    Piece::Output(bytes.to_vec())
}

#[test]
fn paints_are_found_wherever_the_stream_is_cut() {
    let (first, second) = (paint(b"screen one"), paint(b"screen two"));
    let stream = [
        &first,
        STATUS,
        b"\x1b[!pmine\x1b[!p\x1b[?2026h and \x1b",
        &second,
        b"rest",
    ]
    .concat();
    let expected = [
        Piece::Paint(first.clone()),
        output(&[STATUS, b"\x1b[!pmine\x1b[!p\x1b[?2026h and \x1b"].concat()),
        Piece::Paint(second),
        output(b"rest"),
    ];
    for step in (1..200).chain([stream.len()]) {
        assert_eq!(
            pieces(&mut Detector::opening(), &stream, step),
            expected,
            "step {step}"
        );
    }
}

#[test]
fn a_newer_core_cancels_before_it_paints() {
    let stream = [&[CANCEL][..], &paint(b"x"), b"y"].concat();
    for step in [1, 7, 500] {
        let found = pieces(&mut Detector::opening(), &stream, step);
        assert_eq!(found, [Piece::Paint(paint(b"x")), output(b"y")]);
    }
}

#[test]
fn a_stream_that_starts_without_a_paint_says_so() {
    let mut detector = Detector::opening();
    let found = pieces(&mut detector, b"\x1b[!pprogram", 3);
    assert_eq!(found[0], Piece::Unpainted);
}

#[test]
fn the_prefix_of_another_cores_terminal_stays_output() {
    let mut detector = Detector::opening();
    let mut found = pieces(&mut detector, &paint(b""), 64);
    let nested = [PREFIX, &b"nested screen without a trailer"[..]].concat();
    detector.feed(&nested, &mut found);
    assert_eq!(found.len(), 1, "held back until it is clear");
    assert!(detector.holds());
    detector.settle(&mut found);
    assert!(!detector.holds());
    assert_eq!(found[1], output(&nested));
    // Our own core's paint afterwards is still seen.
    detector.feed(&paint(b"ours"), &mut found);
    assert_eq!(found[2], Piece::Paint(paint(b"ours")));
}

#[test]
fn a_real_paint_behind_a_nested_prefix_is_cut_free() {
    let mut detector = Detector::opening();
    let mut found = Vec::new();
    detector.feed(&paint(b""), &mut found);
    found.clear();
    let nested = [PREFIX, &b"nested"[..]].concat();
    let stream = [nested.clone(), paint(b"ours")].concat();
    detector.feed(&stream, &mut found);
    assert_eq!(found, [output(&nested), Piece::Paint(paint(b"ours"))]);
}

#[test]
fn a_trailer_that_comes_too_late_is_reported() {
    for cut in [PREFIX.len(), PREFIX.len() + 4, PREFIX.len() + 11] {
        let mut detector = Detector::opening();
        let mut found = Vec::new();
        detector.feed(&paint(b""), &mut found);
        let slow = paint(b"slow");
        detector.feed(&slow[..cut], &mut found);
        detector.settle(&mut found);
        for byte in &slow[cut..] {
            detector.feed(&[*byte], &mut found);
        }
        assert_eq!(found.last(), Some(&Piece::LatePaint), "cut at {cut}");
    }
}

#[test]
fn a_prefix_given_out_in_doubt_is_still_recognised() {
    let mut detector = Detector::opening();
    let mut found = Vec::new();
    detector.feed(&paint(b""), &mut found);
    let slow = paint(b"slow");
    detector.feed(&slow[..50], &mut found);
    detector.settle(&mut found);
    assert_eq!(found[1], output(&slow[..50]));
    detector.feed(&slow[50..100], &mut found);
    detector.feed(&slow[100..], &mut found);
    assert_eq!(found[2..], [Piece::Paint(slow)]);
}

#[test]
fn an_endless_paint_is_given_back() {
    let mut detector = Detector::opening();
    let mut found = Vec::new();
    detector.feed(&paint(b""), &mut found);
    detector.feed(PREFIX, &mut found);
    for _ in 0..5 {
        detector.feed(&vec![b'x'; 1 << 20], &mut found);
    }
    let held = found[1..]
        .iter()
        .map(|piece| match piece {
            Piece::Output(bytes) => bytes.len(),
            other => panic!("{other:?}"),
        })
        .sum::<usize>();
    assert_eq!(held, PREFIX.len() + (5 << 20));
}

fn drawing() -> Vec<u8> {
    let history = b"\x1b[0m\x1b[38;5;1mrow 0\x1b[0m\r\n\r\n\x1b[0m\x1b[1m\x1b[38;5;2mro\x1b[0mw 2 \x1b[0m\x1b[4mlong\r\nrow 3\x1b[0m";
    [
        &PREFIX[..],
        history,
        b"\r\n\n\n\n\x1b[H\x1b[2J\x1b[3gscreen\r\n\r\nend",
        TRAILER,
        b"l",
    ]
    .concat()
}

#[test]
fn a_drawing_gives_its_history_row_by_row() {
    let bytes = drawing();
    let drawing = Drawing::read(&bytes);
    let rows: Vec<_> = (0..drawing.history()).map(|row| drawing.row(row)).collect();
    assert_eq!(rows, ["row0", "", "row2long", "row3"]);
    assert_eq!(drawing.without(0), bytes);
}

#[test]
fn a_cut_drawing_keeps_the_colours_of_its_first_row() {
    let bytes = drawing();
    let drawing = Drawing::read(&bytes);
    let cut = drawing.without(3);
    let expected = [&PREFIX[..], b"\x1b[0m\x1b[4mrow 3\x1b[0m\r\n\n\n\n"].concat();
    assert!(
        cut.starts_with(&expected),
        "{:?}",
        String::from_utf8_lossy(&cut)
    );
    assert_eq!(Drawing::read(&cut).history(), 1);
    let screen = drawing.without(4);
    let expected = [&PREFIX[..], b"\x1b[0m\x1b[H\x1b[2J\x1b[3gscreen"].concat();
    assert!(screen.starts_with(&expected));
    assert_eq!(Drawing::read(&screen).history(), 0);
}

#[test]
fn a_drawing_of_a_screen_alone_has_no_history() {
    let bytes = paint(b"\x1b[H one\r\n\r\ntwo");
    let drawing = Drawing::read(&bytes);
    assert_eq!(drawing.history(), 0);
    assert_eq!(drawing.without(0), bytes);
    assert_eq!(Drawing::read(b"").history(), 0);
}
