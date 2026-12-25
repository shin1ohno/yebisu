//! What follows the prefix: moves that repeat (#53), the resize mode (#950),
//! and pane keys that the focused program gets first (#679, #745).
use super::{tests::parse, *};

const REPEAT_ON: bool = true;

struct Keys {
    prefix: Prefix,
    profile: Profile,
    start: Instant,
    repeat: bool,
    vim: bool,
}

impl Keys {
    fn new(config: &str, repeat: bool) -> Self {
        Self {
            prefix: Prefix::default(),
            profile: parse(&format!("[keys]\n{config}")),
            start: Instant::now(),
            repeat,
            vim: false,
        }
    }

    /// `name` pressed `at` milliseconds after the start.
    fn press(&mut self, name: &str, at: u64) -> Route {
        let vim = self.vim;
        let rules = Rules {
            now: self.start + Duration::from_millis(at),
            repeat: self.repeat,
            program_moves: &|| vim,
        };
        let key = parse_key(name).unwrap_or_else(|| panic!("key {name}"));
        self.prefix
            .route_by(&self.profile, &self.profile, &key, false, &rules)
    }
}

fn runs(command: Command) -> Route {
    Route::Consume(Some(command))
}

#[test]
fn issue_53_a_move_repeats_without_the_prefix() {
    let mut keys = Keys::new("prefix = 'ctrl+b'", REPEAT_ON);
    assert_eq!(keys.press("ctrl+b", 0), Route::Consume(None));
    assert_eq!(keys.press("j", 100), runs(Command::FocusDown));
    // Each one starts the half second again.
    assert_eq!(keys.press("j", 550), runs(Command::FocusDown));
    assert_eq!(keys.press("k", 1000), runs(Command::FocusUp));
    assert_eq!(keys.press("a", 1100), Route::Terminal);
    assert_eq!(keys.press("j", 1150), Route::Terminal, "a ended it");

    for (name, gap) in [("a gap", 600), ("Escape", 50)] {
        keys.press("ctrl+b", 10_000);
        assert_eq!(keys.press("j", 10_010), runs(Command::FocusDown));
        if name == "Escape" {
            assert_eq!(keys.press("escape", 10_030), Route::Terminal);
        }
        assert_eq!(keys.press("j", 10_010 + gap), Route::Terminal, "{name}");
        keys.prefix.clear();
    }
}

#[test]
fn issue_53_only_moves_repeat_and_only_when_chosen() {
    // The binding of the report: spaces, which Herdr leaves unbound.
    let spaces = "prefix = 'ctrl+b'\nnext_workspace = 'prefix+shift+j'";
    let mut keys = Keys::new(spaces, REPEAT_ON);
    keys.press("ctrl+b", 0);
    assert_eq!(keys.press("shift+j", 10), runs(Command::NextWorkspace));
    assert_eq!(keys.press("shift+j", 200), runs(Command::NextWorkspace));
    // The prefix itself starts over; a new tab is made once.
    assert_eq!(keys.press("ctrl+b", 210), Route::Consume(None));
    assert_eq!(keys.press("c", 220), runs(Command::Tab));
    assert_eq!(keys.press("c", 230), Route::Terminal);
    // A binding that does not repeat ends it, as any key does.
    keys.press("ctrl+b", 300);
    assert_eq!(keys.press("n", 310), runs(Command::NextTab));
    assert_eq!(keys.press("c", 320), Route::Terminal);
    assert_eq!(keys.press("n", 330), Route::Terminal);

    let mut once = Keys::new("prefix = 'ctrl+b'", false);
    once.press("ctrl+b", 0);
    assert_eq!(once.press("j", 10), runs(Command::FocusDown));
    assert_eq!(once.press("j", 20), Route::Terminal, "the default");
}

#[test]
fn issue_950_resize_mode_lasts_until_another_key_which_arrives_once() {
    let config = "prefix = 'ctrl+a'\nresize_mode = 'prefix+r'\nnew_tab = ['prefix+c', 'alt+t']";
    let mut keys = Keys::new(config, false);
    assert_eq!(keys.press("ctrl+a", 0), Route::Consume(None));
    assert_eq!(keys.press("r", 10), Route::Consume(None));
    for (at, name, command) in [
        (20, "l", Command::ResizeRight),
        (5_000, "l", Command::ResizeRight),
        (9_000, "h", Command::ResizeLeft),
        (9_010, "up", Command::ResizeUp),
        (9_020, "j", Command::ResizeDown),
    ] {
        assert_eq!(keys.press(name, at), runs(command), "{name}");
    }
    assert_eq!(keys.press("c", 9_100), Route::Terminal);
    assert_eq!(keys.press("l", 9_200), Route::Terminal, "c ended it");

    // The key that ends it still does what it is bound to.
    for (name, route) in [
        ("alt+t", runs(Command::Tab)),
        ("ctrl+a", Route::Consume(None)),
        ("shift+l", Route::Terminal),
        // Herdr's own ways out do only that.
        ("escape", Route::Consume(None)),
        ("enter", Route::Consume(None)),
        ("r", Route::Consume(None)),
    ] {
        keys.prefix.clear();
        keys.press("ctrl+a", 0);
        keys.press("r", 0);
        assert_eq!(keys.press(name, 0), route, "{name}");
        assert_eq!(keys.prefix.mode, None, "{name}");
    }
}

#[test]
fn issue_745_a_direct_pane_key_goes_to_vim_and_elsewhere_moves() {
    let config = "prefix = 'ctrl+b'\nfocus_pane_left = ['ctrl+h', 'prefix+h']\nnew_tab = 'alt+t'\nnext_tab = 'ctrl+l'";
    let mut keys = Keys::new(config, false);
    assert_eq!(keys.press("ctrl+h", 0), runs(Command::FocusLeft));
    keys.vim = true;
    assert_eq!(keys.press("ctrl+h", 0), Route::Terminal);
    // The way out of Vim's edge, and every other binding, stay Herdr's.
    keys.press("ctrl+b", 0);
    assert_eq!(keys.press("h", 0), runs(Command::FocusLeft));
    assert_eq!(keys.press("alt+t", 0), runs(Command::Tab));
    // Vim has no tabs of Herdr's to go to.
    assert_eq!(keys.press("ctrl+l", 0), runs(Command::NextTab));
}

#[test]
fn issue_891_herdrs_agent_and_space_keys_are_read() {
    let mut keys = Keys::new(
        "prefix = 'ctrl+b'\nfocus_agent = 'alt+1..9'\nnext_agent = 'prefix+a'\nswitch_workspace = 'prefix+shift+1..9'",
        false,
    );
    assert_eq!(keys.press("alt+3", 0), runs(Command::AgentNumber(3)));
    keys.press("ctrl+b", 0);
    assert_eq!(keys.press("a", 0), runs(Command::NextAgent));
    keys.press("ctrl+b", 0);
    // As UIKit names Shift+2.
    assert_eq!(keys.press("@", 0), runs(Command::WorkspaceNumber(2)));
    // Unbound until the host's file binds them.
    let mut plain = Keys::new("prefix = 'ctrl+b'", false);
    assert_eq!(plain.press("alt+3", 0), Route::Terminal);
}
