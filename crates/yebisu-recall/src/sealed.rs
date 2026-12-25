//! Files encrypted in blocks that can be read alone.
//!
//! ```text
//! header  "YRSL", version, kind, 32 bytes of random salt, 16 bytes of tag
//! file    blocks of 64 KiB, the last one shorter, each followed by its tag
//! live    appended blocks of up to 64 KiB, each behind a head (`live`)
//! ```
//!
//! Every file has its own AES-256-GCM keys, made with HKDF-SHA256 from the
//! caller's key and the salt. Each tag covers the kind of file, its label (the
//! name the caller expects it under), the block's number and whether it is the
//! last. So a block that was changed, moved, cut off, or taken from another
//! file is an error, and so is a file under another file's name.

mod live;

pub use live::{Appender, Damage, Later, Salvaged};

use crate::{Error, Result};
use ring::{
    aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, Tag, UnboundKey},
    hkdf,
    rand::{SecureRandom, SystemRandom},
};
use std::{fmt, io};
use zeroize::Zeroizing;

const MAGIC: [u8; 4] = *b"YRSL";
const VERSION: u8 = 1;
const SALT: usize = 32;
const NONCE: usize = 12;
const TAG: usize = 16;
/// Bytes of the header: mark, version, kind, salt and tag.
const HEADER: usize = 4 + 1 + 1 + SALT + TAG;
/// Bytes of content in one block.
const BLOCK: usize = 64 << 10;

/// A 256-bit key. It is wiped from memory when dropped and never printed.
#[derive(Clone)]
pub struct Key(Zeroizing<[u8; 32]>);

impl Key {
    pub fn generate() -> Result<Self> {
        random().map(Zeroizing::new).map(Self)
    }

    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    /// The key itself, for the file or Keychain item that holds it.
    pub fn expose(&self) -> &[u8; 32] {
        &self.0
    }

    /// `inner`, sealed with this key under `label`, to be stored.
    pub fn wrap(&self, inner: &Self, label: &str) -> Result<Vec<u8>> {
        seal_as(Kind::Key, self, label, inner.expose())
    }

    /// The key that [`Self::wrap`] sealed under the same label.
    pub fn unwrap_key(&self, wrapped: &[u8], label: &str) -> Result<Self> {
        let opened = Opened::open_as(Kind::Key, self, label, wrapped)?;
        let mut bytes = Zeroizing::new([0; 32]);
        if opened.tail.len() != bytes.len() {
            return Err(Error::Invalid("wrapped key"));
        }
        bytes.copy_from_slice(&opened.tail);
        Ok(Self(bytes))
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("Key")
    }
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| io::Error::other("no random bytes"))?;
    Ok(bytes)
}

/// What a sealed file is for. A file of one kind never opens as another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    File = 1,
    Live = 2,
    Key = 3,
}

/// One file's keys and what its tags cover beside the blocks.
struct Cipher {
    blocks: LessSafeKey,
    heads: LessSafeKey,
    kind: Kind,
    label: String,
}

impl Cipher {
    fn new(kind: Kind, key: &Key, label: &str, salt: &[u8; SALT]) -> Result<Self> {
        let secret = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(key.expose());
        let derive = |purpose: &[u8]| {
            secret
                .expand(&[purpose], &AES_256_GCM)
                .map(|bytes| LessSafeKey::new(UnboundKey::from(bytes)))
                .map_err(|_| Error::Invalid("file key"))
        };
        Ok(Self {
            blocks: derive(b"yebisu-recall sealed blocks")?,
            heads: derive(b"yebisu-recall sealed heads")?,
            kind,
            label: label.to_owned(),
        })
    }

    /// What a block's tag covers beside its content. The label is last, so
    /// that no two inputs give the same bytes.
    fn bound(&self, number: u64, last: bool) -> Aad<Vec<u8>> {
        let mut bytes = Vec::with_capacity(11 + self.label.len());
        bytes.extend_from_slice(&[VERSION, self.kind as u8, u8::from(last)]);
        bytes.extend_from_slice(&number.to_le_bytes());
        bytes.extend_from_slice(self.label.as_bytes());
        Aad::from(bytes)
    }

    /// Appends `plain` to `out`, encrypted, with its tag.
    fn seal(
        &self,
        nonce: [u8; NONCE],
        number: u64,
        last: bool,
        plain: &[u8],
        out: &mut Vec<u8>,
    ) -> Result<()> {
        let start = out.len();
        out.extend_from_slice(plain);
        let nonce = Nonce::assume_unique_for_key(nonce);
        let tag = self
            .blocks
            .seal_in_place_separate_tag(nonce, self.bound(number, last), &mut out[start..])
            .map_err(|_| Error::Invalid("block to seal"))?;
        out.extend_from_slice(tag.as_ref());
        Ok(())
    }

    /// Decrypts a block with its tag in place and returns its content.
    fn open<'a>(
        &self,
        nonce: [u8; NONCE],
        number: u64,
        last: bool,
        block: &'a mut [u8],
    ) -> Result<&'a mut [u8]> {
        self.blocks
            .open_in_place(
                Nonce::assume_unique_for_key(nonce),
                self.bound(number, last),
                block,
            )
            .map_err(|_| Error::Invalid("sealed block"))
    }

    /// The tag of a header or a block head, which has no secret content.
    fn sign(&self, nonce: [u8; NONCE], head: &[u8]) -> Result<Tag> {
        let bound = Aad::from([head, self.label.as_bytes()].concat());
        self.heads
            .seal_in_place_separate_tag(Nonce::assume_unique_for_key(nonce), bound, &mut [])
            .map_err(|_| Error::Invalid("head to seal"))
    }

    fn verify(&self, nonce: [u8; NONCE], head: &[u8], tag: [u8; TAG]) -> bool {
        let bound = Aad::from([head, self.label.as_bytes()].concat());
        let nonce = Nonce::assume_unique_for_key(nonce);
        self.heads
            .open_in_place_separate_tag(nonce, bound, Tag::from(tag), &mut [], 0..)
            .is_ok()
    }

    /// A new file's keys and header. The salt is random, so the keys are used
    /// for this file alone.
    fn create(kind: Kind, key: &Key, label: &str) -> Result<(Self, [u8; HEADER])> {
        let salt = random()?;
        let cipher = Self::new(kind, key, label, &salt)?;
        let mut header = [0; HEADER];
        let (signed, tag) = header.split_at_mut(HEADER - TAG);
        signed[..4].copy_from_slice(&MAGIC);
        signed[4..6].copy_from_slice(&[VERSION, kind as u8]);
        signed[6..].copy_from_slice(&salt);
        tag.copy_from_slice(cipher.sign([0; NONCE], signed)?.as_ref());
        Ok((cipher, header))
    }

    /// The keys of the file that starts with `header`. Another key or label is
    /// an error here, before any block is read.
    fn read(kind: Kind, key: &Key, label: &str, header: &[u8; HEADER]) -> Result<Self> {
        let mut from = crate::codec::Reader::new(header);
        let signed = &header[..HEADER - TAG];
        if from.array("sealed file mark")? != MAGIC {
            return Err(Error::Invalid("sealed file mark"));
        }
        let version = from.byte("sealed file version")?;
        if version != VERSION {
            return Err(Error::Version {
                what: "sealed file",
                version: u32::from(version),
            });
        }
        if from.byte("sealed file kind")? != kind as u8 {
            return Err(Error::Invalid("sealed file kind"));
        }
        let cipher = Self::new(kind, key, label, &from.array("sealed file salt")?)?;
        if cipher.verify([0; NONCE], signed, from.array("sealed file tag")?) {
            Ok(cipher)
        } else {
            Err(Error::Invalid("sealed file key, name or header"))
        }
    }
}

/// The nonce of a whole file's block. The file's keys are never used again, so
/// the number alone makes it unique.
fn counted(number: u64) -> [u8; NONCE] {
    let mut nonce = [0; NONCE];
    nonce[..8].copy_from_slice(&number.to_le_bytes());
    nonce
}

/// `plain` as a sealed file, to be read back under the same `label`.
pub fn seal(key: &Key, label: &str, plain: &[u8]) -> Result<Vec<u8>> {
    seal_as(Kind::File, key, label, plain)
}

fn seal_as(kind: Kind, key: &Key, label: &str, plain: &[u8]) -> Result<Vec<u8>> {
    let (cipher, header) = Cipher::create(kind, key, label)?;
    // An empty file still has a block, which proves that it is empty.
    let blocks = plain.len().div_ceil(BLOCK).max(1);
    let mut out = Vec::with_capacity(HEADER + plain.len() + blocks * TAG);
    out.extend_from_slice(&header);
    let mut rest = plain;
    for number in 0..blocks as u64 {
        let (block, after) = rest.split_at(rest.len().min(BLOCK));
        let last = number + 1 == blocks as u64;
        cipher.seal(counted(number), number, last, block, &mut out)?;
        rest = after;
    }
    Ok(out)
}

/// [`seal`] for `parts` that follow one another, a block at a time, so that a
/// large file is never whole in memory once more.
pub fn seal_to(
    key: &Key,
    label: &str,
    parts: &[&[u8]],
    put: &mut dyn FnMut(&[u8]) -> io::Result<()>,
) -> Result<()> {
    let (cipher, header) = Cipher::create(Kind::File, key, label)?;
    put(&header)?;
    let mut block = Vec::with_capacity(BLOCK);
    let mut sealed = Vec::with_capacity(BLOCK + TAG);
    let mut number = 0;
    for part in parts {
        let mut part = *part;
        while !part.is_empty() {
            if block.len() == BLOCK {
                sealed.clear();
                cipher.seal(counted(number), number, false, &block, &mut sealed)?;
                put(&sealed)?;
                block.clear();
                number += 1;
            }
            let (now, after) = part.split_at(part.len().min(BLOCK - block.len()));
            block.extend_from_slice(now);
            part = after;
        }
    }
    sealed.clear();
    cipher.seal(counted(number), number, true, &block, &mut sealed)?;
    Ok(put(&sealed)?)
}

/// Bytes that can be read at any place, such as a file.
pub trait ReadAt {
    /// Reads up to `buf.len()` bytes from `offset`; 0 means the end.
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize>;

    fn len(&self) -> io::Result<u64>;

    fn is_empty(&self) -> io::Result<bool> {
        self.len().map(|len| len == 0)
    }
}

impl ReadAt for [u8] {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let rest = usize::try_from(offset)
            .ok()
            .and_then(|offset| self.get(offset..))
            .unwrap_or_default();
        let count = rest.len().min(buf.len());
        buf[..count].copy_from_slice(&rest[..count]);
        Ok(count)
    }

    fn len(&self) -> io::Result<u64> {
        Ok(<[u8]>::len(self) as u64)
    }
}

impl ReadAt for Vec<u8> {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.as_slice().read_at(offset, buf)
    }

    fn len(&self) -> io::Result<u64> {
        ReadAt::len(self.as_slice())
    }
}

#[cfg(unix)]
impl ReadAt for std::fs::File {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        std::os::unix::fs::FileExt::read_at(self, buf, offset)
    }

    fn len(&self) -> io::Result<u64> {
        self.metadata().map(|metadata| metadata.len())
    }
}

impl<T: ReadAt + ?Sized> ReadAt for &T {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        (**self).read_at(offset, buf)
    }

    fn len(&self) -> io::Result<u64> {
        (**self).len()
    }
}

fn read_exact(source: &impl ReadAt, mut offset: u64, mut buf: &mut [u8]) -> Result<()> {
    while !buf.is_empty() {
        match source.read_at(offset, buf) {
            Ok(0) => return Err(Error::Truncated("sealed file")),
            Ok(count) => {
                let read = count.min(buf.len());
                buf = &mut buf[read..];
                offset += read as u64;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// A sealed file, open for reading any part of it.
pub struct Opened<R: ReadAt> {
    source: R,
    cipher: Cipher,
    len: u64,
    /// The number of the last block, and its content: opening reads it, for it
    /// alone proves where the file ends.
    last: u64,
    tail: Zeroizing<Vec<u8>>,
}

impl<R: ReadAt> Opened<R> {
    /// Opens what [`seal`] made with the same key and label. Fails if the file
    /// was cut off or extended; a damaged block fails when it is read.
    pub fn open(key: &Key, label: &str, source: R) -> Result<Self> {
        Self::open_as(Kind::File, key, label, source)
    }

    fn open_as(kind: Kind, key: &Key, label: &str, source: R) -> Result<Self> {
        let short = Error::Truncated("sealed file");
        let mut header = [0; HEADER];
        read_exact(&source, 0, &mut header)?;
        let cipher = Cipher::read(kind, key, label, &header)?;
        let stored = source.len()?.saturating_sub(HEADER as u64);
        let Some(last) = stored.div_ceil(SEALED).checked_sub(1) else {
            return Err(short);
        };
        let Some(tail) = (stored - last * SEALED).checked_sub(TAG as u64) else {
            return Err(short);
        };
        let mut opened = Self {
            source,
            cipher,
            len: last * BLOCK as u64 + tail,
            last,
            tail: Zeroizing::default(),
        };
        let mut block = Vec::new();
        opened.block(last, tail as usize, &mut block)?;
        opened.tail = Zeroizing::new(block);
        Ok(opened)
    }

    /// Bytes of content.
    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Exactly `len` bytes from `offset`; asking for bytes past the end is an
    /// error. Reads and decrypts whole blocks of 64 KiB, and no others.
    pub fn read_at(&self, offset: u64, len: usize) -> Result<Vec<u8>> {
        let end = offset.checked_add(len as u64);
        if end.is_none_or(|end| end > self.len) {
            return Err(Error::Truncated("sealed file"));
        }
        let mut out = Vec::with_capacity(len);
        let mut block = Vec::new();
        let mut number = offset / BLOCK as u64;
        let mut skip = (offset % BLOCK as u64) as usize;
        while out.len() < len {
            let content = if number == self.last {
                &self.tail
            } else {
                self.block(number, BLOCK, &mut block)?;
                &block
            };
            let until = content.len().min(skip + len - out.len());
            out.extend_from_slice(&content[skip..until]);
            skip = 0;
            number += 1;
        }
        Ok(out)
    }

    pub fn read_all(&self) -> Result<Vec<u8>> {
        let len = usize::try_from(self.len).map_err(|_| Error::TooLarge {
            what: "sealed file",
            got: self.len,
            limit: usize::MAX as u64,
        })?;
        self.read_at(0, len)
    }

    /// Puts block `number`, which has `len` bytes, into `block`.
    fn block(&self, number: u64, len: usize, block: &mut Vec<u8>) -> Result<()> {
        block.resize(len + TAG, 0);
        read_exact(&self.source, HEADER as u64 + number * SEALED, block)?;
        self.cipher
            .open(counted(number), number, number == self.last, block)?;
        block.truncate(len);
        Ok(())
    }
}

/// Bytes a full block takes in the file.
const SEALED: u64 = (BLOCK + TAG) as u64;

#[cfg(test)]
#[path = "sealed_tests.rs"]
mod tests;
