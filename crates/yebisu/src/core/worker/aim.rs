//! The pane a command was pressed on (herdr-app #1589). A command waits in
//! the queue while a program ends, a pane closes or another app moves it;
//! the pane that took its place must not be split, zoomed or resized for it.
//!
//! The user's own quick presses still run in order: a split pressed right
//! after a tab switch is for the tab switched to, though the view had not
//! drawn it yet. So the panes the user went through are remembered.
use crate::core::Command;

/// Why an aimed command did not run.
const CHANGED: &str = "This pane changed; try again";
/// More moves than this never wait for one view.
const MOST: usize = 64;

#[derive(Default)]
pub(super) struct Aim {
    /// The pane in use when the last command began.
    from: Option<String>,
    /// That command moves the focus because the user asked for it.
    moving: bool,
    /// The panes the user's own commands went through, the last one last.
    trail: Vec<String>,
}

impl Aim {
    /// The command to run while `focused` is in use, or why it is refused.
    pub(super) fn take(
        &mut self,
        command: Command,
        focused: Option<&str>,
    ) -> Result<Command, &'static str> {
        self.settle(focused);
        let command = match command {
            Command::At { pane, command } => {
                let here = focused == Some(&pane);
                let came =
                    self.trail.last().map(String::as_str) == focused && self.trail.contains(&pane);
                if !here && !came {
                    return Err(CHANGED);
                }
                *command
            }
            command => command,
        };
        self.from = focused.map(str::to_owned);
        self.moving = moves(&command);
        Ok(command)
    }

    /// The last command ran: `focused` is in use now.
    pub(super) fn settle(&mut self, focused: Option<&str>) {
        let from = self.from.take();
        if !std::mem::take(&mut self.moving) || from.as_deref() == focused {
            return;
        }
        let (Some(from), Some(focused)) = (from, focused) else {
            return;
        };
        if self.trail.last() != Some(&from) {
            self.trail = vec![from];
        }
        if self.trail.len() == MOST {
            self.trail.remove(0);
        }
        self.trail.push(focused.to_owned());
    }
}

/// The commands that put another pane in use by the user's own choice.
fn moves(command: &Command) -> bool {
    matches!(
        command,
        Command::SelectTab(_)
            | Command::SelectDocSpace(_)
            | Command::FocusAddress(_)
            | Command::Focus(_)
            | Command::NewTab
            | Command::RunTab(_)
            | Command::Open(_)
            | Command::Split
            | Command::SplitInDirection(_)
    )
}

/// `command` for the pane the view showed as the one in use, when it is one
/// that acts on that pane.
pub(crate) fn aimed(command: Command, live: &crate::live::Live) -> Command {
    let acts = matches!(
        command,
        Command::Split
            | Command::SplitInDirection(_)
            | Command::ToggleZoom
            | Command::Orientation
            | Command::ResizePane(_)
            | Command::MoveDivider { .. }
    );
    let panes = live.surface.iter().flat_map(|surface| &surface.panes);
    match panes.filter(|_| acts).find(|pane| pane.focused) {
        Some(pane) => Command::At {
            pane: pane.pane_id.clone(),
            command: Box::new(command),
        },
        None => command,
    }
}
