//! A terminal's status without its colour.

/// What a pane, a row or a group of them shows, in the order of AGENTS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mark {
    /// It waits for the person.
    NeedsYou,
    /// It stopped on an error.
    Error,
    /// It is busy.
    Working,
    /// It finished since the person last looked.
    Done,
    /// It has nothing to do.
    Idle,
    /// An agent whose status is not known.
    #[default]
    Unknown,
    /// A plain shell: it never sends a status.
    NoStatus,
}

impl Mark {
    /// Every mark, the most urgent one first.
    pub const ALL: [Self; 7] = [
        Self::NeedsYou,
        Self::Error,
        Self::Working,
        Self::Done,
        Self::Idle,
        Self::Unknown,
        Self::NoStatus,
    ];

    /// The mark's place in AGENTS: 0 is the most urgent.
    pub const fn rank(self) -> u8 {
        match self {
            Self::NeedsYou => 0,
            Self::Error => 1,
            Self::Working => 2,
            Self::Done => 3,
            Self::Idle => 4,
            Self::Unknown => 5,
            Self::NoStatus => 6,
        }
    }

    /// The more urgent of two marks.
    pub const fn or(self, other: Self) -> Self {
        if other.rank() < self.rank() {
            other
        } else {
            self
        }
    }

    /// The most urgent of `marks`; `NoStatus` when there are none.
    pub fn most_urgent(marks: impl IntoIterator<Item = Self>) -> Self {
        marks.into_iter().fold(Self::NoStatus, Self::or)
    }

    /// The words after "pane 2" for a mark a person acts on, else `None`.
    pub const fn spoken(self) -> Option<&'static str> {
        match self {
            Self::NeedsYou => Some("needs you"),
            Self::Error => Some("has an error"),
            Self::Done => Some("is done"),
            Self::Working | Self::Idle | Self::Unknown | Self::NoStatus => None,
        }
    }
}
