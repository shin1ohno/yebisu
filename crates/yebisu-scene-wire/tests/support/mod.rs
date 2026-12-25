//! Shared by the integration tests; each uses a part of it.
#![allow(dead_code)]

pub mod generate;
pub mod raster;
pub mod raw;
pub mod record;
pub mod recorded;

use yebisu_scene_wire::{
    Encoded, Frame, FrameDecoder, FrameEncoder, HostControl, Notes, RawMessage, Scene, Update,
    Viewport, read_message,
};

pub type Failure = Box<dyn std::error::Error>;
pub type Outcome<T = ()> = Result<T, Failure>;

/// Every message in `bytes`.
pub fn messages(mut bytes: &[u8]) -> Outcome<Vec<RawMessage>> {
    let mut messages = Vec::new();
    while let Some(message) = read_message(&mut bytes)? {
        messages.push(message);
    }
    Ok(messages)
}

/// A host and a client with nothing between them.
pub struct Pair {
    pub encoder: FrameEncoder,
    pub decoder: FrameDecoder,
}

impl Pair {
    pub fn new(viewport: Viewport) -> Outcome<Self> {
        let mut decoder = FrameDecoder::new(viewport)?;
        let encoder = FrameEncoder::new(decoder.epoch(), viewport)?;
        open(&mut decoder, 1)?;
        Ok(Self { encoder, decoder })
    }

    pub fn for_scene(scene: &Scene) -> Outcome<Self> {
        let mut pair = Self::new(Viewport {
            width: scene.width,
            height: scene.height,
            scale: scene.scale,
        })?;
        open(&mut pair.decoder, scene.window)?;
        Ok(pair)
    }

    /// Sends a scene; the frame the client then has, without acknowledging.
    pub fn send(
        &mut self,
        scene: &Scene,
        notes: &Notes,
    ) -> Outcome<Option<(Encoded, Option<Frame>)>> {
        let Some(encoded) = self.encoder.encode(scene, notes)? else {
            return Ok(None);
        };
        let frame = receive(&mut self.decoder, &encoded.bytes)?;
        Ok(Some((encoded, frame)))
    }

    /// Sends and acknowledges.
    pub fn show(&mut self, scene: &Scene, notes: &Notes) -> Outcome<Option<(Encoded, Frame)>> {
        let Some((encoded, frame)) = self.send(scene, notes)? else {
            return Ok(None);
        };
        let frame = frame.ok_or("no frame came out")?;
        self.encoder.acknowledge(self.decoder.epoch(), frame.id)?;
        Ok(Some((encoded, frame)))
    }
}

/// Announces a window that may have any size.
pub fn open(decoder: &mut FrameDecoder, win: u32) -> Outcome {
    announce(decoder, win, false)
}

pub fn announce(decoder: &mut FrameDecoder, win: u32, main: bool) -> Outcome {
    let window = HostControl::Window {
        win,
        title: String::new(),
        main,
    };
    for message in messages(&window.to_bytes(decoder.epoch())?)? {
        decoder.apply(&message)?;
    }
    Ok(())
}

/// Applies all messages; the last frame among them.
pub fn receive(decoder: &mut FrameDecoder, bytes: &[u8]) -> Outcome<Option<Frame>> {
    let mut last = None;
    for message in messages(bytes)? {
        if let Update::Frame(frame) = decoder.apply(&message)? {
            last = Some(frame);
        }
    }
    Ok(last)
}
