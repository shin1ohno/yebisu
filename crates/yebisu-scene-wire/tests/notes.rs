//! `NOTES` told by the ones before: the client always has what the host sent,
//! and what a terminal at work changes is a few bytes.

mod support;

use support::{
    Outcome, Pair, announce,
    generate::{self, Random, edit},
    raw::{Bytes, NOTES, bytes, keyframe, message},
    receive,
};
use yebisu_scene_wire::{
    Area, FrameDecoder, Kinds, Notes, Region, Scene, TextLine, Viewport,
    limits::{MAX_LINE_BYTES, MAX_LINES, MAX_REGIONS},
};

const WIDTH: u16 = 2388;
const HEIGHT: u16 = 1492;
const ROW: u16 = 37;

fn area(x: u16, y: u16, w: u16, h: u16) -> Area {
    Area { x, y, w, h }
}

fn region(area: Area, kinds: Kinds) -> Region {
    Region { area, kinds }
}

fn line(row: usize, text: String) -> TextLine {
    let y = 200 + row as u16 * ROW;
    let area = area(540, y, 15 * text.chars().count() as u16, ROW);
    TextLine { area, text }
}

/// The n-th line of an output, as different from the others as real ones are.
fn output(n: usize) -> String {
    let mut random = Random(n as u64 + 1);
    let word = |random: &mut Random| {
        let letters = (0..3 + random.below(6)).map(|_| b'a' + random.below(26) as u8);
        String::from_utf8_lossy(&letters.collect::<Vec<_>>()).into_owned()
    };
    let words: Vec<_> = (0..8).map(|_| word(&mut random)).collect();
    words.join(" ")
}

/// Buttons all around and a terminal that shows 30 lines from `first` on.
fn terminal(first: usize) -> Notes {
    let around = (0..120).map(|n| region(area(n * 9, n * 12, 80, 40), Kinds::CLICK));
    let rows = (0..30).map(|row| line(row, output(first + row)));
    Notes {
        regions: around.collect(),
        lines: (0..40)
            .map(|n| TextLine {
                area: area(20, n * 30, 200, 30),
                text: format!("name {n}"),
            })
            .chain(rows)
            .collect(),
        caret: Some(area(900, 1300, 2, ROW)),
        accepts_text: true,
    }
}

fn scene(random: &mut Random) -> Outcome<Scene> {
    let mut scene = generate::stage(random, 400, 300)?;
    (scene.width, scene.height) = (WIDTH, HEIGHT);
    Ok(scene)
}

/// Sends the notes with a picture that also changed; how many bytes they took,
/// 0 if neither is new.
fn sent(pair: &mut Pair, random: &mut Random, scene: &mut Scene, notes: &Notes) -> Outcome<usize> {
    edit(random, scene);
    let Some((encoded, frame)) = pair.show(scene, notes)? else {
        return Ok(0);
    };
    assert_eq!(*frame.notes, *notes);
    Ok(encoded.notes_bytes)
}

#[test]
fn a_terminal_at_work_sends_only_what_is_new() -> Outcome {
    let mut random = Random(3);
    let mut scene = scene(&mut random)?;
    let mut pair = Pair::for_scene(&scene)?;
    let mut notes = terminal(0);
    let whole = sent(&mut pair, &mut random, &mut scene, &notes)?;
    // A word at the end of the last line.
    notes.lines.pop();
    notes.lines.push(line(29, format!("{} word", output(29))));
    let word = sent(&mut pair, &mut random, &mut scene, &notes)?;
    // One more line: all others move up.
    let scrolled = sent(&mut pair, &mut random, &mut scene, &terminal(1))?;
    // The same place with other text.
    let other = sent(&mut pair, &mut random, &mut scene, &terminal(500))?;
    println!("whole {whole}, a word {word}, one line on {scrolled}, another screen {other} bytes");
    for few in [word, scrolled] {
        assert!((1..200).contains(&few) && few * 10 < whole, "{few} bytes");
    }
    assert!(other < whole);
    Ok(())
}

/// Changes one list as windows do: entries come, go, move alone or together.
fn change<T: Clone>(random: &mut Random, list: &mut Vec<T>, place: impl Fn(&mut T) -> &mut Area) {
    for _ in 0..random.below(4) {
        let at = random.below(list.len() + 1);
        match random.below(5) {
            0 => list.truncate(at),
            1 => {
                let more: Vec<T> = list.iter().take(9).cloned().collect();
                list.splice(at..at, more);
            }
            2 if at < list.len() => drop(list.remove(at)),
            3 => list.iter_mut().skip(at).for_each(|entry| {
                let area = place(entry);
                area.y = area.y.saturating_sub(ROW);
            }),
            _ => {
                if let Some(entry) = list.get_mut(at) {
                    place(entry).w ^= 1;
                }
            }
        }
    }
}

#[test]
fn the_client_has_what_the_host_sent_after_any_change() -> Outcome {
    let mut random = Random(17);
    let mut scene = scene(&mut random)?;
    let mut pair = Pair::for_scene(&scene)?;
    let mut notes = terminal(0);
    let mut epoch = 1;
    for round in 0..600 {
        sent(&mut pair, &mut random, &mut scene, &notes)?;
        change(&mut random, &mut notes.regions, |region| &mut region.area);
        change(&mut random, &mut notes.lines, |line| &mut line.area);
        if notes.lines.is_empty() || round % 97 == 0 {
            notes = terminal(round);
        }
        if round % 5 == 0 {
            // Alone, for the picture that is there.
            notes.caret = Some(area(round as u16, 0, 0, ROW));
            let alone = pair.encoder.encode(&scene, &notes)?.ok_or("nothing new")?;
            let frame = receive(&mut pair.decoder, &alone.bytes)?.ok_or("no notes")?;
            assert_eq!((alone.frame, &*frame.notes), (None, &notes));
        }
        if round % 50 == 0 {
            // A new epoch knows no notes before.
            epoch = pair.decoder.begin(pair.decoder.viewport())?;
            let viewport = pair.encoder.viewport();
            pair.encoder.restart(epoch, viewport)?;
        }
    }
    assert!(epoch > 10);
    Ok(())
}

/// A client that has one region, the line `ab` and the picture 1 of window 1.
fn client() -> Outcome<FrameDecoder> {
    let viewport = Viewport {
        width: 100,
        height: 80,
        scale: 2.0,
    };
    let mut decoder = FrameDecoder::new(viewport)?;
    announce(&mut decoder, 1, true)?;
    receive(&mut decoder, &keyframe(1, 0, bytes()))?;
    let notes = bytes().u32(1).u32(1).u8(0);
    let notes = notes.u16(1).area([1, 2, 3, 4]).u16(1);
    let notes = notes.u16(1).area([5, 6, 7, 8]).u16(2).put(b"ab");
    receive(&mut decoder, &message(NOTES, notes))?;
    Ok(decoder)
}

const FLAG: u8 = 4;
const LITERAL: u16 = u16::MAX;

fn changes() -> Bytes {
    bytes().u32(1).u32(1).u8(FLAG)
}

fn copy(body: Bytes, count: u16, from: u16, by: [i16; 2]) -> Bytes {
    body.u16(count).u16(from).i16(by[0]).i16(by[1])
}

fn refuses(body: Bytes, reason: &str) -> Outcome {
    let mut decoder = client()?;
    match receive(&mut decoder, &message(NOTES, body)) {
        Err(error) if error.to_string().contains(reason) => {}
        other => return Err(format!("expected {reason:?}, got {other:?}").into()),
    }
    // What it had is still there.
    let same = copy(copy(changes().u16(1), 1, 0, [0, 0]).u16(1), 1, 0, [0, 0]);
    let frame = receive(&mut decoder, &message(NOTES, same))?.ok_or("no notes")?;
    assert_eq!(
        (frame.notes.regions.len(), &*frame.notes.lines[0].text),
        (1, "ab")
    );
    Ok(())
}

#[test]
fn changes_are_checked_like_everything_else() -> Outcome {
    // Both lists moved, a line of its own behind.
    let body = copy(changes().u16(1), 1, 0, [2, -2]);
    let body = copy(body.u16(2), 1, 0, [-5, 0]).u16(1).u16(LITERAL);
    let body = body.area([0, 0, 1, 1]).u16(1).put(b"c");
    let frame = receive(&mut client()?, &message(NOTES, body))?.ok_or("no notes")?;
    assert_eq!(frame.notes.regions[0].area, area(3, 0, 3, 4));
    let texts: Vec<_> = frame.notes.lines.iter().map(|line| &*line.text).collect();
    assert_eq!(
        (texts, frame.notes.lines[0].area),
        (vec!["ab", "c"], area(0, 6, 7, 8))
    );

    let none = || changes().u16(0);
    refuses(
        copy(changes().u16(1), 1, 1, [0, 0]).u16(0),
        "notes before 2",
    )?;
    refuses(
        copy(changes().u16(1), 2, 0, [0, 0]).u16(0),
        "notes before 2",
    )?;
    refuses(
        copy(none().u16(1), 2, u16::MAX - 1, [0, 0]),
        "notes before 65536",
    )?;
    refuses(copy(changes().u16(1), 1, 0, [-2, 0]).u16(0), "moved notes")?;
    refuses(
        copy(changes().u16(1), 1, 0, [97, 0]).u16(0),
        "rectangle in the window",
    )?;
    refuses(none().u16(1).u16(1).u16(LITERAL), "ends early")?;
    refuses(none(), "ends early")?;
    refuses(none().u16(0).u8(0), "after the end")?;
    let many = |body: Bytes, count: usize| {
        let body = body.u16(count as u16);
        body.times(count, |body, _| copy(body, 1, 0, [0, 0]))
    };
    refuses(many(changes(), MAX_REGIONS + 1).u16(0), "regions")?;
    refuses(many(none(), MAX_LINES + 1), "text lines")?;
    // Nothing to refer to: another window, and one whose epoch just began.
    let other = bytes().u32(2).u32(1).u8(FLAG).u16(0).u16(0);
    refuses(other, "notes before 2")?;
    Ok(())
}

/// A few bytes must not become many megabytes on the iPad.
#[test]
fn copies_of_long_lines_end_at_the_size_of_a_message() -> Outcome {
    let mut decoder = client()?;
    let start = |flags: u8| bytes().u32(1).u32(1).u8(flags).u16(0);
    let long = start(0).u16(1).area([0; 4]).u16(MAX_LINE_BYTES as u16);
    let long = long.put(&[b'a'; MAX_LINE_BYTES]);
    receive(&mut decoder, &message(NOTES, long))?;
    let copies = |count: usize| {
        let body = start(FLAG).u16(count as u16);
        message(NOTES, body.times(count, |body, _| copy(body, 1, 0, [0, 0])))
    };
    let most = (1 << 20) / (MAX_LINE_BYTES + 10);
    let error = receive(&mut decoder, &copies(most + 1)).err();
    let error = error.ok_or("it was taken")?.to_string();
    assert!(error.contains("copied notes"), "{error}");
    receive(&mut decoder, &copies(most))?.ok_or("no notes")?;
    Ok(())
}
