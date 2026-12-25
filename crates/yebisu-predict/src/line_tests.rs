//! Shells, commands and their questions on a small terminal. Every leak that
//! was ever found stays here as a case.
use super::*;
use crate::{Mods, Named};
use world::{Shot, control, named, text};

/// A person at a terminal, a tenth of a second away from it.
struct Stage {
    engine: Engine,
    now: Duration,
    shot: Shot,
    name: &'static str,
    /// Herdr 2 tells the program and bracketed paste, Herdr 1 does not.
    told: bool,
    keys: u64,
}

impl Stage {
    fn at(name: &'static str, prompt: &str, bracketed: bool) -> Self {
        let mut stage = Self {
            engine: Engine::new(),
            now: Duration::from_secs(1),
            shot: Shot::empty(),
            name,
            told: true,
            keys: 0,
        };
        stage.shot.bracketed = bracketed;
        stage.print(prompt).wait(900);
        stage
    }

    fn untold(prompt: &str) -> Self {
        let mut stage = Self::at("", "", false);
        stage.told = false;
        stage.print(prompt).wait(900);
        stage
    }

    /// The host draws, and the screen arrives.
    fn print(&mut self, text: &str) -> &mut Self {
        text.chars().for_each(|c| self.shot.put(c));
        let hint = world::hint(self.told, self.name, &self.shot);
        assert!(self.engine.frame(self.now, &self.shot, hint).is_ok());
        self
    }

    /// The host is said to have had every key.
    fn received(&mut self) -> &mut Self {
        self.engine.received(self.now, self.keys);
        self
    }

    fn wait(&mut self, ms: u64) -> &mut Self {
        let until = self.now + Duration::from_millis(ms);
        while let Some(due) = self.engine.deadline().filter(|due| *due <= until) {
            self.engine.tick(due);
        }
        self.now = until;
        self
    }

    fn press(&mut self, key: &Key) -> &mut Self {
        self.keys += 1;
        self.engine.key(self.now, key);
        self.wait(5)
    }

    fn typed(&mut self, typed: &str) -> &mut Self {
        for c in typed.chars() {
            self.press(&text(c));
        }
        self
    }

    fn enter(&mut self) -> &mut Self {
        self.press(&named(Named::Enter))
    }

    /// Types, and the host echoes it a round trip later.
    fn echoed(&mut self, typed: &str) -> &mut Self {
        self.typed(typed).wait(100).print(typed)
    }

    /// The shell runs a line, which prints `output`, and asks again.
    fn runs(&mut self, output: &str, prompt: &str) -> &mut Self {
        self.wait(100);
        self.shot.bracketed = false;
        self.print("\r\n").print(output);
        self.shot.bracketed = true;
        self.print(prompt).wait(300)
    }

    /// The shell runs a line that asks something.
    fn asks(&mut self, question: &str) -> &mut Self {
        self.wait(100);
        self.shot.bracketed = false;
        self.print("\r\n").print(question).wait(300)
    }

    fn drawn(&self) -> String {
        let cells = self.engine.overlay().map(|overlay| &overlay.cells);
        let symbols = cells.into_iter().flatten().map(|cell| cell.symbol.as_str());
        symbols.collect::<String>().trim_end().to_owned()
    }

    fn caret(&self) -> Option<(u16, u16)> {
        self.engine.overlay().and_then(|overlay| overlay.caret)
    }

    #[track_caller]
    fn silent(&mut self, typed: &str) -> &mut Self {
        for c in typed.chars() {
            self.press(&text(c));
            assert_eq!(self.drawn(), "");
            self.wait(120);
            assert_eq!(self.drawn(), "");
        }
        self
    }
}

#[test]
fn a_shells_first_prompt_shows_typing_at_once() {
    for (name, prompt) in [
        ("bash", "$ "),
        ("-zsh", "lab% "),
        ("/usr/bin/fish", "~/demo> "),
    ] {
        let mut stage = Stage::at(name, prompt, true);
        assert_eq!(stage.typed("ls").drawn(), "ls", "{name}");
    }
    // What is not known to echo has to show it first.
    for (name, prompt, bracketed) in [
        ("bash", "$ ", false),
        ("gum", "$ ", true),
        ("bash", "Enter it: ", true),
        ("zsh", "demo ", true),
        ("bash", "", true),
        ("fish", "> ", true),
        ("fish", "read> ", true),
        ("sudo", "$ ", true),
    ] {
        let mut stage = Stage::at(name, prompt, bracketed);
        assert_eq!(stage.typed("ls").drawn(), "", "{name} {prompt}");
    }
    let mut stage = Stage::untold("$ ");
    assert_eq!(stage.typed("ls").drawn(), "");
}

/// The first theme of oh-my-zsh ends its prompt with the directory.
#[test]
fn a_prompt_without_a_sign_is_known_after_an_echo() {
    let mut stage = Stage::at("zsh", "➜  demo ", true);
    stage.echoed("ls").enter().runs("a b\r\n", "➜  demo ");
    assert_eq!(stage.typed("pwd").drawn(), "pwd");
    let mut stage = Stage::at("bash", "demo ", true);
    stage.echoed("ls").enter().runs("a b\r\n", "demo ");
    assert_eq!(stage.typed("pwd").drawn(), "pwd");
    // A question is not a shell's, whatever the name in front.
    let mut stage = Stage::at("bash", "Name: ", true);
    stage.echoed("ls").enter().runs("", "Name: ");
    assert_eq!(stage.typed("pwd").drawn(), "");
}

#[test]
fn a_prompt_in_another_directory_is_the_same_prompt() {
    let mut stage = Stage::at("ssh2", "lab@host:~$ ", true);
    stage.echoed("cd src").enter().runs("", "lab@host:~/src$ ");
    assert_eq!(stage.typed("ls").drawn(), "ls");
    let mut stage = Stage::at("ssh2", "lab@host:~$ ", true);
    stage.echoed("cd src").enter().runs("", "other% ");
    assert_eq!(stage.typed("ls").drawn(), "");
}

/// The recording password-ahead-sudo: after a wrong password the kernel
/// echoes what is typed until sudo asks again.
#[test]
fn the_kernels_echo_is_no_proof() {
    let mut stage = Stage::at("bash", "$ ", true);
    stage
        .echoed("sudo ls")
        .enter()
        .asks("[sudo] password for lab: ");
    stage.silent("one").enter().wait(100);
    stage.print("\r\nSorry, try again.\r\n");
    for c in ["t", "w"] {
        stage.typed(c).wait(100).print(c);
        assert_eq!(stage.drawn(), "");
    }
    stage.silent("ord");
    stage.print("\r\n[sudo] password for lab: ").silent("three");
    assert_eq!(stage.engine.counters().repaired, 0);
}

/// The recordings password-getpass-again and pw-fish-p1: a password that was
/// typed ahead appeared on the next prompt of the shell.
#[test]
fn what_was_typed_ahead_waits_for_the_server() {
    for told in [true, false] {
        let mut stage = Stage::at("bash", "$ ", true);
        stage.told = told;
        stage.echoed("ls").enter().runs("", "$ ");
        stage.echoed("ask").enter().typed("secret");
        assert_eq!(stage.drawn(), "");
        stage.wait(100);
        stage.shot.bracketed = false;
        stage.print("\r\nCode: ").typed("more");
        stage.shot.bracketed = true;
        stage.print("\r\n$ ");
        assert_eq!(stage.drawn(), "");
        // Nor when the user goes on typing on that prompt.
        stage.typed("ls");
        assert_eq!(stage.drawn(), "");
        stage.wait(100).received().wait(400);
        assert_eq!(stage.drawn(), "");
    }
}

/// Where nothing shows, a letter and its Backspace leave the line as it is:
/// that is not the letter's echo.
#[test]
fn a_letter_that_was_erased_is_no_proof() {
    let mut stage = Stage::at("ask", "Enter it: ", true);
    stage.typed("ab").press(&named(Named::Backspace));
    stage
        .press(&named(Named::Backspace))
        .wait(100)
        .received()
        .wait(400);
    assert_eq!(stage.typed("c").drawn(), "");
}

/// `read` asks twice, the second time with the shell's own prompt.
#[test]
fn a_command_that_reads_may_ask_again() {
    for told in [true, false] {
        let mut stage = Stage::at("bash", "$ ", true);
        stage.told = told;
        stage.echoed("ls").enter().runs("", "$ ");
        stage.echoed("read -es a b").enter().asks("Code: ");
        stage.silent("one").enter().runs("", "$ ").silent("two");
    }
}

#[test]
fn a_mask_or_a_blank_is_no_proof() {
    for (typed, shown) in [("*", "*"), ("●", "●"), (" ", " "), ("a", "*")] {
        for bracketed in [true, false] {
            let mut stage = Stage::at("ask", "User name: ", bracketed);
            for _ in 0..3 {
                stage.typed(typed).wait(100).print(shown);
            }
            assert_eq!(stage.typed("b").drawn(), "", "{typed} shown as {shown}");
        }
    }
}

/// The caret stands behind a letter that was typed: the prompt's own.
#[test]
fn a_prompt_that_ends_like_the_password_is_no_proof() {
    let mut stage = Stage::at("bash", "$ ", true);
    stage.echoed("ask").enter().typed("N");
    stage.asks("Enter user PI").print("N").silent("IPN");
}

#[test]
fn a_question_with_the_shells_own_prompt_draws_nothing() {
    let mut stage = Stage::at("bash", "$ ", true);
    stage
        .echoed("read -s x")
        .enter()
        .asks("$ ")
        .silent("hidden");
    // With the shell's own line editor, which says that it reads.
    let mut stage = Stage::at("bash", "$ ", true);
    stage.echoed("ls").enter().runs("", "$ ");
    stage.echoed("read -es -p '$ ' x").enter().runs("", "$ ");
    stage.silent("hidden");
}

/// The shell still completes a word while the submit and a password follow.
#[test]
fn a_submit_that_waits_behind_a_slow_key_hides_what_follows() {
    let mut stage = Stage::at("bash", "$ ", true);
    stage.echoed("sudo sys").press(&named(Named::Tab)).enter();
    stage.wait(60).received().wait(300);
    assert_eq!(stage.typed("secret").drawn(), "");
    stage.wait(100).received().wait(400);
    assert_eq!(stage.typed("more").drawn(), "");
}

/// Control-L moves the prompt: that is not the answer to the submit.
#[test]
fn a_prompt_that_moved_is_not_the_next_prompt() {
    let mut stage = Stage::at("bash", "x\r\ny\r\n$ ", true);
    stage
        .press(&control('l'))
        .typed("sudo s")
        .enter()
        .typed("s");
    stage.wait(100).print("\u{c}$ ");
    stage.typed("ecret");
    stage.print("sudo s").wait(3);
    stage.typed("t");
    assert!(!stage.engine.pending.iter().any(|p| p.drawn && p.number > 8));
}

#[test]
fn prompts_that_name_a_secret_draw_nothing() {
    for question in [
        "Password: ",
        "Passphrase for key '/ssh/id': ",
        "[sudo] lab: ",
        "User PIN> ",
        "API token $ ",
        "Mot de passe de user : ",
    ] {
        for bracketed in [true, false] {
            let mut stage = Stage::at("ask", question, bracketed);
            stage.typed("ab").wait(100).print("ab");
            assert_eq!(stage.typed("c").drawn(), "", "{question}");
        }
    }
    // A directory may have any name.
    let mut stage = Stage::at("bash", "~/token/pin $ ", true);
    assert_eq!(stage.typed("ls").drawn(), "ls");
}

/// The question may be only a program's output, and the echo the kernel's.
#[test]
fn a_question_is_not_a_line_editor() {
    for question in ["User name: ", "Proceed? [y/N] ", "Connecting... ", "> "] {
        let mut stage = Stage::at("install", question, false);
        for c in ["a", "d", "a"] {
            assert_eq!(stage.typed(c).drawn(), "", "{question}");
            stage.wait(100).print(c);
        }
        let mut stage = Stage::untold(question);
        stage.typed("a").wait(100).print("a");
        assert_eq!(stage.typed("d").drawn(), "", "{question}");
    }
}

/// `cat`, or a program that has not asked yet: nobody can tell.
#[test]
fn a_row_without_a_prompt_is_never_trusted() {
    let mut stage = Stage::at("cat", "", false);
    for c in ["a", "b", "c", "d"] {
        assert_eq!(stage.typed(c).drawn(), "");
        stage.wait(100).print(c);
    }
    // Behind the output of a background job the shell still reads.
    let mut stage = Stage::at("bash", "$ ", true);
    stage.echoed("a").print("output\r\n").wait(200);
    // It may print more, so several letters have to show first.
    stage.echoed("b").echoed("c").echoed("d").echoed("e");
    assert_eq!(stage.typed("f").drawn(), "f");
}

#[test]
fn python_and_node_are_known_by_their_own_prompts() {
    let mut stage = Stage::at("python3", ">>> ", true);
    assert_eq!(stage.typed("x").drawn(), "x");
    // With readline nothing tells that it reads: one echo in this run.
    let mut stage = Stage::at("python3", ">>> ", false);
    assert_eq!(stage.typed("x").drawn(), "");
    stage.wait(100).print("x").enter().asks(">>> ");
    assert_eq!(stage.typed("y").drawn(), "y");

    let greeting = "Type \".help\" for more information.\r\n";
    for (greeting, drawn) in [(greeting, "y"), ("What is it?\r\n", "")] {
        let mut stage = Stage::at("node", greeting, false);
        stage.print("> ").wait(300).echoed("x").enter().asks("> ");
        assert_eq!(stage.typed("y").drawn(), drawn);
    }
}

#[test]
fn an_unfinished_command_goes_on_behind_a_plain_prompt() {
    let mut stage = Stage::at("bash", "$ ", true);
    stage.echoed("echo 'a").enter().runs("", "> ");
    assert_eq!(stage.typed("b").drawn(), "b");
    let mut stage = Stage::at("bash", "$ ", true);
    stage.echoed("echo a").enter().runs("", "> ");
    assert_eq!(stage.typed("b").drawn(), "");
}

#[test]
fn a_search_does_not_take_letters_into_the_line() {
    let mut stage = Stage::at("zsh", "lab% ", true);
    stage.echoed("ls").press(&control('r')).wait(100);
    stage.received().wait(300);
    assert_eq!(stage.typed("n").drawn(), "");
}

#[test]
fn a_line_that_grows_past_the_last_row_scrolls_the_screen() {
    let mut stage = Stage::at("bash", "1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n$ ", true);
    let long = "a".repeat(world::COLS - 3);
    stage.echoed(&long).typed("bc");
    let bottom = u16::try_from(world::ROWS).unwrap_or(0) - 1;
    assert_eq!(stage.caret(), Some((1, bottom)));
    let cells = stage.engine.overlay().map(|overlay| overlay.cells.clone());
    let at = |x: u16, y: u16| {
        let mut found = cells
            .iter()
            .flatten()
            .filter(|cell| (cell.x, cell.y) == (x, y));
        found.next().map(|cell| cell.symbol.clone())
    };
    assert_eq!(at(0, 0).as_deref(), Some("2"));
    assert_eq!(at(0, bottom - 1).as_deref(), Some("$"));
    assert_eq!(at(0, bottom).as_deref(), Some("c"));
    // The server's own screen then leaves nothing to draw.
    stage.wait(100).print("bc");
    assert_eq!(stage.drawn(), "");
    assert!(stage.engine.pending.is_empty());
}

#[test]
fn another_size_forgets_the_line() {
    struct Wide(Shot);
    impl Screen for Wide {
        fn size(&self) -> (u16, u16) {
            let (cols, rows) = self.0.size();
            (cols + 6, rows)
        }
        fn cell(&self, x: u16, y: u16) -> Option<crate::Cell<'_>> {
            let inside = x < self.0.size().0;
            inside.then(|| self.0.cell(x, y)).flatten()
        }
        fn cursor(&self) -> Option<crate::Cursor> {
            self.0.cursor()
        }
    }
    let mut stage = Stage::at("bash", "$ ", true);
    stage.typed("ls");
    let wide = Wide(stage.shot.clone());
    let hint = world::hint(true, "bash", &stage.shot);
    assert!(stage.engine.frame(stage.now, &wide, hint).is_ok());
    assert_eq!(stage.drawn(), "");
}

#[test]
fn nothing_that_is_typed_reaches_a_log() {
    let mut stage = Stage::at("bash", "$ ", true);
    let secret = 'ж';
    stage.typed(&secret.to_string().repeat(5));
    let paste = Key::Paste("жж".to_owned());
    let alt = Key::Chord(
        secret,
        Mods {
            alt: true,
            ..Mods::NONE
        },
    );
    stage.press(&paste).press(&alt).press(&named(Named::Enter));
    let told = format!(
        "{:?} {:?} {paste:?} {alt:?}",
        stage.engine,
        stage.engine.overlay()
    );
    assert!(!told.contains(secret), "{told}");
    let error = crate::Error::EmptyScreen { cols: 0, rows: 0 };
    assert!(!format!("{error} {error:?}").contains(secret));
}

/// Without a hint a command may print what looks like a prompt, and the
/// kernel echoes what is typed behind it.
#[test]
fn a_new_prompt_without_a_hint_has_to_come_back_first() {
    let mut stage = Stage::untold("$ ");
    stage.echoed("ab");
    assert_eq!(stage.typed("c").drawn(), "c", "it was there first");
    stage
        .wait(100)
        .print("c")
        .enter()
        .wait(100)
        .print("\r\n% ")
        .wait(300);
    stage.typed("s").wait(100).print("s");
    assert_eq!(stage.typed("e").drawn(), "", "one echo is not enough");
    stage
        .wait(100)
        .print("e")
        .enter()
        .wait(100)
        .print("\r\n% ")
        .wait(300);
    assert_eq!(stage.typed("l").drawn(), "", "a command could ask so");
    stage.wait(100).print("l").typed("s");
    assert_eq!(stage.drawn(), "s", "it asked again");
    stage.wait(100).print("s").enter().wait(100);
    stage.print("\r\n% ").wait(300);
    assert_eq!(stage.typed("l").drawn(), "l", "`ls` asks nothing");
}

/// In tmux bracketed paste says nothing, and its name comes after its screen.
#[test]
fn a_multiplexer_is_read_again_once_it_is_known() {
    let mut stage = Stage::untold("");
    let mut hint = world::hint(true, "", &stage.shot);
    hint.alternate_screen = Some(true);
    let show = |stage: &mut Stage, text: &str, hint| {
        text.chars().for_each(|c| stage.shot.put(c));
        assert!(stage.engine.frame(stage.now, &stage.shot, hint).is_ok());
        stage.wait(200);
    };
    show(&mut stage, "", hint);
    show(&mut stage, "$ ", hint);
    hint.program = Some("tmux: client");
    stage.engine.hint(stage.now, hint);
    stage.typed("a").wait(100);
    show(&mut stage, "a", hint);
    assert_eq!(stage.typed("b").drawn(), "b");
}

/// The Enter that ended a program was read by the shell after all, and so
/// will be the line typed ahead of it.
#[test]
fn an_editor_that_leaves_before_it_shows_the_line_left_for_another() {
    let mut stage = Stage::at("bash", "$ ", true);
    stage.echoed("ask").enter().asks("Code: ");
    stage.enter().typed("ls").enter().wait(100);
    stage.shot.bracketed = true;
    stage.print("\r\n$ ");
    stage.shot.bracketed = false;
    stage.print("\r\n");
    stage.shot.bracketed = true;
    stage.print("$ ");
    assert_eq!(stage.typed("secret").drawn(), "");
}

/// After a short loss of the connection the line stands as it stood, and the
/// user sees it before typing on.
#[test]
fn a_line_that_is_still_there_after_a_detach_goes_on() {
    let mut stage = Stage::at("bash", "$ ", true);
    stage.echoed("ls").typed("x");
    stage.engine.reset(true);
    assert_eq!(stage.drawn(), "");
    assert_eq!(stage.typed("y").drawn(), "", "no screen has come yet");
    stage.engine.reset(true);
    stage.print("").wait(200);
    assert_eq!(stage.typed("a").drawn(), "a");
    // Another program reads there now.
    stage.engine.reset(true);
    stage.shot.bracketed = false;
    stage.print("\r\nCode: ").silent("bc");
}

/// Keys that were sent before the first screen stand for nothing on it.
#[test]
fn a_key_from_before_the_first_screen_is_no_proof() {
    for typed in [" ", "d", "ord"] {
        let mut engine = Engine::new();
        let now = Duration::from_secs(1);
        for c in typed.chars() {
            engine.key(now, &text(c));
        }
        let mut shot = Shot::empty();
        format!("Password{typed}").chars().for_each(|c| shot.put(c));
        for (at, hint) in [Hint::default(), world::hint(true, "vim", &shot)]
            .iter()
            .enumerate()
        {
            let at = now + Duration::from_millis(100 * (at as u64 + 1));
            assert!(engine.frame(at, &shot, *hint).is_ok());
            engine.key(at, &text('x'));
            assert!(engine.overlay().is_none(), "{typed}");
        }
    }
}

/// What came on the line by another way holds back the letters behind it
/// until one of them shows.
#[test]
fn letters_go_on_behind_something_unknown() {
    for (told, trip) in [(true, 100), (false, 100), (true, 30), (false, 30)] {
        let mut stage = Stage::at("", "", told);
        stage.told = told;
        stage.print("$ ").wait(900).typed("x").wait(20).print("x");
        stage.press(&Key::Other).typed("l");
        assert_eq!(stage.drawn(), "", "{told}");
        stage.wait(trip).print("pastedl");
        stage.typed("s");
        stage.wait(trip).print("s").typed("t");
        assert_eq!(stage.drawn(), "t", "{told} {trip}");
    }
}

/// The connection broke, bracketed paste is still on, and what called ssh
/// calls again: the kernel echoes a letter before ssh asks.
#[test]
fn a_connection_that_broke_leaves_no_trust() {
    for name in ["again", "ssh", "bash"] {
        let mut stage = Stage::at(name, "far$ ", true);
        stage.echoed("ls");
        stage
            .print("\r\nclient_loop: send disconnect\r\n")
            .wait(200);
        stage.typed("s").wait(100).print("s").wait(300);
        assert_eq!(stage.typed("e").drawn(), "", "{name}");
        stage.print("\rlab@host's password: ").wait(300);
        stage.silent("cret");
    }
}

/// Behind ssh only a shell's prompt is trusted, and only while its editor
/// says that it reads.
#[test]
fn a_far_shell_is_a_shell_while_it_reads() {
    let mut stage = Stage::at("ssh", "lab@host's password: ", false);
    stage.silent("hunter2").enter();
    stage.shot.bracketed = true;
    stage.print("\r\nfar$ ").wait(500);
    stage.echoed("ls");
    stage.echoed("x").typed("y");
    assert_eq!(stage.drawn(), "y");
    stage.wait(100).print("y").enter();
    stage.asks("far$ ").silent("hunter").enter();
    stage.runs("", "far$ ").echoed("ls").echoed("x").typed("y");
    assert_eq!(stage.drawn(), "y");
}
