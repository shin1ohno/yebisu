//! Whole lines of a growing file, with their offsets. Whatever a file holds,
//! it ends: nothing is read beyond [`MAX_FILE`], also when it unpacks for ever.

use super::{
    find::Mark,
    proof::{BLOCK, Position, Trace},
    work::Work,
};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
};

/// Bytes of one line. Tool output of this size is a picture or a dump.
pub(super) const MAX_LINE: usize = 16 << 20;
/// Bytes read of one file, before and after decompression.
pub(super) const MAX_FILE: u64 = 1 << 30;
/// 2^24: more memory than Codex's level needs, and less than a hostile frame
/// may ask for.
const WINDOW_LOG: u32 = 24;
const BUFFER: usize = 256 << 10;
const STEP: usize = 1 << 20;

pub(super) enum Next<'a> {
    Line {
        offset: u64,
        bytes: &'a mut Vec<u8>,
    },
    /// A line above the limit, or as much of it as is read of a file. It is
    /// passed.
    TooLong {
        offset: u64,
        bytes: u64,
    },
    /// Nothing more of this file is read. So much is left, or an unknown amount
    /// of a compressed one.
    Full {
        offset: u64,
        bytes: Option<u64>,
    },
    /// No whole line is left. After the last one stand `bytes` bytes; `rest` has
    /// them, unless they are too many.
    End {
        offset: u64,
        rest: &'a mut Vec<u8>,
        bytes: u64,
    },
}

pub(super) struct Lines {
    source: Box<dyn BufRead>,
    line: Vec<u8>,
    trace: Trace,
    /// The size a plain file had when it was opened.
    size: Option<u64>,
}

impl Lines {
    /// Continues at `from`, or answers `None` when the file is not the one
    /// that position is from. A plain file that only grew is known by its start
    /// and by what stands before the offset; `whole` compares all of it.
    pub(super) fn open(
        mut file: File,
        mark: Mark,
        packed: bool,
        from: &Position,
        whole: bool,
        work: &mut Work,
    ) -> io::Result<Option<Self>> {
        let mut lines = Self {
            source: Box::new(io::empty()),
            line: Vec::new(),
            trace: Trace::default(),
            size: (!packed).then_some(mark.size),
        };
        if packed {
            let mut unpacked = zstd::stream::read::Decoder::new(file.take(MAX_FILE))?;
            unpacked.window_log_max(WINDOW_LOG)?;
            lines.source = Box::new(BufReader::with_capacity(BUFFER, unpacked));
        } else if mark.size < from.offset {
            return Ok(None);
        } else if !whole {
            let head = part(&mut file, 0, from.head.0)?;
            let block = part(&mut file, from.block(), from.offset - from.block())?;
            let tail = part(
                &mut file,
                from.offset.saturating_sub(from.tail.0),
                from.tail.0,
            )?;
            file.seek(SeekFrom::Start(from.offset))?;
            lines.trace = Trace::from(from, head, tail, &block);
            lines.source = Box::new(BufReader::with_capacity(BUFFER, file));
            return Ok(lines.trace.is_at(from).then_some(lines));
        } else {
            lines.source = Box::new(BufReader::with_capacity(BUFFER, file));
        }
        work.aside(|work| lines.skip_to(from.offset, work))?;
        Ok(lines.trace.is_at(from).then_some(lines))
    }

    /// A plain file from the start of a line on. Nobody can go on from the position
    /// that this leads to: what stands before the line was not read.
    pub(super) fn at(mut file: File, mark: Mark, offset: u64) -> io::Result<Self> {
        file.seek(SeekFrom::Start(offset))?;
        Ok(Self {
            source: Box::new(BufReader::with_capacity(BUFFER, file)),
            line: Vec::new(),
            trace: Trace::at(offset),
            size: Some(mark.size),
        })
    }

    /// Reads on to `offset`, or to the end of the file.
    pub(super) fn skip_to(&mut self, offset: u64, work: &mut Work) -> io::Result<()> {
        while self.trace.offset < offset {
            let block = self.source.fill_buf()?;
            if block.is_empty() {
                break;
            }
            let left = usize::try_from(offset - self.trace.offset).unwrap_or(usize::MAX);
            let used = block.len().min(left);
            self.trace.pass(&block[..used]);
            self.source.consume(used);
            work.did(used as u64);
        }
        Ok(())
    }

    pub(super) fn position(&self) -> Position {
        self.trace.position()
    }

    pub(super) fn offset(&self) -> u64 {
        self.trace.offset
    }

    pub(super) fn next(&mut self, work: &mut Work) -> io::Result<Next<'_>> {
        // Give back what one long line took.
        if self.line.capacity() > STEP {
            self.line = Vec::new();
        }
        self.line.clear();
        let offset = self.trace.offset;
        if offset >= MAX_FILE {
            let bytes = self.left()?;
            return Ok(if bytes == Some(0) {
                Next::End {
                    offset,
                    rest: &mut self.line,
                    bytes: 0,
                }
            } else {
                Next::Full { offset, bytes }
            });
        }
        loop {
            // Steps, because a vector that doubles would hold twice the line.
            if self.line.capacity() - self.line.len() < STEP && self.line.len() >= STEP {
                self.line.reserve_exact(STEP.max(self.line.len() / 4));
            }
            let limit = STEP.min(MAX_LINE + 1 - self.line.len());
            let got = (&mut *self.source)
                .take(limit as u64)
                .read_until(b'\n', &mut self.line)?;
            if self.line.last() == Some(&b'\n') {
                break;
            }
            if got == 0 {
                let bytes = self.line.len() as u64;
                work.did(bytes);
                return Ok(Next::End {
                    offset,
                    rest: &mut self.line,
                    bytes,
                });
            }
            if self.line.len() > MAX_LINE {
                return self.skip_line(offset, work);
            }
        }
        self.trace.pass(&self.line);
        work.did(self.line.len() as u64);
        Ok(Next::Line {
            offset,
            bytes: &mut self.line,
        })
    }

    /// Takes the bytes after the last whole line as read.
    pub(super) fn take_rest(&mut self) {
        self.trace.pass(&self.line);
        self.line.clear();
    }

    /// Reads the rest of a line that is too long, without keeping it. Its end
    /// may not be written yet: then it is not passed, and read again later.
    fn skip_line(&mut self, offset: u64, work: &mut Work) -> io::Result<Next<'_>> {
        let before = self.trace.clone();
        self.trace.pass(&self.line);
        work.did(self.line.len() as u64);
        self.line = Vec::new();
        let ended = self.find_end(work);
        let bytes = self.trace.offset - offset;
        if matches!(ended, Ok(true)) {
            return Ok(Next::TooLong { offset, bytes });
        }
        self.trace = before;
        ended?;
        Ok(Next::End {
            offset,
            rest: &mut self.line,
            bytes,
        })
    }

    /// Passes everything up to the end of a line, or up to the limit of a file.
    /// False when the file ends first.
    fn find_end(&mut self, work: &mut Work) -> io::Result<bool> {
        while self.trace.offset < MAX_FILE {
            let block = self.source.fill_buf()?;
            if block.is_empty() {
                return Ok(false);
            }
            let end = block.iter().position(|byte| *byte == b'\n');
            let used = end.map_or(block.len(), |end| end + 1);
            self.trace.pass(&block[..used]);
            self.source.consume(used);
            work.did(used as u64);
            if end.is_some() {
                break;
            }
        }
        Ok(true)
    }

    /// Bytes after the largest offset that is read. A compressed file may
    /// expand for ever; that it goes on is all there is to know.
    fn left(&mut self) -> io::Result<Option<u64>> {
        match self.size {
            Some(size) => Ok(Some(size.saturating_sub(self.trace.offset))),
            None => Ok(self.source.fill_buf()?.is_empty().then_some(0)),
        }
    }
}

fn part(file: &mut File, at: u64, len: u64) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(at))?;
    let mut bytes = Vec::new();
    // The length is from a file of our own, which can be damaged.
    file.take(len.min(BLOCK)).read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
#[path = "lines_tests.rs"]
mod tests;
