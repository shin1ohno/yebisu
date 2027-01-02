//! Broken bytes of real frames: never a panic, and a refused message leaves
//! the client able to go on as if it had not come.
//!
//! `YEBISU_SCENE_MUTATIONS` sets the number of broken copies per message.

mod support;

use support::{
    Outcome, Pair,
    generate::{self, Random, notes},
    messages, open,
    recorded::{APP, unpack},
};
use yebisu_scene_wire::{
    Area, ClientControl, ClientMessage, Error, FrameDecoder, HostControl, MessageType, RawMessage,
    Update, Viewport, read_message,
};

const DEFAULT_MUTATIONS: usize = 12;

fn mutations() -> usize {
    let wanted = std::env::var("YEBISU_SCENE_MUTATIONS").ok();
    wanted
        .and_then(|count| count.parse().ok())
        .unwrap_or(DEFAULT_MUTATIONS)
}

/// The bytes of whole messages: real frames, then a window with every kind of
/// operation, all in one epoch.
fn traffic() -> Outcome<(Viewport, Vec<Vec<u8>>)> {
    let recorded = unpack(APP)?;
    let (first, _) = recorded.first().ok_or("empty recording")?;
    let mut pair = Pair::for_scene(first)?;
    let viewport = pair.decoder.viewport();
    let mut streams = Vec::new();
    for (scene, notes) in recorded.iter().take(24) {
        if let Some((encoded, _)) = pair.show(scene, notes)? {
            streams.push(encoded.bytes);
        }
    }
    let mut random = Random(41);
    open(&mut pair.decoder, 2)?;
    let mut scene = generate::scene(&mut random, 160, 120, 80)?;
    scene.window = 2;
    for _ in 0..12 {
        let notes = notes(&mut random, Area::window(160, 120));
        if let Some((encoded, _)) = pair.show(&scene, &notes)? {
            streams.push(encoded.bytes);
        }
        generate::edit(&mut random, &mut scene);
    }
    let drop = support::raw::bytes().u16(0).u16(0);
    streams.push(support::raw::message(support::raw::DROP, drop));
    Ok((viewport, streams))
}

/// Changes a few bytes, or removes, repeats or adds some.
fn mutate(random: &mut Random, bytes: &mut Vec<u8>) {
    for _ in 0..1 + random.below(3) {
        let (len, at) = (bytes.len(), random.below(bytes.len()));
        let end = (at + 1 + random.below(24)).min(len);
        match random.below(8) {
            0 => bytes.truncate(at),
            1 => drop(bytes.drain(at..end)),
            2 => {
                let copy: Vec<u8> = bytes.get(at..end).unwrap_or_default().to_vec();
                let to = random.below(len + 1);
                bytes.splice(to..to, copy);
            }
            3 => {
                let value = [0, 1, 0x7f, 0x80, 0xff][random.below(5)];
                bytes
                    .iter_mut()
                    .skip(at)
                    .take(4)
                    .for_each(|byte| *byte = value);
            }
            4 => {
                // A float that is no number, or a large count.
                let value = [f32::NAN, f32::INFINITY, -1e30, 1e30][random.below(4)];
                let new = value.to_le_bytes();
                bytes
                    .iter_mut()
                    .skip(at)
                    .zip(new)
                    .for_each(|(byte, new)| *byte = new);
            }
            _ => {
                if let Some(byte) = bytes.get_mut(at) {
                    *byte ^= 1 << random.below(8);
                }
            }
        }
        if bytes.is_empty() {
            return;
        }
    }
}

#[derive(Default, Debug)]
struct Count {
    refused: usize,
    taken: usize,
}

/// A refused message must leave no trace: the true one still works.
fn try_on(decoder: &FrameDecoder, broken: &RawMessage, real: &RawMessage) -> Outcome<bool> {
    let mut probe = decoder.clone();
    let result = probe.apply(broken);
    if let Ok(update) = result {
        // Whatever is accepted can be used: walk through it.
        if let Update::Frame(frame) = update {
            frame.to_json(|_| false);
        }
        return Ok(true);
    }
    let mut untouched = decoder.clone();
    let (after, expected) = (probe.apply(real)?, untouched.apply(real)?);
    assert!(after == expected, "a refused message left a trace");
    Ok(false)
}

#[test]
fn mutated_frames_never_panic_and_leave_no_trace() -> Outcome {
    let (viewport, streams) = traffic()?;
    let mut decoder = FrameDecoder::new(viewport)?;
    open(&mut decoder, 1)?;
    open(&mut decoder, 2)?;
    let mut random = Random(43);
    let (mut bodies, mut envelopes) = (Count::default(), Count::default());
    for stream in &streams {
        let mut rest = stream.as_slice();
        while let Some(real) = {
            let before = rest;
            let message = read_message(&mut rest)?;
            let whole = before.get(..before.len() - rest.len()).unwrap_or_default();
            message.map(|message| (message, whole))
        } {
            let (real, whole) = real;
            for _ in 0..mutations() {
                // Inside the inflated body, where most of the checks are.
                let mut broken = real.clone();
                mutate(&mut random, &mut broken.body);
                let taken = try_on(&decoder, &broken, &real)?;
                *(if taken {
                    &mut bodies.taken
                } else {
                    &mut bodies.refused
                }) += 1;
                // On the envelope and the deflated bytes.
                let mut broken = whole.to_vec();
                mutate(&mut random, &mut broken);
                match read_message(&mut broken.as_slice()) {
                    Ok(Some(broken)) => {
                        let taken = try_on(&decoder, &broken, &real)?;
                        *(if taken {
                            &mut envelopes.taken
                        } else {
                            &mut envelopes.refused
                        }) += 1;
                    }
                    _ => envelopes.refused += 1,
                }
            }
            decoder.apply(&real)?;
        }
    }
    println!("bodies {bodies:?}, envelopes {envelopes:?}");
    assert!(bodies.refused > 500 && bodies.taken > 100);
    assert!(envelopes.refused > 500);
    Ok(())
}

#[test]
fn every_shorter_frame_is_refused() -> Outcome {
    let (viewport, streams) = traffic()?;
    let mut decoder = FrameDecoder::new(viewport)?;
    open(&mut decoder, 1)?;
    open(&mut decoder, 2)?;
    let mut tried = 0_usize;
    for stream in &streams {
        for real in messages(stream)? {
            // Every length of a small body, a sample of a large one.
            let step = 1 + real.body.len() / 300;
            for length in (0..real.body.len()).step_by(step) {
                let mut short = real.clone();
                short.body.truncate(length);
                // A `TILE` cut between two tiles is a whole message.
                let whole =
                    short.kind == MessageType::Tile && decoder.clone().apply(&short).is_ok();
                assert!(whole || decoder.clone().apply(&short).is_err());
                tried += 1;
            }
            decoder.apply(&real)?;
        }
        let step = 1 + stream.len() / 300;
        for length in (1..stream.len()).step_by(step) {
            let mut short = stream.get(..length).unwrap_or_default();
            // Whole messages, then the end of the stream or a cut one.
            loop {
                match read_message(&mut short) {
                    Ok(Some(_)) => {}
                    Ok(None) => break,
                    Err(error) => {
                        assert!(matches!(error, Error::Truncated), "{error}");
                        break;
                    }
                }
            }
            tried += 1;
        }
    }
    println!("{tried} cut messages");
    Ok(())
}

#[test]
fn noise_never_panics() -> Outcome {
    let viewport = Viewport {
        width: 100,
        height: 80,
        scale: 2.0,
    };
    let mut decoder = FrameDecoder::new(viewport)?;
    open(&mut decoder, 1)?;
    let mut random = Random(47);
    for _ in 0..20_000 {
        let length = random.below(200);
        let body: Vec<u8> = (0..length).map(|_| random.next() as u8).collect();
        let kind = [1, 2, 3, 4, 5, 16, 17, 18, 40][random.below(9)];
        let flags = u16::from(random.chance(3));
        let bytes = support::raw::envelope(1, kind, flags, 1, &body);
        if let Ok(Some(message)) = read_message(&mut bytes.as_slice()) {
            // Taken or refused, but never a panic; the host reads the same types.
            decoder.apply(&message).ok();
            ClientMessage::read(&message).ok();
        }
        read_message(&mut body.as_slice()).ok();
    }
    Ok(())
}

#[test]
fn mutated_control_messages_never_panic() -> Outcome {
    let client = ClientControl::Hello {
        version: "0.1.1".to_owned(),
        width: 2388,
        height: 1668,
        scale: 2.0,
        dark: true,
        locale: "ja-JP".to_owned(),
        reduce_motion: false,
    };
    let host = HostControl::Notify {
        tag: "t".to_owned(),
        title: "終わった".to_owned(),
        body: "done".to_owned(),
    };
    let from_client = messages(&ClientMessage::Control(client).to_bytes(1)?)?;
    let from_host = messages(&host.to_bytes(1)?)?;
    let viewport = Viewport {
        width: 100,
        height: 80,
        scale: 2.0,
    };
    let decoder = FrameDecoder::new(viewport)?;
    let mut random = Random(53);
    for real in from_client.iter().chain(&from_host) {
        for _ in 0..3000 {
            let mut broken = real.clone();
            mutate(&mut random, &mut broken.body);
            ClientMessage::read(&broken).ok();
            decoder.clone().apply(&broken).ok();
        }
    }
    Ok(())
}
