//! Reading and writing the small binary values every file and message is made
//! of. The reader treats its input as hostile: a length is checked against the
//! caller's bound and against what is left before anything is allocated.

use crate::{Error, Result};

/// A cursor over untrusted bytes.
#[derive(Debug, Clone)]
pub struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { rest: bytes }
    }

    pub fn is_empty(&self) -> bool {
        self.rest.is_empty()
    }

    pub fn remaining(&self) -> usize {
        self.rest.len()
    }

    pub fn take(&mut self, len: usize, what: &'static str) -> Result<&'a [u8]> {
        let (taken, rest) = self
            .rest
            .split_at_checked(len)
            .ok_or(Error::Truncated(what))?;
        self.rest = rest;
        Ok(taken)
    }

    pub fn array<const N: usize>(&mut self, what: &'static str) -> Result<[u8; N]> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N, what)?);
        Ok(out)
    }

    pub fn byte(&mut self, what: &'static str) -> Result<u8> {
        self.array::<1>(what).map(|[byte]| byte)
    }

    /// An unsigned LEB128 number of at most 64 bits, in its shortest form.
    pub fn number(&mut self, what: &'static str) -> Result<u64> {
        let mut value = 0_u64;
        for shift in (0..64).step_by(7) {
            let byte = self.byte(what)?;
            let bits = u64::from(byte & 0x7f);
            if shift == 63 && bits > 1 {
                return Err(Error::Invalid(what));
            }
            value |= bits << shift;
            if byte & 0x80 == 0 {
                // A longer spelling of the same number is not ours.
                return if byte == 0 && shift > 0 {
                    Err(Error::Invalid(what))
                } else {
                    Ok(value)
                };
            }
        }
        Err(Error::Invalid(what))
    }

    /// A number the caller uses as a count or a length.
    pub fn count(&mut self, limit: usize, what: &'static str) -> Result<usize> {
        let got = self.number(what)?;
        usize::try_from(got)
            .ok()
            .filter(|count| *count <= limit)
            .ok_or(Error::TooLarge {
                what,
                got,
                limit: limit as u64,
            })
    }

    /// Length-prefixed bytes, at most `limit` of them.
    pub fn bytes(&mut self, limit: usize, what: &'static str) -> Result<&'a [u8]> {
        let len = self.count(limit, what)?;
        self.take(len, what)
    }

    pub fn text(&mut self, limit: usize, what: &'static str) -> Result<&'a str> {
        std::str::from_utf8(self.bytes(limit, what)?).map_err(|_| Error::Invalid(what))
    }

    /// A signed number, zigzag coded so small magnitudes stay short.
    pub fn signed(&mut self, what: &'static str) -> Result<i64> {
        let raw = self.number(what)?;
        Ok((raw >> 1).cast_signed() ^ -(raw & 1).cast_signed())
    }

    /// A value that may be absent.
    pub fn optional<T>(
        &mut self,
        what: &'static str,
        read: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<Option<T>> {
        match self.byte(what)? {
            0 => Ok(None),
            1 => read(self).map(Some),
            _ => Err(Error::Invalid(what)),
        }
    }
}

/// The writing half, over a plain buffer.
pub trait Writer {
    fn number(&mut self, value: u64);
    fn signed(&mut self, value: i64);
    fn bytes(&mut self, bytes: &[u8]);
    fn text(&mut self, text: &str) {
        self.bytes(text.as_bytes());
    }
    fn optional<T>(&mut self, value: Option<T>, write: impl FnOnce(&mut Self, T));
}

impl Writer for Vec<u8> {
    fn number(&mut self, mut value: u64) {
        while value >= 0x80 {
            self.push((value & 0x7f) as u8 | 0x80);
            value >>= 7;
        }
        self.push(value as u8);
    }

    fn signed(&mut self, value: i64) {
        self.number(((value << 1) ^ (value >> 63)).cast_unsigned());
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.number(bytes.len() as u64);
        self.extend_from_slice(bytes);
    }

    fn optional<T>(&mut self, value: Option<T>, write: impl FnOnce(&mut Self, T)) {
        match value {
            None => self.push(0),
            Some(value) => {
                self.push(1);
                write(self, value);
            }
        }
    }
}

#[cfg(test)]
#[path = "codec_tests.rs"]
mod tests;
