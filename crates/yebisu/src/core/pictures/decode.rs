//! Turns uploaded bytes into textures on one thread of its own, shared by
//! every terminal: neither the drawing thread nor the thread that drains the
//! terminals waits for it. A terminal has one image there at a time, so a
//! busy one does not hold up the others.
use super::{Held, MAX_ENCODED, MAX_PIXELS, command::Format, command::Refusal, upload};
use crate::terminal_painter::{ReadyImage, fit_bgra};
use image::{ImageDecoder as _, RgbaImage, codecs::png::PngDecoder};
use miniz_oxide::inflate::{DecompressError, TINFLStatus, decompress_to_vec_zlib_with_limit};
use std::{
    collections::VecDeque,
    io::Cursor,
    sync::{Arc, OnceLock, mpsc},
    time::{Duration, Instant},
};

/// Images on their way to the thread, over all terminals.
const QUEUE: usize = 16;
/// How long an image waits for memory before it is refused.
const ROOM_WAIT: Duration = Duration::from_secs(1);
/// The bytes of a PNG up to the end of its size.
const PNG_HEADER: usize = 24;
/// More of the stream than the header needs, for `inflate`'s first step.
const PNG_PEEK: usize = 64;

/// Bytes a PNG may take beside its pixels, such as its colour profile.
const PNG_EXTRA: u64 = 16 * 1024 * 1024;
/// Images of one terminal that may wait before those nobody needs are dropped.
const MAX_WAITING: usize = 2048;
const MANY_WAITING: usize = 64;

/// One image to decode; `width` and `height` are what its size was read as.
#[derive(Debug)]
pub(super) struct Job {
    pub(super) id: u64,
    pub(super) format: Format,
    pub(super) zlib: bool,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) data: Vec<u8>,
    pub(super) _held: Held,
}

/// A decoded image and the memory it is counted with.
#[derive(Debug)]
pub(crate) struct Picture {
    pub(crate) image: ReadyImage,
    pub(super) _held: Held,
}

pub(super) type Outcome = Result<Arc<Picture>, Refusal>;
type Ticket = (Job, mpsc::Sender<(u64, Outcome)>);

fn inflate(data: &[u8], most: usize) -> Result<Vec<u8>, Refusal> {
    decompress_to_vec_zlib_with_limit(data, most).map_err(|error| match error.status {
        TINFLStatus::HasMoreOutput => Refusal::Big,
        _ => Refusal::Compression,
    })
}

/// The size of a PNG from its first bytes, inflating no more than those.
pub(super) fn png_size(data: &[u8], zlib: bool) -> Result<(u32, u32), Refusal> {
    let start;
    let head = if zlib {
        start = match decompress_to_vec_zlib_with_limit(data, PNG_PEEK) {
            Ok(output) => output,
            Err(DecompressError {
                status: TINFLStatus::HasMoreOutput,
                output,
            }) => output,
            Err(_) => return Err(Refusal::Compression),
        };
        &start[..]
    } else {
        data
    };
    let side = |at: usize| {
        let bytes = head.get(at..at + 4)?;
        Some(u32::from_be_bytes(bytes.try_into().ok()?))
    };
    if head.len() < PNG_HEADER
        || !head.starts_with(b"\x89PNG\r\n\x1a\n")
        || &head[12..16] != b"IHDR"
    {
        return Err(Refusal::BadPng);
    }
    let (Some(width), Some(height)) = (side(16), side(20)) else {
        return Err(Refusal::BadPng);
    };
    upload::check_size(width, height)?;
    Ok((width, height))
}

fn pixels(job: &Job) -> Result<RgbaImage, Refusal> {
    let (width, height) = (job.width, job.height);
    let count = width as usize * height as usize;
    let raw = match job.format {
        Format::Rgb => count * 3,
        Format::Rgba => count * 4,
        Format::Png => MAX_ENCODED,
    };
    let inflated;
    let data = if job.zlib {
        // One byte more than fits, so that a full image is not taken for one
        // cut off at the limit.
        inflated = inflate(&job.data, raw + 1)?;
        &inflated[..]
    } else {
        &job.data[..]
    };
    if job.format != Format::Png && data.len() < raw {
        return Err(Refusal::Short);
    }
    if data.len() > raw {
        return Err(Refusal::Big);
    }
    match job.format {
        Format::Rgba => RgbaImage::from_raw(width, height, data.to_vec()),
        Format::Rgb => {
            let mut pixels = Vec::with_capacity(count * 4);
            for pixel in data.as_chunks::<3>().0 {
                pixels.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 0xff]);
            }
            RgbaImage::from_raw(width, height, pixels)
        }
        Format::Png => {
            // A colour profile inflates as the decoder is made: bounded there.
            let mut header = image::Limits::no_limits();
            header.max_alloc = Some(PNG_EXTRA);
            let mut decoder =
                PngDecoder::with_limits(Cursor::new(data), header).map_err(|_| Refusal::BadPng)?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(width);
            limits.max_image_height = Some(height);
            // Sixteen bits a channel, and as much again for the decoder.
            limits.max_alloc = Some(MAX_PIXELS * 16);
            decoder.set_limits(limits).map_err(|_| Refusal::Big)?;
            if decoder.dimensions() != (width, height) {
                return Err(Refusal::BadPng);
            }
            let decoded = image::DynamicImage::from_decoder(decoder);
            Some(decoded.map_err(|_| Refusal::BadPng)?.into_rgba8())
        }
    }
    .ok_or(Refusal::Short)
}

pub(super) fn decode(job: &Job) -> Outcome {
    let mut held = Held::default();
    if !held.grow(job.width as usize * job.height as usize * 4) {
        return Err(Refusal::Full);
    }
    let pixels = fit_bgra(pixels(job)?);
    Ok(Arc::new(Picture {
        image: ReadyImage::new(pixels, (job.width, job.height)),
        _held: held,
    }))
}

/// The thread's queue; `None` when it could not be started.
fn thread() -> Option<&'static mpsc::SyncSender<Ticket>> {
    static THREAD: OnceLock<Option<mpsc::SyncSender<Ticket>>> = OnceLock::new();
    THREAD
        .get_or_init(|| {
            let (send, receive) = mpsc::sync_channel::<Ticket>(QUEUE);
            std::thread::Builder::new()
                .name("yebisu-pictures".into())
                .spawn(move || {
                    for (job, answer) in receive {
                        let outcome = decode(&job);
                        // Its terminal may be gone.
                        let _ = answer.send((job.id, outcome));
                    }
                })
                .inspect_err(|error| tracing::warn!(%error, "picture thread"))
                .ok()
                .map(|_| send)
        })
        .as_ref()
}

/// One terminal's images to decode, in order.
#[derive(Debug)]
pub(super) struct Queue {
    waiting: VecDeque<Job>,
    /// Since when the first one waits for memory.
    since: Option<Instant>,
    sent: Option<u64>,
    send: mpsc::Sender<(u64, Outcome)>,
    receive: mpsc::Receiver<(u64, Outcome)>,
}

impl Default for Queue {
    fn default() -> Self {
        let (send, receive) = mpsc::channel();
        Self {
            waiting: VecDeque::new(),
            since: None,
            sent: None,
            send,
            receive,
        }
    }
}

impl Queue {
    pub(super) fn push(&mut self, job: Job) {
        self.waiting.push_back(job);
    }

    /// Takes a job back that has not begun: a newer image replaced its own.
    pub(super) fn withdraw(&mut self, id: u64) -> bool {
        let before = self.waiting.len();
        self.waiting.retain(|job| job.id != id);
        self.waiting.len() != before
    }

    /// Whether so many wait that the ones nobody needs are to go: at once
    /// in the middle of a read, sooner at the end of one.
    pub(super) fn crowded(&self, reading: bool) -> bool {
        self.waiting.len() >= if reading { MAX_WAITING } else { MANY_WAITING }
    }

    /// Keeps the waiting jobs `needed` names.
    pub(super) fn keep(&mut self, needed: impl Fn(u64) -> bool) {
        self.waiting.retain(|job| needed(job.id));
    }

    #[cfg(test)]
    pub(super) fn waiting(&self) -> usize {
        self.waiting.len()
    }

    #[cfg(test)]
    pub(super) fn idle(&self) -> bool {
        self.sent.is_none() && self.waiting.is_empty()
    }

    /// Hands the next image over and returns what is done.
    pub(super) fn poll(&mut self) -> Vec<(u64, Outcome)> {
        let mut done: Vec<_> = self.receive.try_iter().collect();
        if !done.is_empty() {
            self.sent = None;
        }
        // Pictures dropped to make room go with the next screens drawn.
        let full = self
            .waiting
            .front()
            .is_some_and(|job| super::over(job.width as usize * job.height as usize * 4, 0) > 0);
        if !full {
            self.since = None;
        } else if self.since.get_or_insert_with(Instant::now).elapsed() < ROOM_WAIT {
            return done;
        }
        if self.sent.is_none()
            && let Some(job) = self.waiting.pop_front()
        {
            let id = job.id;
            let Some(thread) = thread() else {
                done.push((id, Err(Refusal::Full)));
                return done;
            };
            match thread.try_send((job, self.send.clone())) {
                Ok(()) => self.sent = Some(id),
                Err(mpsc::TrySendError::Full((job, _))) => self.waiting.push_front(job),
                Err(mpsc::TrySendError::Disconnected(_)) => done.push((id, Err(Refusal::Full))),
            }
        }
        done
    }
}

#[cfg(test)]
#[path = "decode_tests.rs"]
mod tests;
