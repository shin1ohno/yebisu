//! What a practised user knows: which control does what, and which words mean
//! what. Knowing is not seeing: a control must still be on the screen, large
//! enough and uncovered, before the mind can use it.
//!
//! To teach the mind a new control, add one line to `CONTROLS` with the start
//! of its debug selector. The longest start that fits wins; what follows it
//! names the owner (`<host>-<pane>`, a key, an index) and is used only to tell
//! whether two controls belong together, never to learn who is meant.
use crate::ux_lab::goal::State;

/// What a tap on a control does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Does {
    /// Opens the agent it names.
    Agent,
    /// Opens the waiting agent it names, and shows its question.
    Card,
    /// Sends the option on its label to the agent of the card around it.
    AnswerCard,
    /// Sends the option on its label to the agent shown in the terminal.
    AnswerShown,
    /// Writes to the agent shown, or to the agent of the card around it.
    Reply,
    /// Opens the agent that waits next.
    Next,
    /// Opens the list of waiting agents.
    ShowWaiting,
    /// Puts the waiting agents aside and shows the terminal.
    PutAside,
    /// Opens the space it names, at the tab it showed last.
    Space,
    Host,
    /// Folds or unfolds a host's spaces; reconnects a lost host.
    Fold,
    /// Shows a tab.
    Tab,
    /// Shows one pane of the tab.
    Pane,
    /// Opens or closes the list of hosts and agents.
    List,
    CloseList,
    /// Opens a search for agents and spaces.
    Search,
    SearchField,
    ClearSearch,
    /// Opens the agent shown before.
    Back,
    /// The name of the agent shown, above its terminal.
    Title,
    /// Opens the summary of what happened since the last look.
    Digest,
    /// Marks that summary as read.
    Seen,
    NewSpace,
    /// Splits the shown tab.
    Split,
    /// Opens the menu of rarer actions.
    More,
    /// One action of an open menu, told by its words.
    MenuItem,
    /// Shows or hides the software keyboard.
    Keyboard,
    /// The terminal itself: a tap gives it the keyboard.
    Terminal,
    Reconnect,
    /// Acts on selected text or a link.
    Edit,
    /// Ends what was begun, such as a selection.
    Cancel,
    /// Closes, ends or deletes something: never tapped on the way.
    Harm,
    /// Shows the whole question of the card around it.
    Whole,
    /// One of the agents of a card that several share: leaves it out.
    Member,
    /// Ends such a card: each of its agents asks for itself.
    OneByOne,
    /// Takes an answer back that is not sent yet.
    Undo,
    /// Closes a page that no goal here needs, opened by a finger gone astray.
    Leave,
    /// A part of the control around it that does the same.
    Part,
    /// Known, and of no use for any goal here.
    Other,
}

/// Starts of debug selectors, sorted.
const CONTROLS: &[(&str, Does)] = &[
    // keep-sorted start
    ("agent-back", Does::Back),
    ("attention-answer-", Does::AnswerCard),
    ("attention-apart-", Does::OneByOne),
    ("attention-card-", Does::Card),
    ("attention-close", Does::PutAside),
    ("attention-later", Does::Other),
    ("attention-member-", Does::Member),
    ("attention-more-", Does::Whole),
    ("attention-next", Does::Next),
    ("attention-reply-", Does::Other),
    ("attention-undo-", Does::Undo),
    ("attention-words", Does::Part),
    ("digest-close", Does::PutAside),
    ("digest-next", Does::Next),
    ("digest-open-", Does::Agent),
    ("digest-reconnect-", Does::Reconnect),
    ("digest-seen", Does::Seen),
    ("digest-show", Does::Digest),
    ("edit-bar-", Does::Edit),
    ("edit-bar-cancel", Does::Cancel),
    ("filter-clear", Does::ClearSearch),
    ("finder-backdrop", Does::Other),
    ("finder-close", Does::ClearSearch),
    ("finder-field", Does::SearchField),
    ("finder-host-", Does::Host),
    ("finder-open", Does::Search),
    ("finder-row-", Does::Agent),
    ("finder-space-", Does::Space),
    ("forward-close", Does::Leave),
    ("host-title", Does::Host),
    ("hosts-close", Does::Leave),
    ("new-space-", Does::MenuItem),
    ("pad-answer-", Does::AnswerShown),
    ("pad-keyboard", Does::Keyboard),
    ("pad-reply", Does::Reply),
    ("palette-close", Does::Leave),
    ("pane-close", Does::Harm),
    ("pane-next", Does::Next),
    ("pane-resize", Does::Other),
    ("pane-title", Does::Title),
    ("panes-close", Does::Leave),
    ("rail-item-", Does::Agent),
    ("search-cancel", Does::ClearSearch),
    ("search-clear", Does::ClearSearch),
    ("search-field", Does::SearchField),
    ("search-outside", Does::Other),
    ("search-result-", Does::Agent),
    ("settings-close", Does::Leave),
    ("shell-compact-backdrop", Does::CloseList),
    ("shell-compact-close-menu", Does::CloseList),
    ("shell-compact-menu", Does::List),
    ("shell-compact-more", Does::More),
    ("shell-compact-tab-", Does::Tab),
    ("shell-compact-tab-switcher", Does::Other),
    ("shell-footer-hosts", Does::Other),
    ("shell-footer-new-space", Does::NewSpace),
    ("shell-footer-settings", Does::Other),
    ("shell-more", Does::More),
    ("shell-new-tab", Does::Other),
    ("shell-overflow-item-", Does::MenuItem),
    ("shell-overflow-item-Close", Does::Harm),
    ("shell-pane-dot-", Does::Pane),
    ("shell-sidebar-toggle", Does::List),
    ("shell-split", Does::Split),
    ("shell-status-reconnect", Does::Reconnect),
    ("shell-tab-body-", Does::Tab),
    ("shell-tab-close-", Does::Harm),
    ("sidebar-agent-", Does::Agent),
    ("sidebar-chevron-", Does::Fold),
    ("sidebar-core-agent-", Does::Agent),
    ("sidebar-core-space-", Does::Space),
    ("sidebar-host-", Does::Host),
    ("sidebar-hosts-line", Does::Fold),
    ("sidebar-lost-", Does::Other),
    ("sidebar-need-", Does::Fold),
    ("sidebar-search", Does::Search),
    ("sidebar-space-", Does::Space),
    ("sidebar-space-name-", Does::Space),
    ("stale-reconnect", Does::Reconnect),
    ("terminal-input", Does::Terminal),
    ("url-card-", Does::Edit),
    ("waiting-count", Does::ShowWaiting),
    ("waiting-list-close", Does::PutAside),
    ("waiting-row-", Does::Card),
    // keep-sorted end
];

/// What the control does, and whose it is.
pub(crate) fn does(name: &str) -> (Does, &str) {
    CONTROLS
        .iter()
        .filter(|(start, _)| name.starts_with(start))
        .max_by_key(|(start, _)| start.len())
        .map_or((Does::Other, name), |(start, does)| {
            (*does, &name[start.len()..])
        })
}

/// Whether a tap on `hit` did what a tap on `meant` would have done.
pub(crate) fn same_effect(hit: &str, meant: &str) -> bool {
    let (a, b) = (does(hit), does(meant));
    hit == meant || (a == b && a.0 != Does::Other)
}

/// Words with which the app names an agent's state.
const STATES: &[(&str, State)] = &[
    // keep-sorted start
    ("asks", State::Waiting),
    ("blocked", State::Waiting),
    ("done", State::Finished),
    ("error", State::Failed),
    ("failed", State::Failed),
    ("finished", State::Finished),
    ("needs you", State::Waiting),
    ("waiting", State::Waiting),
    ("working", State::Working),
    ("失敗", State::Failed),
    ("完了", State::Finished),
    ("待っています", State::Waiting),
    ("返事待ち", State::Waiting),
    // keep-sorted end
];

/// The state a text of its own names, such as a badge.
pub(crate) fn state_word(text: &str) -> Option<State> {
    let text = text.trim().to_lowercase();
    let found = STATES.iter().find(|(word, _)| *word == text);
    found.map(|(_, state)| *state)
}

/// The state named somewhere in a longer text ("3 waiting", "task 5 · Needs
/// you"), as whole words.
pub(crate) fn state_in(text: &str) -> Option<State> {
    let text = text.to_lowercase();
    STATES
        .iter()
        .filter(|(word, _)| {
            text.match_indices(word).any(|(at, _)| {
                let letter = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
                !letter(text[..at].chars().next_back())
                    && !letter(text[at + word.len()..].chars().next())
            })
        })
        .max_by_key(|(word, _)| word.len())
        .map(|(_, state)| *state)
}

/// Whether a text says that somebody waits for the user, and does not say
/// that nobody does. "Needs you first" names the order of a list.
pub(crate) fn calls(text: &str) -> bool {
    if text.trim().eq_ignore_ascii_case("needs you first") {
        return false;
    }
    let none = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| ["0", "no", "none", "nobody"].contains(&word.to_lowercase().as_str()));
    state_in(text) == Some(State::Waiting) && !none
}

/// What the programs say in the same words every time, and this app on its
/// cards: a daily user has met it a thousand times and recognises it at a
/// glance; only what stands beside it is read. From `face.rs` and
/// `tasks/questions.rs`, which follow the programs themselves, and the same
/// for every design.
pub(crate) const FIXED: &[&str] = &[
    // keep-sorted start
    "agents ask this",
    "Allow execution of [Shell]",
    "Allow for this session",
    "Allow once",
    "Apply proposed file edits",
    "Apply this change",
    "Ask me later",
    "Bash command",
    "Claude needs your permission to use",
    "Description:",
    "Destination:",
    "Do you want to make this edit to",
    "Do you want to proceed",
    "Edit file",
    "Edit",
    "enter to select",
    "Environment: local",
    "esc to cancel",
    "Here is Claude's plan:",
    "No, and tell Claude what to do differently",
    "No, and tell Codex what to do differently",
    "No, suggest changes",
    "One by one",
    "Open to reply",
    "Press enter to confirm or esc to cancel",
    "Ready to code",
    "Reason:",
    "Run in",
    "Run",
    "Runs in",
    "Show all to answer",
    "tab to amend",
    "Tell Claude what to change",
    "This command changes directory before running a version-control command, which can pick up \
     untrusted hooks or repository configuration from the target directory. Approve only if you \
     trust it.",
    "to navigate",
    "Type something else",
    "Would you like to make the following edits",
    "Would you like to proceed",
    "Would you like to run the following command",
    "Yes, and switch to auto mode · auto mode handles these prompts for you",
    "Yes, and use auto mode",
    "Yes, manually approve edits",
    // keep-sorted end
];

/// What a reader has to do with some lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reading {
    /// The fixed texts met in them, each once, and what of it stands there.
    pub(crate) known: Vec<(&'static str, String)>,
    /// What is left of each line; empty when nothing is.
    pub(crate) fresh: Vec<String>,
}

/// A word without the signs around it, in small letters; a colon stays, as
/// it makes a word a label.
fn core_of(word: &str) -> String {
    let inner = word.trim_matches(|c: char| !c.is_alphanumeric());
    let colon = if word.ends_with(':') && !inner.is_empty() {
        ":"
    } else {
        ""
    };
    inner.to_lowercase().replace('’', "'") + colon
}

/// "❯ 2. Yes" without the mark and the number, which the hand needs and the
/// eye finds by its place.
fn without_number(line: &str) -> &str {
    let text = line.trim_start_matches(|c: char| !c.is_alphanumeric());
    let rest = text.trim_start_matches(|c: char| c.is_ascii_digit());
    if rest.len() == text.len() {
        return line;
    }
    rest.strip_prefix(". ").unwrap_or(line)
}

/// Parts `lines` into fixed text and what has to be read. A fixed text can go
/// over several lines; of a long one three words that follow each other, or a
/// whole line, are enough to know it by. Lines without a letter or a digit,
/// such as the edge of a box, are seen and not read.
pub(crate) fn parted(lines: &[&str]) -> Reading {
    /// Words that tell a longer text.
    const ENOUGH: usize = 3;
    let mut words: Vec<(usize, &str, String)> = Vec::new();
    for (line, text) in lines.iter().enumerate() {
        let text = without_number(text);
        let cores = text.split_whitespace().map(|w| (line, w, core_of(w)));
        words.extend(cores.filter(|(_, _, core)| !core.is_empty()));
    }
    let mut reading = Reading {
        known: Vec::new(),
        fresh: vec![String::new(); lines.len()],
    };
    let starts_line = |at: usize| at == 0 || words[at - 1].0 != words[at].0;
    let ends_line = |at: usize| at + 1 == words.len() || words[at + 1].0 != words[at].0;
    let mut at = 0;
    while at < words.len() {
        let met = FIXED.iter().filter_map(|text| {
            let fixed: Vec<String> = text.split_whitespace().map(core_of).collect();
            let fixed: Vec<&String> = fixed.iter().filter(|core| !core.is_empty()).collect();
            // The longest run of words from here on that stands in this text.
            let run = (0..fixed.len()).map(|from| {
                let pairs = fixed[from..].iter().zip(&words[at..]);
                pairs.take_while(|(a, b)| ***a == b.2).count()
            });
            let run = run.max().filter(|run| *run > 0)?;
            let whole_line = starts_line(at) && ends_line(at + run - 1);
            let all = run == fixed.len();
            let label = run > 1 || text.ends_with(':');
            let met = run >= ENOUGH || (all && (label || whole_line)) || (run > 1 && whole_line);
            met.then_some((run, *text))
        });
        let Some((run, text)) = met.max_by_key(|(run, _)| *run) else {
            let (line, word, _) = &words[at];
            let rest = &mut reading.fresh[*line];
            if !rest.is_empty() {
                rest.push(' ');
            }
            rest.push_str(word);
            at += 1;
            continue;
        };
        let shown: Vec<&str> = words[at..at + run].iter().map(|w| w.1).collect();
        let shown = shown.join(" ");
        match reading.known.iter_mut().find(|(known, _)| *known == text) {
            Some((_, more)) => {
                more.push(' ');
                more.push_str(&shown);
            }
            None => reading.known.push((text, shown)),
        }
        at += run;
    }
    reading
}
