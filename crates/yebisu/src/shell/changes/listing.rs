//! The changed files of a space's folder, by repository (issue 1600): what
//! `changes.py list` printed, read as untrusted data.
use super::{Error, text};

/// Files kept from one listing; the rest are only noted as not shown.
pub(super) const MAX_FILES: usize = 2_000;
const MAX_REPOS: usize = 32;
const MAX_PATH: usize = 4_096;
pub(super) const MAGIC: &[u8] = b"yebisu-changes";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    Added,
    Conflicted,
    Copied,
    Deleted,
    Modified,
    Renamed,
    TypeChanged,
    Untracked,
}

impl Status {
    /// From git's two status letters: the index and the working tree.
    fn from_code(index: u8, tree: u8) -> Option<Self> {
        let either = |letter| index == letter || tree == letter;
        Some(match (index, tree) {
            (b'?', b'?') => Self::Untracked,
            (b'D', b'D') | (b'A', b'A') => Self::Conflicted,
            _ if either(b'U') => Self::Conflicted,
            _ if either(b'R') => Self::Renamed,
            _ if either(b'C') => Self::Copied,
            _ if either(b'A') => Self::Added,
            _ if either(b'D') => Self::Deleted,
            _ if either(b'T') => Self::TypeChanged,
            _ if either(b'M') => Self::Modified,
            _ => return None,
        })
    }

    pub(crate) const fn letter(self) -> &'static str {
        match self {
            Self::Added => "A",
            Self::Conflicted => "!",
            Self::Copied => "C",
            Self::Deleted => "D",
            Self::Modified => "M",
            Self::Renamed => "R",
            Self::TypeChanged => "T",
            Self::Untracked => "?",
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Added => "Added",
            Self::Conflicted => "Conflicted",
            Self::Copied => "Copied",
            Self::Deleted => "Deleted",
            Self::Modified => "Modified",
            Self::Renamed => "Renamed",
            Self::TypeChanged => "Type changed",
            Self::Untracked => "Untracked",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct File {
    /// The path under the checkout's top, in the host's own bytes.
    pub(crate) path: Vec<u8>,
    /// The path before a rename or copy.
    pub(crate) old: Option<Vec<u8>>,
    pub(crate) status: Status,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Repo {
    /// The checkout's top folder on the host.
    pub(crate) top: Vec<u8>,
    /// Its place in the space's folder, or its own name, safe to draw.
    pub(crate) name: String,
    pub(crate) branch: Option<String>,
    pub(crate) files: Vec<File>,
    /// It has more files than were read.
    pub(crate) cut: bool,
    /// git could not read it.
    pub(crate) unreadable: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Listing {
    pub(crate) repos: Vec<Repo>,
    /// The folder holds more repositories than were searched.
    pub(crate) more: bool,
}

impl Listing {
    pub(crate) fn file(&self, top: &[u8], path: &[u8]) -> Option<&File> {
        self.repos
            .iter()
            .find(|repo| repo.top == top)?
            .files
            .iter()
            .find(|file| file.path == path)
    }
}

/// NUL-ended fields, and counted bytes between them.
pub(super) struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    /// Past the program's first word; the host's own failures come first.
    pub(super) fn open(output: &'a [u8]) -> Result<Self, Error> {
        if output.trim_ascii() == super::host::NO_PYTHON {
            return Err(Error::NoPython);
        }
        let mut fields = Self(output);
        if fields.next()? != MAGIC {
            return Err(Error::Answer);
        }
        Ok(fields)
    }

    pub(super) fn next(&mut self) -> Result<&'a [u8], Error> {
        let end = self.0.iter().position(|byte| *byte == 0);
        let (field, rest) = self.0.split_at(end.ok_or(Error::Answer)?);
        self.0 = &rest[1..];
        Ok(field)
    }

    /// A length, then that many bytes.
    pub(super) fn counted(&mut self) -> Result<&'a [u8], Error> {
        let length = std::str::from_utf8(self.next()?)
            .ok()
            .and_then(|text| text.parse::<usize>().ok())
            .ok_or(Error::Answer)?;
        let (data, rest) = self.0.split_at_checked(length).ok_or(Error::Answer)?;
        self.0 = rest;
        Ok(data)
    }
}

/// The listing in what the host printed.
pub(crate) fn parse(output: &[u8]) -> Result<Listing, Error> {
    let mut fields = Fields::open(output)?;
    match fields.next()? {
        b"ok" => {}
        b"nogit" => return Err(Error::NoGit),
        b"missing" => return Err(Error::NoFolder),
        _ => return Err(Error::Answer),
    }
    let folder = fields.next()?;
    let mut listing = Listing::default();
    let mut room = MAX_FILES;
    loop {
        match fields.next()? {
            b"R" => {}
            b"E" => break,
            _ => return Err(Error::Answer),
        }
        let top = fields.next()?;
        let note = fields.next()?;
        let data = fields.counted()?;
        if top.first() != Some(&b'/') || top.len() > MAX_PATH {
            return Err(Error::Answer);
        }
        if listing.repos.len() == MAX_REPOS {
            listing.more = true;
            continue;
        }
        let (branch, mut files) = entries(data);
        let cut = note == b"cut" || files.len() > room;
        files.truncate(room);
        room -= files.len();
        listing.repos.push(Repo {
            top: top.to_vec(),
            name: place(folder, top),
            branch,
            files,
            cut,
            unreadable: note == b"failed",
        });
    }
    listing.more |= fields.next()? == b"more";
    drop_nested(&mut listing.repos);
    Ok(listing)
}

/// `git status --porcelain=v1 -z --branch`. An entry it cannot read, or whose
/// path leaves the checkout, is left out.
fn entries(data: &[u8]) -> (Option<String>, Vec<File>) {
    let mut branch = None;
    let mut files = Vec::new();
    let mut fields = data.split(|byte| *byte == 0);
    while let Some(entry) = fields.next() {
        let [index, tree, b' ', path @ ..] = entry else {
            continue;
        };
        if (*index, *tree) == (b'#', b'#') {
            branch = Some(branch_name(path));
            continue;
        }
        // A renamed file's old path is a field of its own.
        let old = if [*index, *tree]
            .iter()
            .any(|code| matches!(code, b'R' | b'C'))
        {
            match fields.next() {
                Some(old) if inside(old) => Some(old.to_vec()),
                _ => continue,
            }
        } else {
            None
        };
        if let Some(status) = Status::from_code(*index, *tree).filter(|_| inside(path)) {
            files.push(File {
                path: path.to_vec(),
                old,
                status,
            });
        }
    }
    (branch, files)
}

/// `main...origin/main [ahead 1]`, `No commits yet on main`, `HEAD (no branch)`.
fn branch_name(text: &[u8]) -> String {
    let name = text.strip_prefix(b"No commits yet on ").unwrap_or(text);
    let end = name
        .windows(3)
        .position(|dots| dots == b"...")
        .unwrap_or(name.len());
    text::name(&name[..end])
}

fn inside(path: &[u8]) -> bool {
    !path.is_empty()
        && path.len() <= MAX_PATH
        && path[0] != b'/'
        && !path.split(|byte| *byte == b'/').any(|part| part == b"..")
}

/// How the view names a repository: its path in the space's folder; its own
/// folder's name when it is that folder or holds it.
fn place(folder: &[u8], top: &[u8]) -> String {
    let below = top
        .strip_prefix(folder)
        .and_then(|rest| rest.strip_prefix(b"/"))
        .filter(|rest| !rest.is_empty());
    let own = || top.rsplit(|byte| *byte == b'/').next().unwrap_or(top);
    let name = text::name(below.unwrap_or_else(own));
    if name.is_empty() { "/".into() } else { name }
}

/// A checkout lists another one inside it as an untracked folder. That one is
/// a group of its own already.
fn drop_nested(repos: &mut [Repo]) {
    let tops: Vec<Vec<u8>> = repos.iter().map(|repo| repo.top.clone()).collect();
    for repo in repos {
        repo.files.retain(|file| {
            let Some(folder) = file.path.strip_suffix(b"/") else {
                return true;
            };
            let full = [repo.top.as_slice(), b"/", folder].concat();
            !tops.contains(&full)
        });
    }
}
