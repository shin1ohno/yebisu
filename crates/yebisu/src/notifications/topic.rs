//! What a notification is about, and its text for one or several of it.
use super::Kind;

/// Where the toast is drawn (herdr-app #419).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

impl Corner {
    const ALL: [Self; 4] = [
        Self::BottomRight,
        Self::BottomLeft,
        Self::TopLeft,
        Self::TopRight,
    ];

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::TopLeft => "top-left",
            Self::TopRight => "top-right",
            Self::BottomLeft => "bottom-left",
            Self::BottomRight => "bottom-right",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|corner| corner.key() == key)
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "top left",
            Self::TopRight => "top right",
            Self::BottomLeft => "bottom left",
            Self::BottomRight => "bottom right",
        }
    }

    /// The setting's next choice.
    pub(crate) fn next(self) -> Self {
        let at = Self::ALL.iter().position(|corner| *corner == self);
        let next = at.map_or(0, |at| (at + 1) % Self::ALL.len());
        Self::ALL[next]
    }

    pub(crate) fn top(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopRight)
    }

    pub(crate) fn left(self) -> bool {
        matches!(self, Self::TopLeft | Self::BottomLeft)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Topic {
    NeedsYou,
    Finished,
    Update,
    Custom,
    /// A long command of a Herdr 2 terminal ended (herdr-app #749).
    Command,
}

impl From<Kind> for Topic {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::NeedsAttention => Self::NeedsYou,
            Kind::Finished => Self::Finished,
            Kind::UpdateInstalled => Self::Update,
            Kind::Custom => Self::Custom,
        }
    }
}

impl Topic {
    /// Never a host's text: a system notification leaves the app.
    pub(crate) fn title(self, count: usize) -> String {
        match (self, count) {
            (Self::NeedsYou, 0 | 1) => "Agent needs attention".into(),
            (Self::NeedsYou, _) => format!("{count} agents need attention"),
            (Self::Finished, 0 | 1) => "Agent finished".into(),
            (Self::Finished, _) => format!("{count} agents finished"),
            (Self::Update, _) => "Update installed".into(),
            (Self::Custom, 0 | 1) => "New notification".into(),
            (Self::Custom, _) => format!("{count} new notifications"),
            (Self::Command, 0 | 1) => "Command finished".into(),
            (Self::Command, _) => format!("{count} commands finished"),
        }
    }
}
