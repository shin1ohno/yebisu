//! What real shells draw, read as the pane shows it. The streams of bash
//! 5.2, zsh 5.9 and fish 3.7 were recorded in a 60 x 12 pty on 2026-12-25.
use super::*;
use sheprd_client::protocol::{PaneSurfacePane, PaneSurfaceScrollMetrics, SurfaceRect};
use sheprd_terminal::{Damage, Emulator, Size};

const COLS: u16 = 60;
const ROWS: u16 = 12;

const BASH: &str = "\x1b[?2004huser@host:/tmp# ";
const BASH_CTRL_C: &str = "^C\x1b[?2004l\r\x1b[?2004h\x1b[?2004l\r\r\n\x1b[?2004huser@host:/tmp# ";
/// zsh with `PS1='%n@%m %~ %# '` and a grey `RPROMPT`, after its new-line mark.
const ZSH: &str = "\x1b[0m\x1b[27m\x1b[24m\x1b[Jroot@vm /tmp # \x1b[K\x1b[34C\x1b[90mmain 12:34\x1b[39m\x1b[44D\x1b[?2004h";
/// zsh with the prompt of oh-my-zsh's robbyrussell, which nothing ends.
const ROBBY: &str = "\x1b[0m\x1b[27m\x1b[24m\x1b[J\x1b[1m\x1b[32m\u{279c} \x1b[39m\x1b[0m \x1b[36m/tmp\x1b[39m \x1b[K\x1b[?2004h";
/// What zsh sends before its next prompt; its Ctrl-C shows no `^C`.
const ZSH_NEXT: &str = "\x1b[?2004l\r\r\n\x1b[1m\x1b[7m#\x1b[27m\x1b[1m\x1b[0m                                                           \r \r\r";
const STARSHIP: &str =
    "\r\n\x1b[36m~/src\x1b[39m on main\r\n\x1b[32m\u{276f}\x1b[39m \x1b[K\x1b[?2004h";
const FISH: &str = "\x1b[?2004h\x1b]0;/tmp\x07\x1b[30m\x1b(B\x1b[m\r\x1b[92mroot\x1b(B\x1b[m@\x1b(B\x1b[mvm\x1b(B\x1b[m \x1b[31m/tmp\x1b(B\x1b[m\x1b(B\x1b[m# \x1b[K\r\x1b[14C";
/// `ec` typed, and fish suggests `echo hi`.
const FISH_SUGGESTS: &str = "ec\r\x1b[16C\x1b[90mho hi\x1b[30m\x1b(B\x1b[m\r\x1b[16C\x08\x08\x1b[91mec\x1b[90mho hi\x1b[30m\x1b(B\x1b[m\r\x1b[16C";
const FISH_CTRL_C: &str = "\x1b[C\x1b[C\x1b[K\r\x1b[16C\x1b[7m^C\x1b[30m\x1b(B\x1b[m\r\n\x1b[2m\u{23ce}\x1b(B\x1b[m                                                           \r\u{23ce} \r\x1b[K\x1b[92mroot\x1b(B\x1b[m@\x1b(B\x1b[mvm\x1b(B\x1b[m \x1b[31m/tmp\x1b(B\x1b[m\x1b(B\x1b[m# \x1b[K\r\x1b[14C";

/// The one pane of a terminal that printed `parts`.
fn surface(parts: &[&str]) -> PaneSurfaceFrame {
    tall(ROWS, parts)
}

fn tall(rows: u16, parts: &[&str]) -> PaneSurfaceFrame {
    let size = Size::new(COLS, rows).unwrap_or_else(|e| panic!("size: {e}"));
    let mut emulator = Emulator::new(size, 100);
    for part in parts {
        emulator.feed(part.as_bytes());
    }
    let metrics = emulator.scroll_metrics();
    let Damage::Full(frame) = emulator.take_damage() else {
        panic!("the first frame is a whole one");
    };
    let rect = SurfaceRect {
        x: 0,
        y: 0,
        width: COLS,
        height: rows,
    };
    PaneSurfaceFrame {
        boot_id: "core-1".into(),
        projection_revision: 1,
        surface_revision: 1,
        frame,
        panes: vec![PaneSurfacePane {
            pane_id: "p".into(),
            content_revision: 1,
            rect,
            inner_rect: rect,
            scrollbar_rect: None,
            scroll: Some(PaneSurfaceScrollMetrics {
                offset_from_bottom: metrics.offset as u64,
                max_offset_from_bottom: metrics.history as u64,
                viewport_rows: u64::from(metrics.rows),
            }),
            focused: true,
            mouse_reporting: false,
            sgr_pixel_mouse: false,
            alternate_screen_active: false,
            pixel_width: 0,
            pixel_height: 0,
        }],
        splits: vec![],
        popup: None,
        graphics: Default::default(),
    }
}

fn line(parts: &[&str]) -> Line {
    Line::read(&surface(parts), "p").unwrap_or_else(|e| panic!("{parts:?}: {e}"))
}

fn passes(parts: &[&str]) -> bool {
    Prompts::default().check("p", &line(parts)).is_ok()
}

/// The prompts known after a Ctrl-C at `before` gave `after`.
fn cleared(before: &[&str], after: &[&str]) -> Prompts {
    let now = Instant::now();
    let mut prompts = Prompts::default();
    prompts.cleared("p", line(before), now);
    prompts.observe("p", || Some(line(after)), now);
    prompts
}

#[test]
fn issue_288_the_empty_prompts_of_the_usual_shells_pass() {
    for prompt in [
        BASH,
        ZSH,
        STARSHIP,
        FISH,
        // An unfinished line of output before it, and one far down.
        "no newline at the enduser@host:~$ ",
        "\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n\r\n$ ",
        "$ ",
        "% ",
        "# ",
        "❯ ",
        "~ ❯❯❯ ",
        "host$",
        "sh-5.2$ ",
        "[user@host dir]$ ",
        "(venv) user@host:~/my dir$ ",
        "user@mac ~ % ",
        "user@host ~> ",
        "┌──(user㉿kali)-[~]\r\n└─$ ",
        // Wider than the pane: the prompt itself wraps.
        "user@host:~/a/very/long/path/that/does/not/fit/into/sixty/cells/of/it$ ",
    ] {
        assert!(passes(&[prompt]), "refused {prompt:?}");
    }
}

#[test]
fn issue_288_a_half_typed_line_does_not_pass() {
    let long = format!("echo {} $ ", "x".repeat(50));
    let back = "\x08".repeat(7);
    for parts in [
        &[BASH, "rm -rf ./"][..],
        // It ends like a prompt.
        &[BASH, "echo $ "],
        &["host$", "echo $"],
        &["host$", "$"],
        &["~ ❯ ", "echo ❯"],
        // The cursor moved to its start, and into it.
        &[BASH, "echo $ ", &back],
        &[BASH, "echo $ ab", "\x08\x08"],
        &[ZSH, "echo hi", &back],
        // Wrapped: the cursor's own row shows only `xxx $ `.
        &[BASH, &long],
        // fish and its suggestion, with the cursor behind and before `ec`.
        &[FISH, FISH_SUGGESTS],
        &[FISH, FISH_SUGGESTS, "\r\x1b[14C"],
        // A suggestion without typed text cannot be told from a typed line.
        &["user@host ~> ", "\x1b[90mecho hi\x1b[m\r\x1b[13C"],
        // The rest of an unfinished command.
        &[BASH, "echo \"a\r\n> "],
        &["root@vm /tmp # echo \"a\r\ndquote> "],
        &[FISH, "for i in 1\r\n                  "],
        &["                  echo ~/a > "],
        // No prompt known by its look, and nothing at all.
        &[ROBBY],
        &["Password: "],
        &[BASH, "\r\n"],
    ] {
        assert!(!passes(parts), "passed {parts:?}");
    }
}

#[test]
fn issue_288_only_a_prompts_right_side_may_stand_right_of_the_cursor() {
    let at = |column: usize, text: &str| format!("$ \x1b[{column}G{text}\x1b[3G");
    assert!(passes(&[&at(56, "12:34")]), "fish's, to the last cell");
    assert!(passes(&[&at(55, "12:34")]), "zsh's, one cell before it");
    assert!(!passes(&[&at(54, "12:34")]), "text short of the edge");
    assert!(
        !passes(&[&at(4, &"x".repeat(57))]),
        "text beside the cursor"
    );
    // Typed after two blanks, to the edge and over it.
    assert!(!passes(&[&format!("$   {}\x1b[H\x1b[2C", "x".repeat(70))]));
}

#[test]
fn issue_288_a_program_that_hides_the_cursor_is_no_prompt() {
    assert!(!passes(&["\x1b[?1049h\x1b[Huser@host ~ $ \x1b[?25l"]));
    // One that a restart ended leaves it hidden: a Ctrl-C still helps.
    let hidden = ["\x1b[?25l", BASH];
    let known = cleared(&hidden, &["\x1b[?25l", BASH, BASH_CTRL_C]);
    assert_eq!(known.check("p", &line(&hidden)), Ok(()));
}

#[test]
fn issue_288_after_a_ctrl_c_every_prompt_passes() {
    let low = "\r\n".repeat(20);
    for (before, after) in [
        (
            &[BASH, "rm -rf ./"][..],
            &[BASH, "rm -rf ./", BASH_CTRL_C][..],
        ),
        (&[BASH, "a\r\n> "], &[BASH, "a\r\n> ", BASH_CTRL_C]),
        (&[ZSH, "echo hi"], &[ZSH, "echo hi", ZSH_NEXT, ZSH]),
        (&[FISH, FISH_SUGGESTS], &[FISH, FISH_SUGGESTS, FISH_CTRL_C]),
        (&[ROBBY, "echo $ "], &[ROBBY, "echo $ ", ZSH_NEXT, ROBBY]),
        (&[ROBBY], &[ROBBY, ZSH_NEXT, ROBBY]),
        // In the last row, where the lines move up instead.
        (&[&low, ROBBY], &[&low, ROBBY, ZSH_NEXT, ROBBY]),
    ] {
        let prompts = cleared(before, after);
        assert_eq!(prompts.check("p", &line(after)), Ok(()), "{after:?}");
        assert!(prompts.check("p", &line(before)).is_err() || before.last() == Some(&ROBBY));
        // Somebody types behind the prompt known now, also what ends one.
        for typed in ["rm", "echo $ ", "$ "] {
            let parts = [after, &[typed]].concat();
            let line = line(&parts);
            assert_eq!(prompts.check("p", &line), Err(Refused::Line), "{parts:?}");
        }
        assert!(cleared(before, after).seen.contains_key("p"));
    }
    // By its look alone `/tmp $` would pass: the known prompt says more.
    let known = cleared(&["/tmp "], &["/tmp \r\n/tmp "]);
    assert!(passes(&["/tmp $ "]));
    assert!(known.check("p", &line(&["/tmp $ "])).is_err());
    assert!(known.check("other", &line(&["/tmp "])).is_err());
}

#[test]
fn issue_288_only_the_answer_to_the_ctrl_c_is_taken_for_a_prompt() {
    let now = Instant::now();
    let asked = || {
        let mut prompts = Prompts::default();
        prompts.cleared("p", line(&[ROBBY, "foo"]), now);
        prompts
    };
    let next = [ROBBY, "foo", ZSH_NEXT, ROBBY];
    let typed = [&next[..], &["foo"]].concat();
    // Frames from before it, and the shell's empty new line.
    let mut prompts = asked();
    for early in [&[ROBBY, "foo"][..], &[ROBBY, "foo^C"], &[ROBBY, "foo\r\n"]] {
        prompts.observe("p", || Some(line(early)), now);
        assert!(prompts.seen.is_empty(), "{early:?}");
    }
    prompts.observe("p", || None, now);
    prompts.observe("p", || Some(line(&next)), now + ANSWER);
    assert_eq!(prompts.check("p", &line(&next)), Ok(()));
    // What follows is somebody's text.
    prompts.observe("p", || Some(line(&typed)), now);
    assert_eq!(prompts.check("p", &line(&typed)), Err(Refused::Line));
    // Too late, another pane in between, or another width.
    let mut late = asked();
    late.observe(
        "p",
        || Some(line(&typed)),
        now + ANSWER + Duration::from_millis(1),
    );
    let mut away = asked();
    away.observe("other", || None, now);
    away.observe("p", || Some(line(&typed)), now);
    let mut wide = asked();
    let width = COLS + 1;
    wide.observe(
        "p",
        || {
            Some(Line {
                width,
                ..line(&typed)
            })
        },
        now,
    );
    // Text right of the cursor: somebody typed and went back.
    let mut back = asked();
    let home = [&typed[..], &["\x08\x08"]].concat();
    back.observe("p", || Some(line(&home)), now);
    for prompts in [late, away, wide, back] {
        assert!(prompts.seen.is_empty() && prompts.asked.is_none());
    }
}

#[test]
fn issue_288_a_frame_that_does_not_show_the_line_is_refused() {
    let read = |edit: &dyn Fn(&mut PaneSurfaceFrame)| {
        let mut surface = surface(&[BASH]);
        edit(&mut surface);
        Line::read(&surface, "p").map(|_| ())
    };
    assert_eq!(read(&|_| {}), Ok(()));
    let scroll = |s: &mut PaneSurfaceFrame| {
        if let Some(scroll) = &mut s.panes[0].scroll {
            scroll.offset_from_bottom = 1;
        }
    };
    assert_eq!(read(&scroll), Err(Refused::Scrolled));
    // A line over so many rows is not read to its start.
    let long = |rows: usize| tall(24, &[&format!("{}$ ", "x".repeat(60 * rows))]);
    assert!(Line::read(&long(15), "p").is_ok());
    assert_eq!(Line::read(&long(16), "p"), Err(Refused::Line));
    assert_eq!(read(&|s| s.frame.cursor = None), Err(Refused::Line));
    assert_eq!(read(&|s| s.panes.clear()), Err(Refused::Stale));
    // Drawn for another size, and a cursor in another pane.
    let old = |s: &mut PaneSurfaceFrame| s.frame.cells[0].modifier |= UNMARKED;
    assert_eq!(read(&old), Err(Refused::Stale));
    let beside = |s: &mut PaneSurfaceFrame| s.panes[0].inner_rect.width = 10;
    assert_eq!(read(&beside), Err(Refused::Stale));
    let below = |s: &mut PaneSurfaceFrame| s.panes[0].inner_rect.y = 1;
    assert_eq!(read(&below), Err(Refused::Stale));
}

#[test]
fn issue_288_a_pane_beside_another_is_read_by_itself() {
    let mut surface = surface(&["left $ rm\x1b[1;31Hright $ \x1b[1;50H|"]);
    let area = SurfaceRect {
        x: 30,
        y: 0,
        width: 19,
        height: ROWS,
    };
    surface.panes[0].inner_rect = area;
    if let Some(cursor) = &mut surface.frame.cursor {
        cursor.x = 38;
    }
    let line = Line::read(&surface, "p").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(line.text, "right $");
    assert_eq!(Prompts::default().check("p", &line), Ok(()));
}

#[test]
fn issue_288_marks_of_no_width_in_the_cells_change_nothing() {
    let marked = |bytes: &str| {
        let mut surface = surface(&[bytes]);
        for cell in surface.frame.cells.iter_mut().filter(|cell| !cell.skip) {
            cell.symbol.push('\u{305}');
        }
        Line::read(&surface, "p").unwrap_or_else(|e| panic!("{e}"))
    };
    assert_eq!(marked(BASH), line(&[BASH]));
    assert_eq!(Prompts::default().check("p", &marked(ZSH)), Ok(()));
    assert!(Prompts::default().check("p", &marked("$ rm")).is_err());
}

/// A line longer than the pane is high has its start out of sight, where the
/// prompt before it is.
#[test]
fn issue_288_a_line_that_goes_on_above_the_pane_is_not_a_prompt() {
    let typed = format!("user@host:~$ echo {} $ ", "x".repeat(230));
    for rows in [1, 2, 3] {
        let line = Line::read(&tall(rows, &[&typed]), "p");
        let passes = line.is_ok_and(|line| Prompts::default().check("p", &line).is_ok());
        assert!(!passes, "{rows} rows");
    }
    // A prompt of two rows at the top, with nothing above it, and one in the
    // first row of a pane with history.
    let long = format!("user@host:~/{}$ ", "x".repeat(60));
    let top = Line::read(&tall(2, &[&long]), "p").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(Prompts::default().check("p", &top), Ok(()));
    let cleared = format!("{}\x1b[H\x1b[J{BASH}", "\r\n".repeat(20));
    assert!(passes(&[&cleared]));
    // One known already passes also there.
    let mut above = surface(&["\r\n".repeat(20).as_str(), "\x1b[H\x1b[J", &long]);
    let line = Line::read(&above, "p").unwrap_or_else(|e| panic!("{e}"));
    assert!(Prompts::default().check("p", &line).is_err());
    let mut known = Prompts::default();
    known.seen.insert("p".into(), line.text.clone());
    assert_eq!(known.check("p", &line), Ok(()));
    // No word on the history: nothing says that the line starts here.
    above.panes[0].scroll = None;
    let line = Line::read(&above, "p").unwrap_or_else(|e| panic!("{e}"));
    assert!(Prompts::default().check("p", &line).is_err());
}

/// Panes come and go for days on one connection.
#[test]
fn issue_288_the_known_prompts_are_bounded() {
    let now = Instant::now();
    let mut prompts = Prompts::default();
    let after = [ROBBY, ZSH_NEXT, ROBBY];
    let names: Vec<String> = (0..PANES + 5).map(|n| format!("p{n}")).collect();
    for name in &names {
        prompts.cleared(name, line(&[ROBBY]), now);
        prompts.observe(name, || Some(line(&after)), now);
        assert_eq!(prompts.check(name, &line(&after)), Ok(()), "{name}");
        assert!(prompts.seen.len() <= PANES);
    }
    // A pane known already does not push another one out.
    let kept = prompts.seen.len();
    let last = &names[names.len() - 1];
    prompts.cleared(last, line(&[ROBBY]), now);
    prompts.observe(last, || Some(line(&after)), now);
    assert_eq!(prompts.seen.len(), kept);
}

/// Another connection's panes are others, whatever their names.
#[test]
fn issue_288_a_known_prompt_stays_with_its_connection() {
    let mut state = super::super::ResumeOfferState::default();
    let prompts = &mut state.of(1).prompts;
    prompts.seen.insert("p".into(), line(&[ROBBY]).text);
    assert_eq!(state.of(1).prompts.check("p", &line(&[ROBBY])), Ok(()));
    assert!(state.of(2).prompts.check("p", &line(&[ROBBY])).is_err());
}

/// Wide characters and a narrow pane, typed behind a prompt or in it.
#[test]
fn issue_288_wide_characters_are_read_as_drawn() {
    for prompt in ["user@host:~/書類$ ", "~/図 ❯ "] {
        assert!(passes(&[prompt]), "{prompt}");
        assert!(!passes(&[prompt, "echo 書類"]), "{prompt}");
        assert!(!passes(&[prompt, "echo 書類 $"]), "{prompt}");
        assert!(!passes(&[prompt, "書類", "\x08\x08\x08\x08"]), "{prompt}");
    }
}

/// A command of many lines whose first is still empty, with the cursor in it.
#[test]
fn issue_288_text_under_the_prompt_is_not_joined() {
    let parts = [BASH, "\r\n  rm -rf ./\x1b[A\x1b[19G"];
    let first = line(&parts);
    assert_eq!(first.text, line(&[BASH]).text);
    assert!(Prompts::default().check("p", &first).is_err());
    // What a shell keeps under every prompt is known after a Ctrl-C.
    let mut known = Prompts::default();
    known.seen.insert("p".into(), first.text.clone());
    assert_eq!(known.check("p", &first), Ok(()));
}
