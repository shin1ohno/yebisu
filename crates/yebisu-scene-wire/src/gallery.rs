//! The gallery part of `CONTROL`: what the client asks of the gallery on the
//! host and what it hears. All texts of the host are untrusted and shown as
//! plain text only.

use serde::{Deserialize, Serialize};

use crate::{
    Result,
    error::at_most,
    limits::{MAX_GALLERY_PAGE, MAX_GALLERY_ROWS},
};

/// What the client asks of the gallery on the host.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum GalleryAsk {
    List {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<GalleryKind>,
        #[serde(default)]
        query: String,
        #[serde(default)]
        installed: bool,
        #[serde(default)]
        offset: u32,
        limit: u16,
    },
    /// Fetches the files of an entry, runs nothing, and says what they do.
    Details {
        key: String,
    },
    /// Installs or updates. Without an approval of exactly this content the
    /// answer is `approval` and nothing of the entry is loaded.
    Install {
        key: String,
    },
    /// The person read the `approval` with this hash and lets the content run.
    /// Installs it; other content than this is asked for again.
    Approve {
        key: String,
        hash: String,
    },
    /// Shows an installed entry, by the way at this place of `ways`.
    Open {
        key: String,
        #[serde(default)]
        way: u16,
    },
    Close {
        key: String,
    },
    Remove {
        key: String,
    },
    /// Ends the code of an entry and does not load it again until `start`; it
    /// stays installed. Without a key this counts for all entries.
    Stop {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
    },
    Start {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
    },
    #[serde(other)]
    Unknown,
}

/// The last answer to a request is any but `progress`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum GalleryAnswer {
    List {
        total: u32,
        offset: u32,
        items: Vec<GalleryItem>,
        /// Whether `stop` without a key is in force.
        #[serde(default, skip_serializing_if = "is_false")]
        stopped: bool,
        /// When the index was made, if the host could not ask for a newer one.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        stale: String,
    },
    Details {
        item: GalleryItem,
        text: String,
        /// What it asks for, in words, before anything is installed.
        needs: Vec<String>,
        #[serde(default)]
        facts: Box<GalleryFacts>,
    },
    /// The person has to approve this content first. The client shows all of
    /// it and answers `approve` with the hash of `facts`.
    Approval {
        item: GalleryItem,
        /// What approving means, in words.
        statement: String,
        needs: Vec<String>,
        #[serde(default)]
        facts: Box<GalleryFacts>,
    },
    /// Still working; `text` says on what.
    Progress {
        text: String,
    },
    Done {
        item: GalleryItem,
        /// The ways to open it, the best first.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        ways: Vec<String>,
        /// What the person should know, such as a key that was taken.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        notes: Vec<String>,
    },
    /// Answers `stop` and `start` without a key.
    All {
        stopped: bool,
    },
    Failed {
        text: String,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GalleryKind {
    #[default]
    Mod,
    Layout,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GalleryItem {
    /// The host's name for the entry, used in requests.
    pub key: String,
    pub kind: GalleryKind,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub installed: bool,
    #[serde(default)]
    pub open: bool,
    /// Installed, but not loaded.
    #[serde(default, skip_serializing_if = "is_false")]
    pub stopped: bool,
    /// The gallery has other files than the ones installed.
    #[serde(default, skip_serializing_if = "is_false")]
    pub update: bool,
    /// Its folder in its author's repository; `owner/repository/folder`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub place: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub stars: u32,
    /// What came of the host's last try, if it made one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tried: String,
}

/// What reading the files of an entry tells. The code can do more than this:
/// it has the full power of the host's user.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GalleryFacts {
    /// Of everything that would be installed, parts by others included.
    pub hash: String,
    /// Where the files come from, with the commit.
    pub source: String,
    pub licence: String,
    /// Programs its code starts.
    pub runs: Vec<String>,
    /// Hosts its code names.
    pub hosts: Vec<String>,
    pub writes_files: bool,
    /// Programs it wants on the host.
    pub tools: Vec<GalleryTool>,
    /// What the host does once, before the entry first opens, in this order. The
    /// approval is for these too.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<GalleryStep>,
    /// What only the person can do, in the words of its documents: an account, a key.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub yours: Vec<String>,
    /// What its documents ask for and the host leaves out, each with the reason.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<String>,
    /// Parts that come from other repositories.
    pub others: Vec<String>,
    pub notes: Vec<String>,
    /// The person approved exactly this content before.
    pub approved: bool,
    /// A picture of it: a file of the host, to `fetch`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub picture: String,
}

/// Something an entry needs beside its files. The host does it as its user, with a time
/// limit and a log. In an `approval` no text here is cut but the title and the reasons.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GalleryStep {
    /// What it does, in words.
    pub title: String,
    pub why: String,
    /// The whole text that a shell of the host runs; empty if nothing runs.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub command: String,
    /// The folder it runs in, in words.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub folder: String,
    /// The file it makes or changes.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub file: String,
    /// How a file of the person changes, or what comes into an agent's settings: lines
    /// that start with `-` go and lines that start with `+` come. An update also shows
    /// how this differs from what the installed version has there. Empty for another file
    /// that is new.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub difference: String,
    pub state: GalleryStepState,
    /// What came of it: why it failed, and the end of what it said. On the card already
    /// where the host will not do it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub outcome: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GalleryStepState {
    /// Not done yet, or taken away since. On the card of content that nobody approved yet
    /// all steps wait, with what they change of the person's.
    #[default]
    Waiting,
    /// For this very content, and it lies there now: what another version has in the same
    /// place does not count.
    Done,
    /// The entry opens all the same.
    Failed,
    /// The content is approved, and this change to a file of the person is not: a script
    /// that ran wants it, or something else lies there by now. It changes when the person
    /// approves that.
    Asks,
    #[serde(other)]
    Unknown,
}

/// A program that an entry wants on the host. The host never installs it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GalleryTool {
    pub name: String,
    /// The command that installs it: the one of this host's package manager if the
    /// host knows it, or that of the entry's documents, as it stands there.
    pub command: String,
    pub missing: bool,
}

fn is_false(value: &bool) -> bool {
    !value
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

impl GalleryAsk {
    pub(crate) fn check(&self) -> Result<()> {
        match self {
            Self::List { limit, .. } => {
                at_most("gallery page", (*limit).into(), MAX_GALLERY_PAGE.into())
            }
            _ => Ok(()),
        }
    }
}

impl GalleryAnswer {
    pub(crate) fn check(&self) -> Result<()> {
        let rows = |lists: &[usize]| {
            lists
                .iter()
                .try_for_each(|length| at_most("gallery rows", *length, MAX_GALLERY_ROWS))
        };
        match self {
            Self::List { items, .. } => {
                at_most("gallery page", items.len(), MAX_GALLERY_PAGE.into())
            }
            Self::Details { needs, facts, .. } | Self::Approval { needs, facts, .. } => rows(&[
                needs.len(),
                facts.runs.len(),
                facts.hosts.len(),
                facts.tools.len(),
                facts.others.len(),
                facts.notes.len(),
                facts.steps.len(),
                facts.yours.len(),
                facts.left_out.len(),
            ]),
            Self::Done { ways, notes, .. } => rows(&[ways.len(), notes.len()]),
            _ => Ok(()),
        }
    }
}
