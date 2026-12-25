//! The app and the host as the person sees them: what is open, which terminal
//! is drawn, what was asked of the host. Both versions of the input code run
//! against the same model, so the place that shows the cursor is decided
//! here and by neither of them.

use crate::step::Tongue;

/// A surface over the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Surface {
    Find,
    Palette,
    Search,
    Hosts,
    Forward,
    NewSpace,
    Rename,
    Settings,
}

impl Surface {
    pub const ALL: [Self; 8] = [
        Self::Find,
        Self::Palette,
        Self::Search,
        Self::Hosts,
        Self::Forward,
        Self::NewSpace,
        Self::Rename,
        Self::Settings,
    ];
    pub const fn name(self) -> &'static str {
        match self {
            Self::Find => "find",
            Self::Palette => "palette",
            Self::Search => "search",
            Self::Hosts => "hosts",
            Self::Forward => "forward",
            Self::NewSpace => "new-space",
            Self::Rename => "rename",
            Self::Settings => "settings",
        }
    }
    /// How many text fields it has.
    pub const fn fields(self) -> u8 {
        match self {
            Self::NewSpace => 0,
            Self::Hosts => 2,
            _ => 1,
        }
    }
    /// Whether the first field has the cursor when it opens; otherwise a tap
    /// puts it there.
    pub const fn starts_with_cursor(self) -> bool {
        !matches!(self, Self::NewSpace | Self::Settings)
    }
    /// Whether an app shortcut opens it.
    pub const fn has_shortcut(self) -> bool {
        matches!(self, Self::Find | Self::Palette | Self::Settings)
    }
    /// Whether Return closes it.
    pub const fn return_closes(self) -> bool {
        matches!(
            self,
            Self::Palette | Self::Search | Self::Forward | Self::Rename
        )
    }
    pub const fn digits(self) -> bool {
        matches!(self, Self::Forward)
    }
    /// Whether a job can hold its fields.
    pub const fn has_a_job(self) -> bool {
        matches!(self, Self::Hosts)
    }
    /// Whether `field` opens with text (`field_opens_with` of the app), and
    /// then whether that is selected. The first field of the host form is left
    /// empty here, to have one of each kind side by side.
    pub const fn opens_with(self, field: u8) -> Option<bool> {
        match (self, field) {
            (Self::Search, _) | (Self::Hosts, 1) => Some(false),
            (Self::Rename, _) => Some(true),
            _ => None,
        }
    }
}

/// A terminal of one connection. `link` tells apart connections to the same
/// host; it alternates, which is enough because everything typed for a dead
/// connection is gone before the one after the next exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Term {
    pub name: Name,
    pub link: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Name {
    /// Two tabs of the host.
    A,
    B,
    /// A popup the program opened over the tab.
    Popup,
    /// A tab of another host.
    Other,
}

/// Where a character is to appear.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Spot {
    Terminal(Term),
    /// The terminal a switch leads to.
    Switch(Term),
    Field(Surface, u8),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Open {
    pub surface: Surface,
    /// The field with the cursor.
    pub cursor: Option<u8>,
}

/// What the host has shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Link {
    Down,
    /// Connected, no frame yet.
    Dialed,
    Up,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct App {
    pub open: Vec<Open>,
    pub link: Link,
    pub generation: bool,
    /// The terminal the drawn frame shows.
    pub shown: Name,
    pub popup: bool,
    /// A switch the person asked for: where to.
    pub asked: Option<Name>,
    /// The switch asked for before that one, not answered yet either.
    pub older: Option<Name>,
    /// The host said the focus moved but its frame has not come, or the size
    /// it was drawn for is not the window's yet.
    pub waiting: bool,
    /// The program asked for key releases.
    pub report_all: bool,
    /// It did at some time.
    pub reported: bool,
    /// The person's setting: Option is Alt for a program.
    pub option_is_alt: bool,
    /// The person's setting: Command is Control for a program.
    pub command_is_control: bool,
    /// The language of the input source that composes.
    pub tongue: Tongue,
    /// A job works with the text of the host form, whose fields take none
    /// until it is done.
    pub busy: bool,
    /// Some fields hold text when they open.
    pub filled: bool,
    /// A hardware keyboard is attached.
    pub hardware: bool,
    /// An in-app menu, which takes no keys.
    pub menu: bool,
    pub background: bool,
    /// The window has no room for the terminal beside a software keyboard.
    pub tight: bool,
    /// It has none now: the terminal is there and not drawn.
    pub small: bool,
}

impl Default for App {
    fn default() -> Self {
        Self {
            open: Vec::new(),
            link: Link::Up,
            generation: false,
            shown: Name::A,
            popup: false,
            asked: None,
            older: None,
            waiting: false,
            report_all: false,
            reported: false,
            option_is_alt: false,
            command_is_control: false,
            tongue: Tongue::Japanese,
            busy: false,
            filled: false,
            hardware: true,
            menu: false,
            background: false,
            tight: false,
            small: false,
        }
    }
}

impl App {
    pub fn term(&self, name: Name) -> Term {
        Term {
            name,
            link: self.generation,
        }
    }
    /// The terminal the frame shows the cursor in.
    pub fn front(&self) -> Option<Term> {
        (self.link == Link::Up)
            .then(|| self.term(if self.popup { Name::Popup } else { self.shown }))
    }
    /// Whether input can still be handed to `term`.
    pub fn alive(&self, term: Term) -> bool {
        self.link == Link::Up
            && term.link == self.generation
            && match term.name {
                Name::Popup => self.popup,
                Name::Other => self.shown == Name::Other,
                Name::A | Name::B => self.shown != Name::Other,
            }
    }
    pub fn top(&self) -> Option<&Open> {
        self.open.last()
    }
    pub fn is_open(&self, surface: Surface) -> bool {
        self.open.iter().any(|open| open.surface == surface)
    }

    /// Whether a job holds the fields of `surface`.
    pub fn is_held(&self, surface: Surface) -> bool {
        self.busy && surface.has_a_job()
    }

    /// The place that shows the cursor.
    pub fn cursor(&self) -> Option<Spot> {
        if let Some(top) = self.top() {
            return top.cursor.map(|field| Spot::Field(top.surface, field));
        }
        if self.small {
            return None;
        }
        if let (Link::Up, Some(to)) = (self.link, self.asked) {
            return Some(Spot::Switch(self.term(to)));
        }
        self.front().map(Spot::Terminal)
    }

    /// Whether a character for `spot` can still arrive there.
    pub fn exists(&self, spot: Spot) -> bool {
        match spot {
            Spot::Terminal(term) => self.alive(term),
            Spot::Switch(term) => {
                self.link == Link::Up
                    && term.link == self.generation
                    && [self.asked, self.older].contains(&Some(term.name))
            }
            Spot::Field(surface, _) => self.is_open(surface),
        }
    }
}
