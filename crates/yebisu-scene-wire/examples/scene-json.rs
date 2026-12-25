//! Prints the frames of a recorded stream as JSON lines, for tools:
//!
//! ```text
//! scene-json <width> <height> <scale> < bytes-from-the-host > frames.jsonl
//! ```
//!
//! Width and height are the device pixels the client asked for. Each tile is in
//! the first frame that uses it.

use std::{
    collections::HashSet,
    io::{BufReader, BufWriter, Write},
};

use yebisu_scene_wire::{FrameDecoder, Update, Viewport, read_message};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut arguments = std::env::args().skip(1);
    let mut next = || {
        arguments
            .next()
            .ok_or("scene-json <width> <height> <scale>")
    };
    let viewport = Viewport {
        width: next()?.parse()?,
        height: next()?.parse()?,
        scale: next()?.parse()?,
    };
    let mut decoder = FrameDecoder::new(viewport)?;
    let mut stream = BufReader::new(std::io::stdin().lock());
    let mut out = BufWriter::new(std::io::stdout().lock());
    let mut printed = HashSet::new();
    while let Some(message) = read_message(&mut stream)? {
        while message.epoch > decoder.epoch() {
            // The client asked for it; its tiles are new ones.
            decoder.begin(viewport)?;
            printed.clear();
        }
        match decoder.apply(&message) {
            Ok(Update::Frame(frame)) => {
                writeln!(out, "{}", frame.to_json(|id| printed.insert(id)))?;
            }
            Ok(_) => {}
            Err(error) => eprintln!("refused: {error}"),
        }
    }
    out.flush()?;
    Ok(())
}
