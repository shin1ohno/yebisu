//! Every bound of docs/remote-scene.md refuses what is one step beyond it, and
//! takes what is just inside. Messages are built by hand.

mod support;

use support::{
    Outcome, announce, open,
    raw::{
        ACK, Bytes, CONTROL, DROP, FRAME, NOTES, PATH, RESYNC, TILE, bytes, envelope, fill, head,
        head_of, keyframe, message, one_mask, op, path, path_head, tile,
    },
};
use yebisu_scene_wire::{Error, FrameDecoder, Update, Viewport, limits::*};

const VIEWPORT: Viewport = Viewport {
    width: 100,
    height: 80,
    scale: 2.0,
};

/// A client of 100 by 80 at scale 2 with window 1.
fn client() -> Outcome<FrameDecoder> {
    let mut decoder = FrameDecoder::new(VIEWPORT)?;
    announce(&mut decoder, 1, true)?;
    Ok(decoder)
}

/// Applies one message.
fn apply(decoder: &mut FrameDecoder, bytes: &[u8]) -> Result<Update, Error> {
    let mut stream = bytes;
    let message = yebisu_scene_wire::read_message(&mut stream)?.ok_or(Error::Truncated)?;
    decoder.apply(&message)
}

fn refused(decoder: &mut FrameDecoder, bytes: &[u8]) -> Outcome<String> {
    match apply(decoder, bytes) {
        Ok(update) => Err(format!("accepted: {update:?}").into()),
        Err(error) => Ok(error.to_string()),
    }
}

/// `bytes` is refused for a reason that contains `reason`.
fn refuses(decoder: &mut FrameDecoder, bytes: &[u8], reason: &str) -> Outcome {
    let got = refused(decoder, bytes)?;
    if got.contains(reason) {
        return Ok(());
    }
    Err(format!("expected {reason:?}, got {got:?}").into())
}

/// Coverage tile 1 of 4 by 5, picture 2 of 4 by 5, path 1.
fn stocked() -> Outcome<FrameDecoder> {
    let mut decoder = client()?;
    apply(&mut decoder, &tile(1, 0, 4, 5))?;
    apply(&mut decoder, &tile(2, 1, 4, 5))?;
    apply(&mut decoder, &message(PATH, path(1, 3)))?;
    Ok(decoder)
}

/// One operation, refused.
fn refuses_op(bad: Bytes, reason: &str) -> Outcome {
    refuses(&mut stocked()?, &keyframe(1, 1, bad), reason)
}

/// One operation, taken.
fn takes_op(good: Bytes) -> Outcome {
    apply(&mut stocked()?, &keyframe(1, 1, good))?;
    Ok(())
}

#[test]
fn envelopes() -> Outcome {
    let mut decoder = client()?;
    let read = |mut stream: &[u8]| yebisu_scene_wire::read_message(&mut stream);
    // Fatal: nothing after it can be found or understood.
    let too_long = u32::try_from(MAX_TILE_MESSAGE + HEADER_BYTES + 1)?;
    for length in [0, 7, too_long, u32::MAX] {
        let stream = bytes().u32(length).put(&[1; 64]).0;
        let error = read(&stream).err().ok_or("length")?;
        assert!(matches!(error, Error::Length(_)) && error.is_fatal());
    }
    let error = read(&envelope(2, ACK, 0, 1, &[0; 4])).err();
    assert!(error.is_some_and(|error| matches!(error, Error::Version(2)) && error.is_fatal()));
    // Not fatal: the next message is found.
    let bounds = [
        (PATH, MAX_PATH_MESSAGE),
        (DROP, MAX_DROP_MESSAGE),
        (FRAME, MAX_FRAME_MESSAGE),
        (NOTES, MAX_NOTES_MESSAGE),
        (CONTROL, MAX_CONTROL_MESSAGE),
        (ACK, MAX_SMALL_MESSAGE),
        (RESYNC, MAX_SMALL_MESSAGE),
    ];
    let next = message(ACK, bytes().u32(7));
    for (kind, max) in bounds {
        assert!(read(&envelope(1, kind, 0, 1, &vec![0; max]))?.is_some());
        let mut stream = envelope(1, kind, 0, 1, &vec![0; max + 1]);
        stream.extend(&next);
        let mut stream = stream.as_slice();
        let error = yebisu_scene_wire::read_message(&mut stream).err();
        let error = error.ok_or("too long")?;
        assert!(matches!(error, Error::Limit { .. }) && !error.is_fatal());
        let after = yebisu_scene_wire::read_message(&mut stream)?.ok_or("next")?;
        assert_eq!(after.body, 7_u32.to_le_bytes());
    }
    refuses(&mut decoder, &envelope(1, 9, 0, 1, &[]), "message type 9")?;
    refuses(&mut decoder, &envelope(1, ACK, 2, 1, &[]), "envelope flags")?;
    refuses(&mut decoder, &envelope(1, ACK, 0, 1, &[0; 4]), "other way")?;
    refuses(&mut decoder, &envelope(1, RESYNC, 0, 1, &[1]), "other way")?;
    refuses(&mut decoder, &envelope(1, TILE, 0, 2, &[]), "epoch 2")?;
    Ok(())
}

#[test]
fn deflated_bodies() -> Outcome {
    let mut decoder = client()?;
    let deflated =
        |claimed: u32, data: &[u8]| envelope(1, NOTES, 1, 1, &bytes().u32(claimed).put(data).0);
    let body = bytes().u32(1).u32(1).u8(0).u16(0).u16(0).0;
    let data = miniz_oxide::deflate::compress_to_vec(&body, 6);
    let length = u32::try_from(body.len())?;
    assert_eq!(apply(&mut decoder, &deflated(length, &data))?, Update::None);
    let max = u32::try_from(MAX_NOTES_MESSAGE)?;
    refuses(
        &mut decoder,
        &deflated(max + 1, &[0; 4000]),
        "inflated bytes",
    )?;
    // A claim that deflate cannot reach is refused before memory is taken.
    refuses(&mut decoder, &deflated(max, &[0; 100]), "damaged")?;
    refuses(&mut decoder, &deflated(length - 1, &data), "damaged")?;
    refuses(&mut decoder, &deflated(length + 1, &data), "damaged")?;
    let longer = [data.as_slice(), &[0]].concat();
    refuses(&mut decoder, &deflated(length, &longer), "damaged")?;
    refuses(
        &mut decoder,
        &deflated(length, &data[..data.len() - 2]),
        "damaged",
    )?;
    refuses(&mut decoder, &envelope(1, NOTES, 1, 1, &[1, 0]), "damaged")?;
    // A bomb: a megabyte of zeros, claimed honestly, stops at the limit.
    let bomb = miniz_oxide::deflate::compress_to_vec(&vec![0; MAX_NOTES_MESSAGE + 1], 9);
    refuses(&mut decoder, &deflated(max + 1, &bomb), "inflated bytes")?;
    refuses(&mut decoder, &deflated(max, &bomb), "damaged")?;
    Ok(())
}

#[test]
fn tiles() -> Outcome {
    let mut decoder = client()?;
    refuses(&mut decoder, &tile(1, 0, 0, 5), "tile side")?;
    refuses(&mut decoder, &tile(1, 0, 5, 0), "tile side")?;
    refuses(&mut decoder, &tile(1, 0, MAX_TILE_SIDE + 1, 1), "tile side")?;
    refuses(&mut decoder, &tile(1, 0, 2049, 2048), "tile pixels")?;
    refuses(&mut decoder, &tile(1, 2, 5, 5), "tile format 2")?;
    let short = bytes().u32(1).u8(0).u16(4).u16(4).put(&[0; 15]);
    refuses(&mut decoder, &message(TILE, short), "ends early")?;
    refuses(&mut decoder, &message(TILE, bytes()), "ends early")?;
    apply(&mut decoder, &tile(5, 0, MAX_TILE_SIDE, 1))?;
    // Ids ascend, so none is ever used twice.
    refuses(&mut decoder, &tile(5, 0, 1, 1), "tile 5 does not follow 5")?;
    refuses(&mut decoder, &tile(4, 0, 1, 1), "tile 4 does not follow 5")?;
    let one = |body: Bytes, id: usize| body.u32(id as u32).u8(0).u16(1).u16(1).u8(0);
    let twice = one(one(bytes(), 9), 9);
    refuses(&mut decoder, &message(TILE, twice), "does not follow")?;

    let mut decoder = client()?;
    let all = bytes().times(MAX_TILES, |body, at| one(body, at + 1));
    let above = one(all.clone(), MAX_TILES + 1);
    refuses(&mut decoder, &message(TILE, above), "tiles: 32769")?;
    apply(&mut decoder, &message(TILE, all))?;
    refuses(&mut decoder, &tile(40_000, 0, 1, 1), "tiles: 32769")?;
    Ok(())
}

#[test]
fn tile_memory() -> Outcome {
    let mut decoder = client()?;
    let most = MAX_TILE_BYTES / (MAX_TILE_PIXELS * 4);
    for id in 0..most {
        apply(&mut decoder, &tile(id as u32 + 1, 1, 2048, 2048))?;
    }
    refuses(&mut decoder, &tile(99, 0, 1, 1), "tile bytes")?;
    apply(&mut decoder, &message(DROP, bytes().u16(1).u32(1).u16(0)))?;
    apply(&mut decoder, &tile(99, 0, 1, 1))?;
    Ok(())
}

#[test]
fn paths() -> Outcome {
    let mut decoder = client()?;
    let segments = MAX_PATH_SEGMENTS as u16;
    refuses(
        &mut decoder,
        &message(PATH, path(1, segments + 1)),
        "path segments",
    )?;
    // The same number spread over two contours.
    let contour = |body: Bytes, count: u16| {
        let body = body.f32(0.0).f32(0.0).u16(count);
        body.times(count.into(), |body, _| body.u8(0).f32(1.0).f32(1.0))
    };
    let two = contour(contour(path_head(1).u16(2), segments), 1);
    refuses(&mut decoder, &message(PATH, two), "path segments")?;
    let contours = MAX_PATH_CONTOURS as u16 + 1;
    let many = path_head(1).u16(contours);
    let many = many.times(contours.into(), |body, _| body.f32(0.0).f32(0.0).u16(0));
    refuses(&mut decoder, &message(PATH, many), "path contours")?;
    for value in [MAX_PATH_COORDINATE * 1.01, f32::NAN, f32::INFINITY] {
        let start = path_head(1).u16(1).f32(value).f32(0.0).u16(0);
        refuses(&mut decoder, &message(PATH, start), "path coordinate")?;
        let line = path_head(1).u16(1).f32(0.0).f32(0.0).u16(1);
        let line = line.u8(0).f32(0.0).f32(value);
        refuses(&mut decoder, &message(PATH, line), "path coordinate")?;
        let curve = path_head(1).u16(1).f32(0.0).f32(0.0).u16(1);
        let curve = curve.u8(1).f32(value).f32(0.0).f32(0.0).f32(0.0);
        refuses(&mut decoder, &message(PATH, curve), "path coordinate")?;
        let bounds = bytes().u32(1).u8(0).f32(value).f32(0.0).f32(1.0).f32(1.0);
        refuses(
            &mut decoder,
            &message(PATH, bounds.u16(0)),
            "path coordinate",
        )?;
    }
    let bounds = bytes().u32(1).u8(0).f32(0.0).f32(0.0).f32(-1.0).f32(1.0);
    refuses(&mut decoder, &message(PATH, bounds.u16(0)), "path size")?;
    let rule = bytes().u32(1).u8(2).put(&[0; 18]);
    refuses(&mut decoder, &message(PATH, rule), "fill rule 2")?;
    let segment = path_head(1).u16(1).f32(0.0).f32(0.0).u16(1).u8(2);
    refuses(&mut decoder, &message(PATH, segment), "path segment 2")?;

    let entries = |count: usize, segments: u16| {
        let body = bytes().times(count, |body, at| body.put(&path(at as u32 + 1, segments).0));
        message(PATH, body)
    };
    refuses(&mut decoder, &entries(MAX_PATHS + 1, 0), "paths: 1025")?;
    apply(&mut decoder, &entries(MAX_PATHS, 0))?;
    refuses(&mut decoder, &message(PATH, path(5000, 0)), "paths: 1025")?;
    refuses(&mut decoder, &message(PATH, path(7, 0)), "does not follow")?;

    let mut decoder = client()?;
    apply(
        &mut decoder,
        &entries(MAX_LIVE_PATH_SEGMENTS / MAX_PATH_SEGMENTS, segments),
    )?;
    refuses(
        &mut decoder,
        &message(PATH, path(900, 1)),
        "living path segments",
    )?;
    Ok(())
}

#[test]
fn dropped_ids() -> Outcome {
    let mut decoder = stocked()?;
    let drop = |tiles: &[u32], paths: &[u32]| {
        let put = |body: Bytes, ids: &[u32]| {
            let body = body.u16(ids.len() as u16);
            ids.iter().fold(body, |body, id| body.u32(*id))
        };
        message(DROP, put(put(bytes(), tiles), paths))
    };
    refuses(&mut decoder, &drop(&[3], &[]), "unknown tile 3")?;
    refuses(&mut decoder, &drop(&[], &[3]), "unknown path 3")?;
    refuses(&mut decoder, &drop(&[1, 1], &[]), "does not follow")?;
    refuses(&mut decoder, &drop(&[2, 1], &[]), "does not follow")?;
    refuses(
        &mut decoder,
        &message(DROP, bytes().u16(0).u16(0).u8(0)),
        "1 bytes after",
    )?;
    let many = bytes().u16(MAX_TILES as u16 + 1);
    refuses(&mut decoder, &message(DROP, many), "dropped tiles")?;
    let many = bytes().u16(0).u16(MAX_PATHS as u16 + 1);
    refuses(&mut decoder, &message(DROP, many), "dropped paths")?;
    // Still on screen.
    let mask = op(6, 0).u32(1).i16(0).i16(0).u32(u32::MAX);
    apply(&mut decoder, &keyframe(1, 1, mask))?;
    refuses(&mut decoder, &drop(&[1], &[]), "still on screen")?;
    apply(&mut decoder, &drop(&[2], &[1]))?;
    apply(&mut decoder, &keyframe(2, 0, bytes()))?;
    apply(&mut decoder, &drop(&[1], &[]))?;
    // Frame 1 used the tile, so it can be no base any more.
    let gone = one_mask(head(3, 1)).u16(0);
    refuses(&mut decoder, &message(FRAME, gone), "unknown base frame 1")?;
    Ok(())
}

#[test]
fn frame_heads() -> Outcome {
    let mut decoder = client()?;
    let frame = |head: Bytes| message(FRAME, one_mask(head).u16(0));
    refuses(
        &mut decoder,
        &frame(head_of(2, 1, 0, 100, 80, 2.0)),
        "unknown window 2",
    )?;
    refuses(
        &mut decoder,
        &frame(head(0, 0)),
        "frame 0 does not follow 0",
    )?;
    refuses(&mut decoder, &frame(head(1, 9)), "unknown base frame 9")?;
    for (width, height, scale, reason) in [
        (0, 80, 2.0, "window size"),
        (100, MAX_WINDOW_SIDE + 1, 2.0, "window size"),
        (100, 80, MIN_SCALE / 2.0, "scale"),
        (100, 80, MAX_SCALE * 1.01, "scale"),
        (100, 80, f32::NAN, "scale"),
        // Fine by itself, but not what this client asked for.
        (101, 80, 2.0, "another size"),
        (100, 80, 1.0, "another size"),
    ] {
        refuses(
            &mut decoder,
            &frame(head_of(1, 1, 0, width, height, scale)),
            reason,
        )?;
    }
    // Only the main window has to fill the client.
    open(&mut decoder, 2)?;
    apply(&mut decoder, &frame(head_of(2, 1, 0, 100, 81, 2.0)))?;
    refuses(
        &mut decoder,
        &frame(head_of(2, 2, 0, 100, 81, 1.0)),
        "another size",
    )?;
    // A base of another size.
    refuses(
        &mut decoder,
        &frame(head_of(2, 2, 1, 100, 80, 2.0)),
        "base frame 1",
    )?;
    // A base of another window.
    refuses(&mut decoder, &frame(head(2, 1)), "base frame 1")?;
    refuses(
        &mut decoder,
        &frame(head(1, 0)),
        "frame 1 does not follow 1",
    )?;
    // Only the last lists of a window are kept.
    let last = 2 + KEPT_LISTS as u32;
    for id in 2..=last {
        apply(&mut decoder, &frame(head(id, 0)))?;
    }
    let next = |base: u32| frame(head(last + 1, base));
    refuses(&mut decoder, &next(2), "base frame 2")?;
    apply(&mut decoder, &next(3))?;
    Ok(())
}

#[test]
fn heavy_lists_do_not_pile_up() -> Outcome {
    let mut decoder = client()?;
    let long = |id: u32| {
        let ops = bytes().times(MAX_OPERATIONS, |body, _| body.put(&fill().0));
        keyframe(id, MAX_OPERATIONS as u32, ops)
    };
    for id in 1..=3 {
        apply(&mut decoder, &long(id))?;
    }
    // Two of them are as much as is kept.
    let next = |base: u32| message(FRAME, one_mask(head(4, base)).u16(0));
    refuses(&mut decoder, &next(1), "base frame 1")?;
    apply(&mut decoder, &next(2))?;
    Ok(())
}

#[test]
fn windows() -> Outcome {
    let mut decoder = client()?;
    for win in 2..=MAX_WINDOWS as u32 {
        open(&mut decoder, win)?;
    }
    assert!(open(&mut decoder, 99).is_err());
    let closed = message(CONTROL, bytes().put(br#"{"t":"closed","win":1}"#));
    apply(&mut decoder, &closed)?;
    refuses(&mut decoder, &keyframe(1, 0, bytes()), "unknown window 1")?;
    open(&mut decoder, 99)?;
    Ok(())
}

#[test]
fn lists() -> Outcome {
    let mut decoder = client()?;
    let segments = MAX_SEGMENTS as u16;
    let empty = |count: u16| {
        let body = one_mask(head(1, 0)).u16(count);
        message(FRAME, body.times(count.into(), |body, _| body.u8(1).u32(0)))
    };
    refuses(&mut decoder, &empty(segments + 1), "segments: 4097")?;
    apply(&mut client()?, &empty(segments))?;
    let masks = |count: u16| {
        let body = head(1, 0).u16(count).u16(1).u16(0).u16(count);
        let body = body.times(count.into(), |body, _| body.area([0, 0, 1, 1]));
        message(FRAME, body.u16(0))
    };
    refuses(&mut decoder, &masks(MAX_MASKS as u16 + 1), "masks: 4097")?;
    apply(&mut client()?, &masks(MAX_MASKS as u16))?;
    let run = |first: u16, count: u16, area: [u16; 4]| {
        let body = head(1, 0).u16(2).u16(1).u16(first).u16(count).area(area);
        message(FRAME, body.area([0; 4]).u16(0))
    };
    refuses(&mut decoder, &run(1, 2, [0; 4]), "mask run")?;
    refuses(&mut decoder, &run(u16::MAX, 2, [0; 4]), "mask run")?;
    refuses(
        &mut decoder,
        &run(0, 2, [1, 0, 100, 1]),
        "rectangle in the window",
    )?;
    refuses(
        &mut decoder,
        &run(0, 2, [0, 80, 0, 1]),
        "rectangle in the window",
    )?;
    refuses(
        &mut decoder,
        &run(0, 2, [0, 0, u16::MAX, 1]),
        "rectangle in the window",
    )?;
    let tag = one_mask(head(1, 0)).u16(1).u8(2);
    refuses(&mut decoder, &message(FRAME, tag), "segment 2")?;
    let more = one_mask(head(1, 0)).u16(0).u8(0);
    refuses(&mut decoder, &message(FRAME, more), "1 bytes after")?;

    let all = bytes().times(MAX_OPERATIONS, |body, _| body.put(&fill().0));
    let count = MAX_OPERATIONS as u32;
    let above = all.clone().put(&fill().0);
    refuses(
        &mut decoder,
        &keyframe(1, count + 1, above),
        "operations: 65537",
    )?;
    refuses(&mut decoder, &keyframe(1, u32::MAX, fill()), "operations")?;
    refuses(&mut decoder, &keyframe(1, 2, fill()), "ends early")?;
    apply(&mut decoder, &keyframe(1, count, all))?;
    // One more through copies.
    let copy = |body: Bytes, from: u32, count: u32| body.u8(0).u32(from).u32(count).i16(0).i16(0);
    let twice = copy(copy(one_mask(head(2, 1)).u16(2), 0, count), 0, 1);
    refuses(&mut decoder, &message(FRAME, twice), "operations: 65537")?;
    let beyond = copy(one_mask(head(2, 1)).u16(1), 1, count);
    refuses(&mut decoder, &message(FRAME, beyond), "copy")?;
    let beyond = copy(one_mask(head(2, 1)).u16(1), u32::MAX, 1);
    refuses(&mut decoder, &message(FRAME, beyond), "copy")?;
    let alone = copy(one_mask(head(2, 0)).u16(1), 0, 1);
    refuses(&mut decoder, &message(FRAME, alone), "base frame")?;
    // A copy whose mask is not in the table any more.
    let short = copy(head(2, 1).u16(0).u16(0).u16(1), 0, 1);
    refuses(&mut decoder, &message(FRAME, short), "unknown mask 0")?;
    apply(
        &mut decoder,
        &message(FRAME, copy(one_mask(head(2, 1)).u16(1), 1, 9)),
    )?;
    Ok(())
}

#[test]
fn rectangles() -> Outcome {
    let edge = MAX_COORDINATE;
    let wide = |x: i32, y: i32, w: u32, h: u32| op(1, 0x40).i32(x).i32(y).u32(w).u32(h).u32(1);
    takes_op(wide(-edge, -edge, 2 * edge as u32, 2 * edge as u32))?;
    for bad in [
        wide(-edge - 1, 0, 1, 1),
        wide(0, -edge - 1, 1, 1),
        wide(edge, 0, 1, 1),
        wide(0, 1, 1, edge as u32),
        wide(i32::MAX, 0, u32::MAX, 1),
        wide(i32::MIN, 0, 1, 1),
    ] {
        refuses_op(bad, "rectangle")?;
    }
    // The other kinds check the same way.
    let hole = op(8, 0x40).i32(edge).i32(0).u32(1).u32(1).u32(1).u32(1);
    refuses_op(hole, "rectangle")?;
    let quad = op(2, 0x40)
        .i32(edge)
        .i32(0)
        .u32(1)
        .u32(1)
        .u8(0)
        .put(&[0; 24]);
    refuses_op(quad, "rectangle")?;
    let shadow = op(3, 0x40).i32(edge).i32(0).u32(1).u32(1).put(&[0; 14]);
    refuses_op(shadow, "rectangle")?;
    let inset = op(3, 0x41).put(&[0; 30]).i32(edge).i32(0).u32(1).u32(1);
    refuses_op(inset.put(&[0; 8]), "rectangle")?;
    let line = op(5, 0x40).i32(edge).i32(0).u32(1).u16(1).u32(1);
    refuses_op(line, "rectangle")?;
    let place = op(4, 0x40).u32(1).i32(0).i32(edge + 1).u8(0).u32(1);
    refuses_op(place, "rectangle")?;
    let mask = op(6, 0x41).u32(1).i32(edge).i32(0).u32(1).u32(1).u32(1);
    refuses_op(mask, "rectangle")?;
    let image = op(7, 0x40).u32(2).i32(edge).i32(0).u32(1).u32(1).u8(255);
    refuses_op(image, "rectangle")?;
    // A copy may not leave the range either.
    let mut decoder = client()?;
    apply(&mut decoder, &keyframe(1, 1, wide(edge - 1, 0, 1, 1)))?;
    let copy = |dx: i16| {
        let body = one_mask(head(2, 1)).u16(1).u8(0).u32(0).u32(1);
        message(FRAME, body.i16(dx).i16(0))
    };
    refuses(&mut decoder, &copy(1), "copy")?;
    apply(&mut decoder, &copy(-1))?;
    Ok(())
}

#[test]
fn operations() -> Outcome {
    refuses_op(op(0, 0), "operation 0")?;
    refuses_op(op(9, 0), "operation 9")?;
    for (kind, flags) in [
        (1, 1),
        (2, 2),
        (3, 2),
        (4, 1),
        (5, 2),
        (6, 4),
        (7, 8),
        (8, 1),
    ] {
        refuses_op(op(kind, flags), "operation flags")?;
    }
    let other_mask = bytes().u8(1).u8(0).u16(1).put(&[0; 12]);
    refuses_op(other_mask, "unknown mask 1")?;

    let shadow = |sigma: u16| op(3, 0).put(&[0; 16]).u16(sigma).u32(1);
    takes_op(shadow(MAX_SIGMA as u16 * 16))?;
    refuses_op(shadow(MAX_SIGMA as u16 * 16 + 1), "shadow sigma")?;

    let line = |thickness: u16| op(5, 0).i16(0).i16(0).u16(9).u16(thickness).u32(1);
    takes_op(line(MAX_THICKNESS))?;
    refuses_op(line(0), "line thickness")?;
    refuses_op(line(MAX_THICKNESS + 1), "line thickness")?;

    let quad = |background: Bytes| {
        let body = op(2, 0).put(&[0; 8]).put(&background.0);
        body.put(&[0; 20])
    };
    let linear = |space: u8, angle: f32, from: f32, to: f32| {
        let body = bytes().u8(1).u8(space).f32(angle);
        quad(body.u32(1).f32(from).u32(2).f32(to))
    };
    takes_op(linear(1, -MAX_ANGLE, -MAX_STOP, MAX_STOP))?;
    refuses_op(linear(2, 0.0, 0.0, 1.0), "gradient space")?;
    for angle in [MAX_ANGLE * 1.01, f32::NAN, f32::NEG_INFINITY] {
        refuses_op(linear(0, angle, 0.0, 1.0), "gradient angle")?;
    }
    for stop in [MAX_STOP * 1.01, f32::NAN] {
        refuses_op(linear(0, 0.0, stop, 1.0), "gradient stop")?;
        refuses_op(linear(0, 0.0, 0.0, stop), "gradient stop")?;
    }
    // Painters divide by the distance.
    refuses_op(linear(0, 0.0, 0.5, 0.5), "gradient stop")?;

    let slash = |width: f32, interval: f32| quad(bytes().u8(2).u32(1).f32(width).f32(interval));
    takes_op(slash(0.0, MIN_PATTERN))?;
    refuses_op(slash(-1.0, 9.0), "stripe width")?;
    refuses_op(slash(9.0, -1.0), "stripe interval")?;
    refuses_op(slash(f32::NAN, 9.0), "stripe width")?;
    refuses_op(slash(0.4, 0.5), "stripe period")?;
    refuses_op(slash(MAX_PATTERN, 1.0), "stripe period")?;
    let checker = |cell: f32| quad(bytes().u8(3).u32(1).f32(cell));
    takes_op(checker(MAX_PATTERN))?;
    for cell in [0.0, MIN_PATTERN * 0.99, MAX_PATTERN * 1.01, f32::NAN] {
        refuses_op(checker(cell), "checker cell")?;
    }
    refuses_op(quad(bytes().u8(4)), "background 4")?;
    Ok(())
}

#[test]
fn ids_in_operations() -> Outcome {
    let mask = |flags: u8, tile: u32| op(6, flags).u32(tile).i16(0).i16(0).u32(1);
    let image = |flags: u8, tile: u32| {
        let body = op(7, flags).u32(tile);
        body.i16(0).i16(0).u16(9).u16(9).u8(255)
    };
    takes_op(mask(0, 1))?;
    refuses_op(mask(0, 3), "unknown tile 3")?;
    refuses_op(mask(1, 3).u16(1).u16(1), "unknown tile 3")?;
    // A picture is no mask and a mask is no picture.
    refuses_op(mask(0, 2), "tile format")?;
    refuses_op(image(0, 1), "tile format")?;
    refuses_op(image(0, 3), "unknown tile 3")?;
    let place = |path: u32| op(4, 0).u32(path).i16(0).i16(0).u8(0).u32(1);
    takes_op(place(1))?;
    refuses_op(place(2), "unknown path 2")?;

    takes_op(image(2, 2).area([1, 1, 3, 4]))?;
    refuses_op(image(2, 2).area([1, 1, 4, 4]), "rectangle in the window")?;
    refuses_op(image(2, 2).area([1, 1, 3, 5]), "rectangle in the window")?;
    refuses_op(image(2, 2).area([1, 1, 0, 1]), "image source")?;

    let matrix = |values: [f32; 6]| {
        let body = mask(2, 1);
        values.into_iter().fold(body, |body, value| body.f32(value))
    };
    takes_op(matrix([MAX_MATRIX, 0.0, 0.0, 1.0, 5.0, -MAX_TRANSLATION]))?;
    refuses_op(
        matrix([MAX_MATRIX * 1.01, 0.0, 0.0, 1.0, 0.0, 0.0]),
        "matrix",
    )?;
    refuses_op(
        matrix([1.0, 0.0, 0.0, 1.0, MAX_TRANSLATION * 1.01, 0.0]),
        "matrix",
    )?;
    refuses_op(matrix([1.0, f32::NAN, 0.0, 1.0, 0.0, 0.0]), "matrix")?;
    refuses_op(matrix([1.0, 0.0, 0.0, 1.0, 0.0, f32::INFINITY]), "matrix")?;
    refuses_op(matrix([1.0, 1.0, 1.0, 1.0, 0.0, 0.0]), "matrix")?;
    Ok(())
}

#[test]
fn shadow_work() -> Outcome {
    // Each covers the whole window.
    let shadow = op(3, 0).i16(0).i16(0).u16(100).u16(80).put(&[0; 8]);
    let shadow = shadow.u16(16).u32(0xff00_0000);
    let shadows = |count: u32| {
        let ops = bytes().times(count as usize, |body, _| body.put(&shadow.0));
        keyframe(1, count, ops)
    };
    let most = MAX_SHADOW_WINDOWS as u32;
    let mut decoder = client()?;
    refuses(&mut decoder, &shadows(most + 1), "shadow pixels")?;
    apply(&mut decoder, &shadows(most))?;
    // Copies count as well.
    let body = one_mask(head(2, 1)).u16(2);
    let copy = |body: Bytes, count: u32| body.u8(0).u32(0).u32(count).i16(0).i16(0);
    let more = copy(copy(body, most), 1);
    refuses(&mut decoder, &message(FRAME, more), "shadow pixels")?;
    Ok(())
}

/// `count` times the same operation at once, then as copies of one.
fn bears(one: &Bytes, most: usize, reason: &str) -> Outcome {
    let times = |count: usize| {
        let ops = bytes().times(count, |body, _| body.put(&one.0));
        keyframe(1, count as u32, ops)
    };
    let mut decoder = stocked()?;
    refuses(&mut decoder, &times(most + 1), reason)?;
    apply(&mut decoder, &times(most))?;
    let copy = |body: Bytes, count: usize| body.u8(0).u32(0).u32(count as u32).i16(0).i16(0);
    let more = copy(copy(one_mask(head(2, 1)).u16(2), most), 1);
    refuses(&mut decoder, &message(FRAME, more), reason)
}

#[test]
fn painting_over_and_over() -> Outcome {
    let most = MAX_PAINTED_WINDOWS as usize;
    let reason = "painted pixels";
    let full = op(1, 0).i16(0).i16(0).u16(100).u16(80).u32(0x8000_00ff);
    bears(&full, most, reason)?;
    // Half the window, twice as often.
    let half = op(1, 0).i16(0).i16(0).u16(50).u16(80).u32(0x8000_00ff);
    bears(&half, 2 * most, reason)?;
    // Tile 1 of one pixel, made as large as the window by its matrix.
    let matrix = [64.0, 0.0, 0.0, 64.0, 0.0, 0.0];
    let mask = op(6, 2).u32(1).i16(0).i16(0).u32(0xff00_0000);
    let turned = matrix.into_iter().fold(mask, Bytes::f32);
    bears(&turned, most, reason)?;
    // An outline that says it is small and is not.
    let wide = path_head(7).u16(1).f32(-9.0).f32(-9.0).u16(2);
    let wide = wide.u8(0).f32(300.0).f32(0.0).u8(0).f32(0.0).f32(300.0);
    let mut decoder = stocked()?;
    apply(&mut decoder, &message(PATH, wide))?;
    let ops = bytes().times(most + 1, |body, _| body.put(&outline(7).0));
    let frame = keyframe(1, most as u32 + 1, ops);
    refuses(&mut decoder, &frame, reason)
}

/// A path in one color at the top left.
fn outline(id: u32) -> Bytes {
    op(4, 0).u32(id).i16(0).i16(0).u8(0).u32(0xffff_ffff)
}

#[test]
fn one_outline_many_times() -> Outcome {
    let segments = MAX_PATH_SEGMENTS as u16;
    let mut decoder = stocked()?;
    apply(&mut decoder, &message(PATH, path(7, segments)))?;
    let most = MAX_PAINTED_SEGMENTS as usize / MAX_PATH_SEGMENTS;
    let times = |count: usize| {
        let ops = bytes().times(count, |body, _| body.put(&outline(7).0));
        keyframe(1, count as u32, ops)
    };
    refuses(&mut decoder, &times(most + 1), "painted path segments")?;
    apply(&mut decoder, &times(most))?;
    Ok(())
}

#[test]
fn one_mask_in_many_colors() -> Outcome {
    let mask = |color: usize| {
        let place = op(6, 1).u32(1).i16(0).i16(0);
        place.u32(0xff00_0000 | color as u32).u16(1).u16(1)
    };
    let most = MAX_TINTED_MASKS as usize;
    // Every color twice: what counts is how many there are.
    let colors = |count: usize| {
        let ops = bytes().times(2 * count, |body, at| body.put(&mask(at % count).0));
        keyframe(1, 2 * count as u32, ops)
    };
    let mut decoder = stocked()?;
    refuses(&mut decoder, &colors(most + 1), "tinted masks")?;
    apply(&mut decoder, &colors(most))?;
    Ok(())
}

#[test]
fn notes() -> Outcome {
    let mut decoder = client()?;
    apply(&mut decoder, &keyframe(1, 0, bytes()))?;
    let start = |win: u32, frame: u32, flags: u8| bytes().u32(win).u32(frame).u8(flags);
    let empty = |body: Bytes| message(NOTES, body.u16(0).u16(0));
    apply(&mut decoder, &empty(start(1, 1, 2)))?;
    refuses(&mut decoder, &empty(start(1, 1, 8)), "notes flags")?;
    refuses(&mut decoder, &empty(start(2, 1, 0)), "unknown window 2")?;
    refuses(&mut decoder, &empty(start(1, 0, 0)), "notes for frame 0")?;
    let caret = |area: [u16; 4]| empty(start(1, 1, 1).area(area));
    apply(&mut decoder, &caret([100, 0, 0, 80]))?;
    refuses(
        &mut decoder,
        &caret([101, 0, 0, 80]),
        "rectangle in the window",
    )?;

    let regions = |count: u16, area: [u16; 4]| {
        let body = start(1, 1, 0).u16(count);
        let body = body.times(count.into(), |body, _| body.area(area).u16(1));
        message(NOTES, body.u16(0))
    };
    apply(&mut decoder, &regions(MAX_REGIONS as u16, [0, 0, 100, 80]))?;
    refuses(
        &mut decoder,
        &regions(MAX_REGIONS as u16 + 1, [0; 4]),
        "regions",
    )?;
    refuses(
        &mut decoder,
        &regions(1, [0, 1, 100, 80]),
        "rectangle in the window",
    )?;

    let lines = |count: u16, area: [u16; 4], text: &[u8]| {
        let body = start(1, 1, 0).u16(0).u16(count);
        let line = |body: Bytes, _| body.area(area).u16(text.len() as u16).put(text);
        message(NOTES, body.times(count.into(), line))
    };
    apply(&mut decoder, &lines(MAX_LINES as u16, [0; 4], b""))?;
    refuses(
        &mut decoder,
        &lines(MAX_LINES as u16 + 1, [0; 4], b""),
        "text lines",
    )?;
    apply(&mut decoder, &lines(1, [0; 4], &[b'a'; MAX_LINE_BYTES]))?;
    let long = [b'a'; MAX_LINE_BYTES + 1];
    refuses(&mut decoder, &lines(1, [0; 4], &long), "text line bytes")?;
    refuses(&mut decoder, &lines(1, [0; 4], &[0xc3]), "UTF-8")?;
    refuses(
        &mut decoder,
        &lines(1, [99, 0, 2, 1], b"a"),
        "rectangle in the window",
    )?;
    refuses(
        &mut decoder,
        &message(NOTES, start(1, 1, 0).u16(0)),
        "ends early",
    )?;

    // Notes ahead of a frame belong to the very next one, and must fit it.
    apply(&mut decoder, &empty(start(1, 3, 0)))?;
    refuses(
        &mut decoder,
        &keyframe(2, 0, bytes()),
        "frame after its notes 2",
    )?;
    apply(&mut decoder, &empty(start(1, 3, 1).area([0, 0, 101, 1])))?;
    refuses(
        &mut decoder,
        &keyframe(3, 0, bytes()),
        "rectangle in the window",
    )?;
    apply(&mut decoder, &empty(start(1, 3, 1).area([0, 0, 9, 1])))?;
    let Update::Frame(frame) = apply(&mut decoder, &keyframe(3, 0, bytes()))? else {
        return Err("no frame".into());
    };
    assert!(frame.notes.caret.is_some());
    Ok(())
}

#[test]
fn a_refused_message_changes_nothing() -> Outcome {
    let mut decoder = stocked()?;
    // Good tiles, then a bad one, in one message.
    let entry = |body: Bytes, id: u32, side: u16| body.u32(id).u8(0).u16(side).u16(1).u8(0);
    let mixed = message(TILE, entry(entry(bytes(), 3, 1), 4, 0));
    refuses(&mut decoder, &mixed, "tile side")?;
    // Good operations, then a bad one.
    let ops = fill().put(&fill().0).put(&op(9, 0).0);
    refuses(&mut decoder, &keyframe(1, 3, ops), "operation 9")?;
    // The same ids are still free.
    apply(&mut decoder, &tile(3, 0, 1, 1))?;
    let Update::Frame(frame) = apply(&mut decoder, &keyframe(1, 1, fill()))? else {
        return Err("no frame".into());
    };
    assert_eq!((frame.id, frame.scene.ops.len()), (1, 1));
    Ok(())
}
