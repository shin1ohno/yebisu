//! The sealed form of a file that grows: appended, and usable after a crash.
//!
//! ```text
//! header, then blocks: head (number, length, part, nonce, tag), content, tag
//! ```
//!
//! One append is one block, or several for more than 64 KiB; `part` says whether
//! a block is the first and whether it is the last of its append. The head has a
//! tag of its own, so a block is recognised wherever it starts. That tells what
//! a crash cut short from damage with intact blocks behind it, and finds them.
//!
//! The nonce is random here, not the block's number: after a crash the same
//! number is used again for other content.
//!
//! Nothing in the file says how long it should be. Appends that are missing at
//! the end, whole ones, do not show.

use super::{BLOCK, Cipher, HEADER, Key, Kind, NONCE, TAG, random};
use crate::{Error, Result, codec::Reader};

/// Bytes of a block's head: number, length, part, nonce and tag.
const HEAD: usize = SIGNED + TAG;
const SIGNED: usize = 8 + 4 + 1 + NONCE;
/// The bits of `part`.
const LAST: u8 = 1;
const FIRST: u8 = 2;

struct Head {
    number: u64,
    len: usize,
    first: bool,
    last: bool,
    nonce: [u8; NONCE],
}

impl Head {
    fn seal(&self, cipher: &Cipher, out: &mut Vec<u8>) -> Result<()> {
        let start = out.len();
        out.extend_from_slice(&self.number.to_le_bytes());
        out.extend_from_slice(&(self.len as u32).to_le_bytes());
        out.push(u8::from(self.first) * FIRST + u8::from(self.last) * LAST);
        out.extend_from_slice(&self.nonce);
        let tag = cipher.sign(self.nonce, &out[start..])?;
        out.extend_from_slice(tag.as_ref());
        Ok(())
    }

    /// The head at the start of `bytes`, if a whole and authentic one is there.
    fn read(cipher: &Cipher, bytes: &[u8]) -> Option<Self> {
        let head = Self::parse(bytes).ok()?;
        let signed = bytes.get(..SIGNED)?;
        let tag = bytes.get(SIGNED..)?.first_chunk()?;
        // A crash can leave long stretches of zeros, which are not worth a look
        // at each tag. No nonce of ours is zero.
        (head.nonce != [0; NONCE] && cipher.verify(head.nonce, signed, *tag)).then_some(head)
    }

    fn parse(bytes: &[u8]) -> Result<Self> {
        const WHAT: &str = "sealed block";
        let mut from = Reader::new(bytes);
        let number = u64::from_le_bytes(from.array(WHAT)?);
        let len = u32::from_le_bytes(from.array(WHAT)?) as usize;
        let part = from.byte(WHAT)?;
        if len > BLOCK || part > FIRST | LAST {
            return Err(Error::Invalid(WHAT));
        }
        Ok(Self {
            number,
            len,
            first: part & FIRST != 0,
            last: part & LAST != 0,
            nonce: from.array(WHAT)?,
        })
    }
}

/// A block that is authentic, head and content.
struct Block {
    head: Head,
    content: Vec<u8>,
}

impl Block {
    fn open(cipher: &Cipher, bytes: &[u8]) -> Option<Self> {
        let head = Head::read(cipher, bytes)?;
        let mut content = bytes.get(HEAD..HEAD + head.len + TAG)?.to_vec();
        cipher
            .open(head.nonce, head.number, head.last, &mut content)
            .ok()?;
        content.truncate(head.len);
        Some(Self { head, content })
    }

    /// The first one in `bytes`, wherever it starts, and where it starts.
    fn find(cipher: &Cipher, bytes: &[u8]) -> Option<(usize, Self)> {
        (0..bytes.len()).find_map(|at| Some((at, Self::open(cipher, &bytes[at..])?)))
    }

    /// Bytes it takes in the file.
    fn size(&self) -> usize {
        HEAD + self.head.len + TAG
    }
}

/// The blocks of one append, until its last one is there.
#[derive(Default)]
struct Joined {
    /// The number of the block that comes next, while an append is open.
    next: Option<u64>,
    first: u64,
    plain: Vec<u8>,
}

impl Joined {
    /// Returns the append that `block` completes. A block whose append lacks an
    /// earlier one is dropped: an append is whole or absent.
    fn add(&mut self, block: Block) -> Option<Later> {
        let Block { head, content } = block;
        if head.first {
            self.first = head.number;
            self.plain = content;
        } else if self.next == Some(head.number) {
            self.plain.extend_from_slice(&content);
        } else {
            self.next = None;
            return None;
        }
        self.next = (!head.last).then_some(head.number.saturating_add(1));
        head.last.then(|| Later {
            number: self.first,
            plain: std::mem::take(&mut self.plain),
        })
    }
}

/// An append that is intact and has damage before it.
#[derive(Clone, PartialEq, Eq)]
pub struct Later {
    /// The number of its first block. Blocks are numbered from 0; an append has
    /// one, or one for each 64 KiB.
    pub number: u64,
    pub plain: Vec<u8>,
}

/// What is wrong with a live file. Whole appends missing at its end are not
/// among it: nothing shows that they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Damage {
    /// Every byte of the file is part of an append that was returned.
    None,
    /// The end is damaged or cut short, and nothing behind that is intact.
    End,
    /// There are intact blocks behind the damage. A crash can leave this, when
    /// the system had stored a later page and not yet an earlier one; so can a
    /// bad disk, or somebody who moved or removed blocks.
    Inside,
}

/// What a live file still holds, and how to go on with it.
pub struct Salvaged {
    /// The appends before any damage, in order. None is missing between them.
    pub appends: Vec<Vec<u8>>,
    /// Where they end in the file. Before anything is appended, the file must be
    /// cut to this length.
    pub whole: usize,
    /// Continues the file from there.
    pub appender: Appender,
    pub damage: Damage,
    /// The intact appends behind the damage, in order, with rising numbers. How
    /// much is missing before each of them is unknown. Cutting the file removes
    /// them from it.
    pub later: Vec<Later>,
}

/// Encrypts what is appended to one live file.
pub struct Appender {
    cipher: Cipher,
    header: [u8; HEADER],
    /// The number of the next block.
    next: u64,
}

impl Appender {
    /// A new live file. Write [`Self::header`] first.
    pub fn new(key: &Key, label: &str) -> Result<Self> {
        let (cipher, header) = Cipher::create(Kind::Live, key, label)?;
        Ok(Self {
            cipher,
            header,
            next: 0,
        })
    }

    /// The first bytes of the file.
    pub fn header(&self) -> Vec<u8> {
        self.header.to_vec()
    }

    /// `plain` as bytes to append to the file. [`Self::salvage`] returns it as a
    /// whole or not at all.
    ///
    /// Each result must be written before the next one. When a write fails,
    /// this appender is ahead of the file: cut the file to where it was whole
    /// and continue with the appender that `salvage` returns.
    pub fn block(&mut self, plain: &[u8]) -> Result<Vec<u8>> {
        let blocks = plain.len().div_ceil(BLOCK).max(1);
        let mut out = Vec::with_capacity(plain.len() + blocks * (HEAD + TAG));
        let mut rest = plain;
        let mut number = self.next;
        for left in (0..blocks).rev() {
            let (content, after) = rest.split_at(rest.len().min(BLOCK));
            let head = Head {
                number,
                len: content.len(),
                first: number == self.next,
                last: left == 0,
                nonce: random()?,
            };
            head.seal(&self.cipher, &mut out)?;
            self.cipher
                .seal(head.nonce, number, head.last, content, &mut out)?;
            rest = after;
            number += 1;
        }
        self.next = number;
        Ok(out)
    }

    /// Reads a live file back: everything in it that is authentic, and whether
    /// there is damage. Only a header that does not fit, which is another key,
    /// label or kind of file, is an error.
    ///
    /// Whole appends missing at the end do not show here. After a restart the
    /// caller must assume that some are, whatever `damage` says.
    pub fn salvage(key: &Key, label: &str, bytes: &[u8]) -> Result<Salvaged> {
        let header = *bytes.first_chunk().ok_or(Error::Truncated("sealed file"))?;
        let cipher = Cipher::read(Kind::Live, key, label, &header)?;
        let mut appends = Vec::new();
        let mut joined = Joined::default();
        let (mut whole, mut next) = (HEADER, 0);
        let (mut at, mut number) = (HEADER, 0);
        while let Some(block) = Block::open(&cipher, &bytes[at..])
            // The next one, and the start of an append where one has to start.
            && block.head.number == number
            && block.head.first == joined.next.is_none()
        {
            at += block.size();
            number += 1;
            if let Some(append) = joined.add(block) {
                appends.push(append.plain);
                (whole, next) = (at, number);
            }
        }
        let mut damage = if whole == bytes.len() {
            Damage::None
        } else {
            Damage::End
        };
        let mut later = Vec::new();
        let mut joined = Joined::default();
        // The blocks of an append that was not finished can come once more.
        number = next;
        while let Some((skipped, block)) = Block::find(&cipher, &bytes[at..]) {
            damage = Damage::Inside;
            at += skipped + block.size();
            // One with an earlier number is a copy, or somebody moved it.
            if block.head.number >= number {
                number = block.head.number.saturating_add(1);
                later.extend(joined.add(block));
            }
        }
        Ok(Salvaged {
            appends,
            whole,
            appender: Self {
                cipher,
                header,
                next,
            },
            damage,
            later,
        })
    }

    /// [`Self::salvage`] for a caller that takes a file as it was written or as a
    /// crash cut it short, and no other: [`Damage::Inside`] is an error.
    pub fn recover(key: &Key, label: &str, bytes: &[u8]) -> Result<(Vec<Vec<u8>>, Self, usize)> {
        let found = Self::salvage(key, label, bytes)?;
        if found.damage == Damage::Inside {
            return Err(Error::Invalid("sealed block"));
        }
        Ok((found.appends, found.appender, found.whole))
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
