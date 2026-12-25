//! A host that plays a recording: the Simulator's check and host tests get real
//! pictures of herdr-app without a host, without SSH and without a mod.
//!
//! A recording is one line of JSON with the size it was made at, then the bytes
//! of a host as docs/remote-scene.md defines them. The pictures are encoded
//! anew for the connection that asks. Each press, key or text shows the next
//! one, so a tap that arrives can be seen.
use super::Dial;
use std::{
    io::{BufRead as _, BufReader, Write as _},
    os::unix::net::UnixStream,
    sync::Arc,
};
use yebisu_scene_client::{Fault, Halves};
use yebisu_scene_wire::{
    ClientControl, ClientMessage, Frame, FrameDecoder, FrameEncoder, HostControl, Update, Viewport,
    read_message,
};

/// Names the file to play. Only in Simulator builds.
#[cfg(all(target_os = "ios", target_abi = "sim"))]
pub(crate) const VARIABLE: &str = "YEBISU_REMOTE_SCENE_QA";

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("the recording cannot be read: {0}")]
    Io(#[from] std::io::Error),
    #[error("the recording has no size: {0}")]
    Size(#[from] serde_json::Error),
    #[error("the recording is broken: {0}")]
    Wire(#[from] yebisu_scene_wire::Error),
    #[error("the recording has no picture")]
    Empty,
}

pub(crate) struct Recording {
    pub(crate) viewport: Viewport,
    pub(crate) frames: Vec<Frame>,
}

impl Recording {
    pub(crate) fn read(bytes: &[u8]) -> Result<Self, Error> {
        let mut bytes = BufReader::new(bytes);
        let mut line = String::new();
        bytes.read_line(&mut line)?;
        let size: serde_json::Value = serde_json::from_str(&line)?;
        let side = |name: &str| {
            let side = size[name].as_u64().unwrap_or_default();
            u16::try_from(side).unwrap_or_default()
        };
        let viewport = Viewport {
            width: side("width"),
            height: side("height"),
            scale: size["scale"].as_f64().unwrap_or_default() as f32,
        };
        let mut decoder = FrameDecoder::new(viewport)?;
        let mut frames = Vec::new();
        while let Some(message) = read_message(&mut bytes)? {
            if let Update::Frame(frame) = decoder.apply(&message)? {
                frames.push(frame);
            }
        }
        if frames.is_empty() {
            return Err(Error::Empty);
        }
        Ok(Self { viewport, frames })
    }
}

/// Hears every message of the client, `ping` aside.
pub(crate) type Hear = Arc<dyn Fn(&ClientControl) + Send + Sync>;

/// Plays the recording to every connection, from its start.
pub(crate) fn dial(recording: Arc<Recording>, hear: Hear) -> Dial {
    Box::new(move || {
        let (ours, theirs) = UnixStream::pair().map_err(|_| Fault::Unreachable)?;
        let (recording, hear) = (recording.clone(), hear.clone());
        let play = move || {
            if let Err(error) = play(&recording, theirs, &hear) {
                tracing::warn!(%error, "recording ended");
            }
        };
        std::thread::Builder::new()
            .name("yebisu-scene-play".to_owned())
            .spawn(play)
            .map_err(|_| Fault::Unreachable)?;
        Halves::from_stream(ours, || None).map_err(|_| Fault::Lost)
    })
}

fn play(recording: &Recording, mut stream: UnixStream, hear: &Hear) -> Result<(), Error> {
    let mut encoder: Option<FrameEncoder> = None;
    let mut epoch = 0;
    // The picture that is wanted, and the one that was sent.
    let (mut wanted, mut sent) = (0, None);
    while let Some(message) = read_message(&mut stream)? {
        let read = ClientMessage::read(&message)?;
        let viewport = match &read {
            ClientMessage::Ack(frame) => {
                if let Some(encoder) = &mut encoder {
                    encoder.acknowledge(message.epoch, *frame)?;
                }
                None
            }
            ClientMessage::Resync(_) => encoder.as_ref().map(FrameEncoder::viewport),
            ClientMessage::Control(ClientControl::Ping { n }) => {
                stream.write_all(&HostControl::Pong { n: *n }.to_bytes(epoch)?)?;
                None
            }
            ClientMessage::Control(control) => {
                hear(control);
                if matches!(
                    control,
                    ClientControl::Press { .. }
                        | ClientControl::KeyDown { repeat: false, .. }
                        | ClientControl::Commit { .. }
                ) {
                    wanted = (wanted + 1) % recording.frames.len();
                }
                control.viewport()
            }
        };
        if let Some(viewport) = viewport {
            epoch = message.epoch;
            sent = None;
            match &mut encoder {
                Some(encoder) => encoder.restart(epoch, viewport)?,
                None => {
                    encoder = Some(FrameEncoder::new(epoch, viewport)?);
                    greet(recording, epoch, &mut stream)?;
                }
            }
        }
        let Some(encoder) = &mut encoder else {
            continue;
        };
        if sent == Some(wanted) || !encoder.is_ready() {
            continue;
        }
        let Some(frame) = recording.frames.get(wanted) else {
            return Err(Error::Empty);
        };
        if let Some(encoded) = encoder.encode(&frame.scene, &frame.notes)? {
            stream.write_all(&encoded.bytes)?;
        }
        sent = Some(wanted);
    }
    Ok(())
}

fn greet(recording: &Recording, epoch: u32, stream: &mut UnixStream) -> Result<(), Error> {
    let win = recording
        .frames
        .first()
        .map_or(1, |frame| frame.scene.window);
    let hello = HostControl::Hello {
        version: "recording".to_owned(),
        herdr: "recording".to_owned(),
        wire: 1,
    };
    let window = HostControl::Window {
        win,
        title: "Recording".to_owned(),
        main: true,
    };
    for control in [hello, window] {
        stream.write_all(&control.to_bytes(epoch)?)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "replay_tests.rs"]
mod tests;
