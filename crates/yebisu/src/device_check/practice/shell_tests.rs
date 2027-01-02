//! The shell through the terminal it prints on, as the owner sees it.
use super::super::{pane::Pane, screen::Screen};
use super::*;

fn key(chord: &str) -> Received {
    Received::Key {
        chord: chord.to_owned(),
        phase: KeyPhase::Down,
    }
}

struct Typist(Pane);

impl Typist {
    fn new(cols: u16, rows: u16) -> Self {
        let mut typist = Self(Pane::new("h/p", cols, rows, &Greeting::default()));
        typist.run("clear");
        typist
    }
    fn text(&mut self, text: &str) -> &mut Self {
        self.0.input(&Received::Text(text.to_owned()), None);
        self
    }
    fn keys(&mut self, chords: &[&str]) -> &mut Self {
        for chord in chords {
            self.0.input(&key(chord), None);
        }
        self
    }
    fn run(&mut self, line: &str) -> &mut Self {
        self.text(line).keys(&["enter"])
    }
    /// The lines that are not empty.
    fn lines(&self) -> Vec<String> {
        let mut text = self.0.screen.text();
        text.retain(|line| !line.is_empty());
        text
    }
    fn cursor(&self) -> (u16, u16) {
        let cursor = self.0.screen.cursor().unwrap_or_else(|| panic!("cursor"));
        (cursor.x, cursor.y)
    }
}

#[test]
fn a_line_runs_once_and_prints_once() {
    let mut shell = Typist::new(80, 24);
    shell.run("printf 'M1-once\\n'").run("echo a  'b  c'");
    assert_eq!(
        shell.lines(),
        [
            "h/p $ printf 'M1-once\\n'",
            "M1-once",
            "h/p $ echo a  'b  c'",
            "a b  c",
            "h/p $"
        ]
    );
}

#[test]
fn printf_knows_the_escapes() {
    let mut shell = Typist::new(80, 24);
    shell
        .run(r"printf '\x41\u3042\xe3\x81\x84\U0001f600 %s-%s%%\n' x y")
        .run(r"printf 'no end'")
        .run(r"printf '\x1b[31mred\033[0m\n'");
    let lines = shell.lines();
    assert_eq!(lines[1], "Aあい😀 x-y%");
    // Output without a line end stays, and the prompt starts below it.
    assert_eq!(lines[3], "no end");
    assert!(lines[4].starts_with("h/p $ printf"), "{lines:?}");
    assert_eq!(lines[5], "red");
    let cells = shell.0.screen.cells(&mut Vec::new());
    assert!(cells.iter().any(|cell| cell.symbol == "r" && cell.fg == 2));
}

#[test]
fn the_line_is_edited_in_place_across_rows_and_wide_characters() {
    let mut shell = Typist::new(20, 6);
    // 6 columns of prompt: the text wraps, and a wide character that does not
    // fit on the first row starts the second.
    shell.text("echo あいうえおかきくけこ");
    let typed = shell.0.screen.text();
    shell.keys(&["left", "left", "home", "end"]);
    assert_eq!(shell.0.screen.text(), typed, "moving changes nothing");
    let end = shell.cursor();
    shell.keys(&["left", "backspace"]).text("X").keys(&["end"]);
    let lines = shell.lines().concat().replace(' ', "");
    assert_eq!(lines, "h/p$echoあいうえおかきくXこ");
    assert_eq!(shell.cursor().1, end.1);
    shell
        .keys(&["ctrl-a", "ctrl-k"])
        .text("echo ok")
        .keys(&["enter"]);
    assert!(shell.lines().iter().any(|line| line == "ok"));
    // Up brings a line back, Ctrl-C leaves it.
    shell.keys(&["up", "up", "down", "ctrl-c"]).text("x");
    assert_eq!(shell.lines().last().map(String::as_str), Some("h/p $ x"));
}

#[test]
fn a_paste_of_lines_waits_for_return() {
    let mut shell = Typist::new(80, 24);
    let paste = Received::Paste("echo one\necho two\n".to_owned());
    shell.0.input(&paste, None);
    assert_eq!(shell.lines(), ["h/p $ echo one^Jecho two^J"]);
    shell.keys(&["enter"]);
    assert_eq!(shell.lines()[1..], ["one", "two", "h/p $"]);
}

#[test]
fn cat_gives_lines_back_and_ends_on_control_d_or_c() {
    let mut shell = Typist::new(80, 24);
    shell.run("cat").text("abあ").keys(&["backspace"]).text("c");
    shell.keys(&["left", "enter"]);
    assert_eq!(shell.lines()[1..], ["abc^[[D", "abc"]);
    shell.text("日本").keys(&["enter", "ctrl-d"]);
    assert_eq!(shell.lines()[3..], ["日本", "日本", "h/p $"]);
    shell.run("cat").keys(&["ctrl-c"]).run("echo back");
    let lines = shell.lines();
    assert_eq!(
        lines[lines.len() - 4..],
        ["^C", "h/p $ echo back", "back", "h/p $"]
    );
}

#[test]
fn edit_has_two_modes_and_leaves_the_screen_as_it_was() {
    let mut shell = Typist::new(40, 8);
    // The mode is above the text.
    let mode = |shell: &Typist| shell.0.screen.text().swap_remove(0);
    shell.run("edit");
    assert!(shell.0.screen.alternate());
    assert!(mode(&shell).starts_with("NORMAL"));
    // Letters are commands until i.
    shell.text("zzz").text("i");
    assert_eq!(mode(&shell), "-- INSERT --");
    shell
        .text("かな")
        .keys(&["enter"])
        .text("q")
        .keys(&["left"])
        .text("a");
    assert_eq!(shell.0.screen.text()[1..3], ["かな", "aq"]);
    shell.keys(&["escape"]);
    assert!(mode(&shell).starts_with("NORMAL"));
    shell.text(":q!");
    assert_eq!(mode(&shell), ":q!");
    shell.keys(&["enter"]);
    assert!(!shell.0.screen.alternate());
    assert_eq!(shell.lines(), ["h/p $ edit", "h/p $"]);
    // A long line keeps the cursor on the screen.
    shell.run("edit").text("i").text(&"あ".repeat(50));
    assert!(shell.cursor().0 < 40);
    // A long paste into one line draws at once, not once per character.
    let paste = Received::Paste("0123456789".repeat(20_000));
    shell.0.input(&paste, None);
    assert_eq!(shell.cursor().0, 38);
    // Leaving with q as well.
    shell.keys(&["escape"]).text("q").run("echo x");
    assert!(shell.lines().contains(&"x".to_owned()));
}

#[test]
fn keys_that_share_a_byte_do_the_same_unless_reported() {
    let mut shell = Typist::new(80, 24);
    shell.text("echo a").keys(&["shift-enter"]);
    shell.text("echo bx").keys(&["ctrl-backspace", "ctrl-m"]);
    assert_eq!(
        shell.lines(),
        ["h/p $ echo a", "a", "h/p $ echo b", "b", "h/p $"]
    );
    // Ctrl-[ leaves insert mode as Escape does.
    shell.run("edit").text("i").keys(&["ctrl-["]).text("q");
    assert!(!shell.0.screen.alternate());
    shell.run("cat").keys(&["ctrl-shift-c"]);
    assert_eq!(shell.0.program(), "zsh");
    shell.run("clear").run("keys").keys(&["shift-enter"]);
    assert_eq!(
        shell.lines().last().map(String::as_str),
        Some("press   shift-enter")
    );
}

#[test]
fn keys_shows_every_phase_and_ends_after_q() {
    let mut shell = Typist::new(80, 24);
    shell.run("keys");
    assert!(shell.0.screen.reports_keys());
    for phase in [KeyPhase::Down, KeyPhase::Repeat, KeyPhase::Up] {
        let key = Received::Key {
            chord: "ctrl-a".into(),
            phase,
        };
        shell.0.input(&key, None);
    }
    // Return's release came after the mode went on; q ends it as text too.
    shell.keys(&["ctrl-c", "enter"]).text("あ").text("q");
    assert!(!shell.0.screen.reports_keys());
    assert_eq!(
        shell.lines()[2..],
        [
            "press   ctrl-a",
            "repeat  ctrl-a",
            "release ctrl-a",
            "press   ctrl-c",
            "press   enter",
            "text    あ",
            "text    q",
            "h/p $"
        ]
    );
    // The release of that q arrives at the prompt and types nothing.
    let release = Received::Key {
        chord: "q".into(),
        phase: KeyPhase::Up,
    };
    shell.0.input(&release, None);
    assert_eq!(shell.lines().last().map(String::as_str), Some("h/p $"));
}

#[test]
fn flood_prints_every_line_in_steps_and_stops_on_control_c() {
    let mut shell = Typist::new(40, 10);
    shell.run("flood 200");
    let mut steps = 0;
    while let Some(due) = shell.0.due() {
        assert!(!shell.0.step(due).is_empty());
        steps += 1;
    }
    assert_eq!(steps, 200_u64.div_ceil(FLOOD_LINES));
    let lines = shell.lines();
    let printed = lines
        .iter()
        .filter(|line| line.contains("flood\u{0}") || line.starts_with("0000"));
    assert_eq!(printed.count(), 200);
    assert_eq!(lines.last().map(String::as_str), Some("h/p $"));
    shell.run("flood 1000000");
    let due = shell.0.due().unwrap_or_else(|| panic!("no flood"));
    shell.0.step(due);
    shell.text("ignored").keys(&["ctrl-c"]);
    assert_eq!(shell.0.due(), None);
    assert_eq!(shell.lines().last().map(String::as_str), Some("h/p $"));
}

#[test]
fn glyphs_show_the_characters_fonts_get_wrong() {
    let mut shell = Typist::new(80, 40);
    shell.run("glyphs");
    let mut screen = Screen::new(80, 40);
    // The view shows what the cells hold, zero-width characters included.
    screen.feed(b"");
    let cells = shell.0.screen.cells(&mut Vec::new());
    let shown: String = cells.iter().map(|cell| cell.symbol.as_str()).collect();
    for part in [
        "日本語",
        "┌",
        "\u{f120}",
        "\u{e0b0}",
        "\u{f013}",
        "e\u{301}",
        "か\u{3099}",
        "👩\u{200d}💻",
    ] {
        assert!(shown.contains(part), "{part}");
    }
    let has = |bit: u16| cells.iter().any(|cell| cell.modifier & bit != 0);
    for bit in [
        crate::terminal::BOLD,
        crate::terminal::ITALIC,
        crate::terminal::UNDERLINE,
        crate::terminal::REVERSED,
    ] {
        assert!(has(bit), "{bit}");
    }
}

#[test]
fn the_hosts_side_types_and_prints_without_losing_the_line() {
    let mut shell = Typist::new(80, 24);
    shell.text("half typed");
    shell.0.print("from a job");
    assert_eq!(shell.lines(), ["from a job", "h/p $ half typed"]);
    shell.0.run_from_host("echo hi");
    assert_eq!(
        shell.lines(),
        ["from a job", "h/p $ echo hi", "hi", "h/p $"]
    );
    // Whatever runs ends first.
    shell.run("edit");
    shell.0.run_from_host("cat");
    assert!(!shell.0.screen.alternate());
    assert_eq!(shell.0.program(), "cat");
    shell.0.run_from_host("exit");
    assert!(shell.0.exited());
}

#[test]
fn numbered_lines_come_with_or_without_links() {
    let mut shell = Typist::new(80, 24);
    shell.run("lines 4 links");
    let plain = print::link("plain").unwrap_or_default();
    let linked = format!("00003 {plain}");
    assert_eq!(
        shell.lines()[1..5],
        [
            "00001 番号の行",
            "00002 番号の行",
            &linked,
            "00004 番号の行"
        ]
    );
    shell.run("clear").run("lines 12001");
    assert!(shell.lines()[1].contains("12000"), "{:?}", shell.lines());
    shell.run("clear").run("lines 12000").run("lines 12000");
    let lines = shell.lines();
    // Everything is kept but what scrolled past the history.
    assert_eq!(
        shell.0.screen.history(),
        crate::device_check::practice::screen::HISTORY
    );
    assert_eq!(lines[lines.len() - 2], "12000 番号の行");
}

#[test]
fn a_link_of_each_kind_leads_to_its_address() {
    let mut shell = Typist::new(80, 24);
    shell.run("links osc8");
    let mut links = Vec::new();
    shell.0.screen.cells(&mut links);
    assert_eq!(links, [print::link("osc8").unwrap_or_default()]);
    assert!(shell.lines().contains(&print::LABEL.to_owned()));
    for kind in ["plain", "wide", "long", "mailto"] {
        let address = print::link(kind).unwrap_or_default();
        assert!(print::links(Some(kind)).is_some_and(|text| text.contains(&address)));
        assert!(print::links(None).is_some_and(|text| text.contains(&address)));
    }
    assert_eq!(print::links(Some("other")), None);
}

/// The judge lays a block out by itself, so its widths have to be this
/// terminal's; it says where the block begins, below the edit bar.
#[test]
fn a_block_is_found_where_it_was_printed_at_every_width() {
    for cols in [40, 80, 122, 163] {
        for name in ["emoji", "mixed", "numbers", "path", "wide"] {
            let mut shell = Typist::new(cols, 30);
            shell.run(&format!("block {name}"));
            assert_eq!(
                shell.0.moved_block(),
                Some((print::ROOM, 0, cols)),
                "{name} at {cols}"
            );
            assert_eq!(shell.0.moved_block(), None, "told once");
        }
    }
    let mut shell = Typist::new(163, 30);
    shell.run("block path");
    shell.0.resize(122, 30);
    // It takes another row now, so the screen may have moved up.
    let moved = shell.0.moved_block();
    assert!(moved.is_some_and(|(_, column, columns)| (column, columns) == (0, 122)));
    shell.run("lines 27");
    assert_eq!(shell.0.moved_block(), None, "its first row is gone");
    shell.0.screen.scroll(10);
    assert!(
        shell
            .0
            .moved_block()
            .is_some_and(|(row, _, _)| row != print::ROOM)
    );
}

#[test]
fn a_counter_prints_once_a_second_and_ends_with_its_word() {
    let mut shell = Typist::new(80, 24);
    shell.run("count 3 おわり");
    let begun = shell.0.due().unwrap_or_else(|| panic!("it counts"));
    assert!(shell.0.step(begun - Duration::from_millis(1)).is_empty());
    shell.0.step(begun);
    assert_eq!(shell.0.due(), Some(begun + SECOND));
    // A late look catches up line by line and delays no later one.
    shell.0.step(begun + SECOND * 2);
    assert_eq!(shell.0.due(), Some(begun + SECOND * 2));
    assert!(
        !shell
            .lines()
            .iter()
            .any(|line| line.contains("おわり") && !line.contains('$'))
    );
    shell.0.step(begun + SECOND * 2);
    assert_eq!(
        shell.lines()[1..],
        ["00001 秒", "00002 秒", "00003 秒", "【おわり】", "h/p $"]
    );
    shell.run("count 9").keys(&["ctrl-c"]);
    assert_eq!(shell.0.due(), None);
}

#[test]
fn returns_shows_the_bytes_of_each_key_and_what_was_typed_before() {
    let mut shell = Typist::new(80, 24);
    shell.run("returns");
    assert!(shell.0.screen.reads_reports(Instant::now()));
    assert!(!shell.0.screen.reports_keys(), "releases are not asked for");
    shell.text("abc");
    shell.0.input(&key("ctrl-enter"), Some(b"\x1b[13;5u"));
    shell.0.input(&key("enter"), Some(b"\r"));
    shell.0.input(&key("enter"), None);
    assert_eq!(
        shell.lines()[2..],
        ["> abcESC [13;5u\\r", "[abc]", "> enter", "[]", ">"]
    );
    shell.keys(&["ctrl-c"]);
    assert_eq!(shell.lines().last().map(String::as_str), Some("h/p $"));
    assert!(!shell.0.screen.mouse());
}

/// What the eye is asked about: one number on every row and a closed frame.
#[test]
fn full_draws_one_number_in_a_closed_frame_and_holds_after_a_turn() {
    let drawn = |shell: &Typist| {
        let (cols, rows) = (shell.0.screen.cols(), shell.0.screen.rows());
        let lines = shell.0.screen.text();
        let lines = &lines[lines.len() - usize::from(rows)..];
        let number = lines[0].split_whitespace().nth(1).map(str::to_owned);
        let number = number.unwrap_or_else(|| panic!("{lines:?}"));
        for (row, line) in lines.iter().enumerate() {
            assert!(line.contains(&number), "{number}: {lines:?}");
            let edges = match row {
                0 => ("┌─", "─┐"),
                row if row + 1 == usize::from(rows) => ("└─", "─┘"),
                _ => ("│漢", "字│"),
            };
            assert!(
                line.starts_with(edges.0) && line.ends_with(edges.1),
                "{line}"
            );
            let width = unicode_width::UnicodeWidthStr::width(line.as_str());
            assert_eq!(width, usize::from(cols));
        }
        number
    };
    let mut shell = Typist::new(81, 24);
    shell.run("full 2");
    let mut at = shell.0.due().unwrap_or_else(|| panic!("it draws"));
    shell.0.step(at);
    let first = drawn(&shell);
    shell.0.resize(50, 40);
    at = shell.0.due().unwrap_or_else(|| panic!("it goes on"));
    shell.0.step(at);
    assert_ne!(drawn(&shell), first);
    let turned = at;
    while let Some(next) = shell.0.due() {
        at = next;
        shell.0.step(at);
    }
    let held = at.saturating_duration_since(turned);
    assert!(
        held >= Duration::from_secs(2) && held < Duration::from_secs(3),
        "{held:?}"
    );
    drawn(&shell);
    // The next turn finds it running when it was started again.
    shell.0.run_from_host("full 2");
    assert!(shell.0.due().is_some());
    shell.keys(&["ctrl-c"]);
    assert!(!shell.0.screen.alternate());
}

#[test]
fn edit_lists_the_last_keys_that_are_no_text() {
    let mut shell = Typist::new(120, 10);
    shell
        .run("edit")
        .keys(&["ctrl-w", "alt-x"])
        .text("i")
        .text("a");
    shell.keys(&["escape", "ctrl-t", "up", "down", "left", "right"]);
    let first = shell.lines()[0].clone();
    assert!(
        first.ends_with("escape ctrl-t up down left right"),
        "{first}"
    );
    assert!(first.starts_with("NORMAL"), "{first}");
}

/// The owner can type any number. A host that ends with its thread would take
/// the rest of the session with it.
#[test]
fn no_number_ends_the_host() {
    let mut shell = Typist::new(80, 24);
    let most = u64::MAX;
    for command in ["full", "count", "flood", "lines"] {
        shell.run(&format!("{command} {most}"));
        shell.0.resize(60, 20);
        if let Some(at) = shell.0.due() {
            shell.0.step(at);
        }
        shell.0.resize(80, 24);
        shell.keys(&["ctrl-c"]);
    }
    shell.run("echo on");
    assert!(shell.lines().contains(&"on".to_owned()));
}

fn at(row: Row, column: Column) -> Where {
    Where {
        row,
        column,
        keep: false,
    }
}

/// The rows of the view, from the first one.
fn view(typist: &Typist) -> Vec<String> {
    let mut lines = typist.0.screen.text();
    lines.split_off(typist.0.screen.history())
}

/// A text to be selected lies where the gesture needs it, the host names that place,
/// and the judge's grid of the same text is what the terminal shows.
#[test]
fn a_text_is_printed_at_the_place_that_was_asked_for() {
    let mut typist = Typist::new(40, 20);
    let cases = [
        (Row::Middle, Column::Centre, "word", (9, 18)),
        (Row::Middle, Column::Right, "端まで", (9, 34)),
        (Row::First, Column::Left, "word", (0, 0)),
        (Row::Free, Column::Centre, "ab", (print::ROOM, 19)),
        (Row::At(3), Column::Left, "word", (3, 0)),
        // Two lines and the prompt below them.
        (Row::Last, Column::Left, "one\ntwo\n", (17, 0)),
    ];
    for (row, column, text, place) in cases {
        let place_of = at(row, column);
        assert!(typist.0.has_room(&place_of));
        typist.0.print_at(text, &place_of);
        let told = typist.0.moved_block();
        assert_eq!(told, Some((place.0, place.1, 40 - place.1)), "{text}");
        let first = text.lines().next().unwrap_or_default();
        let line = &view(&typist)[usize::from(place.0)];
        assert_eq!(line.trim_start(), first);
        let blank: usize = line.len() - line.trim_start().len();
        assert_eq!(blank, usize::from(place.1));
    }
    // More output moves a text at the bottom, and the host says so.
    typist.0.print("three\nmore\nlines\n");
    typist
        .0
        .print_at("one\ntwo\n", &at(Row::Last, Column::Left));
    assert_eq!(typist.0.moved_block(), Some((17, 0, 40)));
    typist.text("echo x").keys(&["enter"]);
    assert_eq!(typist.0.moved_block(), Some((15, 0, 40)));
}

/// Marks and other words beside a text leave the text, its place and what is being
/// typed alone.
#[test]
fn marks_beside_a_text_do_not_move_it() {
    let mut typist = Typist::new(40, 20);
    typist.0.print_at("日本語 ABC", &Where::default());
    let place = typist.0.moved_block();
    typist.text("half a line");
    let cursor = typist.cursor();
    let marks = Where {
        row: Row::At(2),
        column: Column::Left,
        keep: true,
    };
    typist.0.print_at("^   ^", &marks);
    assert_eq!(
        typist.0.moved_block(),
        None,
        "it is where it was: {place:?}"
    );
    assert_eq!(typist.0.block_text().as_deref(), Some("日本語 ABC"));
    assert_eq!(typist.cursor(), cursor);
    assert_eq!(view(&typist)[2], "^   ^");
    // Other words over the row that shows the text.
    let over = Where {
        row: Row::Over("日本語".into()),
        ..marks
    };
    assert!(typist.0.has_room(&over));
    typist.0.print_at("gone", &over);
    assert_eq!(view(&typist)[usize::from(print::ROOM)], "gone");
    assert!(!typist.0.has_room(&over), "nothing shows it any more");
}

/// A terminal shows Option as an Escape before the key, so the two settings of the
/// Option key look different to the owner.
#[test]
fn cat_shows_option_as_a_terminal_does() {
    let mut typist = Typist::new(40, 10);
    typist.run("cat").keys(&["alt-p", "alt-left", "left"]);
    assert_eq!(
        typist.lines().last().map(String::as_str),
        Some("^[p^[[1;3D^[[D")
    );
}

#[test]
fn a_flood_ends_after_its_time() {
    let mut shell = Shell::new("h/p", 80, 24, &Greeting::default());
    shell.run("flood 30s");
    let start = Instant::now();
    shell.step(start + Duration::from_secs(29));
    assert_eq!(shell.program(), "flood");
    shell.step(start + Duration::from_secs(31));
    assert_eq!(shell.program(), "zsh");
    shell.run("flood 1000s");
    assert_eq!(shell.program(), "zsh", "longer than any gesture");
}

/// An address as long as the iPad at hand needs, one with Japanese in its path, and
/// two in a row, far enough apart for the card.
#[test]
fn addresses_have_the_form_that_a_gesture_needs() {
    let mut typist = Typist::new(120, 30);
    typist.run("links long 150");
    let lines = typist.lines();
    let long = print::long_of(150).unwrap_or_default();
    assert_eq!(long.len(), 150);
    assert!(lines.concat().contains(&long));
    assert_eq!(print::long_of(10), None);
    typist.run("links kana");
    assert!(
        typist
            .lines()
            .iter()
            .any(|line| line.contains("/かな/練習 この文"))
    );
    typist.run("lines 6 links2");
    let plain = print::link("plain").unwrap_or_default();
    let twice = typist.lines();
    let twice = twice.iter().rev().find(|line| line.starts_with("00006"));
    let places: Vec<usize> = twice
        .map(|line| line.match_indices(&plain).map(|(at, _)| at).collect())
        .unwrap_or_default();
    assert_eq!(places, [6, 60]);
}
