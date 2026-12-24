//! The bytes the demo sends, read back through a small terminal screen.
mod demo_support;

use demo_support::{ENTER, ESC, Outcome, paste, screen::Screen, words};
use yebisu_parity::demo::DemoHerd;

/// A viewer that takes output as a pane does: a repaint, then what follows.
struct Viewer {
    address: String,
    screen: Screen,
    seen: Option<u64>,
    repaints: usize,
}

impl Viewer {
    fn new(address: &str, (cols, rows): (u16, u16)) -> Self {
        Self {
            address: address.to_owned(),
            screen: Screen::new(cols.into(), rows.into()),
            seen: None,
            repaints: 0,
        }
    }

    fn follow(&mut self, herd: &DemoHerd) -> Outcome {
        let output = herd.output(&self.address, self.seen, 0)?;
        self.repaints += usize::from(output.repaint);
        self.seen = Some(output.seen);
        self.screen.feed(&output.bytes)?;
        Ok(())
    }
}

/// What a viewer that opens the terminal now sees.
fn fresh(
    herd: &DemoHerd,
    address: &str,
    size: (u16, u16),
) -> Result<Screen, Box<dyn std::error::Error>> {
    let mut viewer = Viewer::new(address, size);
    viewer.follow(herd)?;
    assert_eq!(viewer.repaints, 1);
    Ok(viewer.screen)
}

#[test]
fn the_permission_question_is_on_the_screen() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.resize("t1", 80, 24)?;
    let screen = fresh(&herd, "t1", (80, 24))?;
    assert!(screen.contains("cargo test -p checkout"));
    assert!(screen.contains("❯ 1. Yes"));
    assert!(screen.contains("  3. No"));
    assert!(screen.bracketed, "compose sends one paste");
    Ok(())
}

#[test]
fn progress_and_how_to_stop_fit_a_narrow_pane() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.resize("t3", 70, 20)?;
    let screen = fresh(&herd, "t3", (70, 20))?;
    let bar = "████████░░░░░░░░░░░░ 40% (esc to interrupt)";
    assert!(screen.contains(bar), "{:?}", screen.text());
    Ok(())
}

#[test]
fn typing_japanese_moves_the_cursor_by_cells() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.resize("t2", 80, 24)?;
    let mut viewer = Viewer::new("t2", (80, 24));
    viewer.follow(&herd)?;
    let (start, row) = viewer.screen.cursor();
    for piece in ["日", "本語", "かな"] {
        herd.input("t2", piece.as_bytes())?;
        viewer.follow(&herd)?;
    }
    assert_eq!(viewer.repaints, 1, "typing repaints nothing");
    assert_eq!(viewer.screen.cursor(), (start + 10, row));
    herd.input("t2", b"\x1b[D\x1b[D\x1b[D")?;
    viewer.follow(&herd)?;
    assert_eq!(viewer.screen.cursor(), (start + 4, row));
    assert!(viewer.screen.contains("% 日本語かな"));
    Ok(())
}

#[test]
fn an_emoji_is_never_taken_for_narrower_than_a_terminal_draws_it() -> Outcome {
    let mut herd = DemoHerd::new(0);
    let start = herd.screen("t2")?.column;
    for (text, cells) in [("a", 1), ("語", 2), ("❤️", 2), ("👨‍👩‍👧‍👦", 8), ("か\u{3099}", 2)]
    {
        herd.input("t2", text.as_bytes())?;
        assert_eq!(herd.screen("t2")?.column, start + cells, "{text}");
        herd.input("t2", b"\x15")?;
    }
    Ok(())
}

#[test]
fn a_long_prompt_wraps_and_is_all_there() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.resize("lab/t1", 40, 24)?;
    let prompt = "カートの合計が税込みで一円ずれるので、丸め方を確認して直してください。";
    herd.input("lab/t1", &paste(prompt))?;
    let screen = fresh(&herd, "lab/t1", (40, 24))?;
    let all: String = screen
        .text()
        .iter()
        .map(|row| row.trim_start_matches(['❯', ' ']))
        .collect();
    assert!(all.contains(prompt), "{all}");
    Ok(())
}

#[test]
fn a_viewer_that_falls_behind_gets_a_repaint() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.resize("t2", 80, 24)?;
    let mut viewer = Viewer::new("t2", (80, 24));
    viewer.follow(&herd)?;
    for n in 0..3_000 {
        herd.input("t2", format!("echo line {n}\r").as_bytes())?;
    }
    let output = herd.output("t2", viewer.seen, 0)?;
    assert!(output.repaint);
    assert!(output.bytes.len() < 16 << 10, "one screen, not the backlog");
    viewer.follow(&herd)?;
    assert!(viewer.screen.contains("line 2999"));
    // A position from nowhere is a viewer that needs a repaint, too.
    assert!(herd.output("t2", Some(u64::MAX), 0)?.repaint);
    Ok(())
}

#[test]
fn history_is_what_the_viewer_asks_for_within_a_bound() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.resize("t2", 80, 10)?;
    for n in 0..2_000 {
        herd.input("t2", format!("echo {n:04}{}\r", "x".repeat(900)).as_bytes())?;
    }
    let len = |history| -> Result<usize, yebisu_parity::Error> {
        Ok(herd.output("t2", None, history)?.bytes.len())
    };
    assert!(len(0)? < len(20)?);
    assert!(len(u32::MAX)? < 256 << 10, "within one window of credit");
    Ok(())
}

#[test]
fn a_new_size_repaints_for_every_viewer_once() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.resize("t3", 80, 24)?;
    let mut viewer = Viewer::new("t3", (80, 24));
    viewer.follow(&herd)?;
    herd.resize("t3", 80, 24)?;
    viewer.follow(&herd)?;
    assert_eq!(viewer.repaints, 1, "the same size changes nothing");
    herd.resize("t3", 50, 12)?;
    viewer.screen = Screen::new(50, 12);
    viewer.follow(&herd)?;
    viewer.follow(&herd)?;
    assert_eq!(viewer.repaints, 2);
    assert_eq!(viewer.screen.text(), fresh(&herd, "t3", (50, 12))?.text());
    Ok(())
}

/// Small repeatable pseudo-random numbers.
struct Dice(u64);
impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % sides
    }
}

/// Whatever is typed, a viewer that followed along sees the same screen as
/// one that opens the terminal now. This is what makes the redraw honest.
#[test]
fn following_along_equals_opening_it_now() -> Outcome {
    let keys: Vec<Vec<u8>> = [
        "a",
        "日",
        "ー",
        "👨‍👩‍👧‍👦",
        "❤️",
        "é",
        "ا",
        " ",
        "1",
        "3",
        "y",
        "echo ",
        "git status",
        "claude",
        "/exit",
        "help",
        "ls",
        "test",
        "\r",
        "\r",
        "\r",
        "\n",
        "\t",
        "\x7f",
        "\x7f",
        "\x15",
        "\x17",
        "\x0c",
        "\x03",
        "\x1b",
        "\x1b[A",
        "\x1b[B",
        "\x1b[C",
        "\x1b[D",
        "\x1b[D",
        "\x1b[H",
        "\x1b[F",
        "\x1b[3~",
        "\x1b[200~x",
        "\x1b[<0;3;4M",
    ]
    .iter()
    .map(|key| key.as_bytes().to_vec())
    .chain([
        paste("one\ntwo\nthree"),
        paste(&"長い文章です。".repeat(60)),
        paste(&"line\n".repeat(40)),
        vec![0xff, 0xe3, 0x81],
        vec![0x80],
    ])
    .collect();
    for seed in 0..60 {
        let mut dice = Dice(seed);
        let size = [(80, 24), (40, 12), (24, 8), (9, 5), (120, 40)][dice.roll(5)];
        let address = ["t1", "t2", "t3", "lab/t1", "lab/t5"][dice.roll(5)];
        let mut herd = DemoHerd::new(0);
        herd.resize(address, size.0, size.1)?;
        let mut viewer = Viewer::new(address, size);
        viewer.follow(&herd)?;
        let mut now = 0;
        for step in 0..150 {
            let key = &keys[dice.roll(keys.len())];
            herd.input(address, key)?;
            if dice.roll(4) == 0 {
                now += dice.roll(4_000) as u64;
                herd.advance(now);
            }
            if dice.roll(3) > 0 {
                viewer.follow(&herd)?;
            }
            if step % 10 == 9 {
                viewer.follow(&herd)?;
                let now = fresh(&herd, address, size)?;
                let (live, now_text) = (viewer.screen.text(), now.text());
                // The two can stand at different heights: a repaint starts at the top.
                let common = live.len().min(now_text.len());
                assert_eq!(
                    live[live.len() - common..],
                    now_text[now_text.len() - common..],
                    "seed {seed} step {step} {address} {size:?}"
                );
                assert_eq!(viewer.screen.cursor().0, now.cursor().0);
            }
        }
    }
    Ok(())
}

#[test]
fn any_bytes_and_any_size_are_safe() -> Outcome {
    let mut dice = Dice(7);
    for size in [(1, 1), (2, 1), (1, 9), (3, 2), (5, 3), (u16::MAX, u16::MAX)] {
        let mut herd = DemoHerd::new(0);
        let addresses: Vec<_> = herd.terminals().map(|t| t.address.clone()).collect();
        for address in &addresses {
            herd.resize(address, size.0, size.1)?;
            let record = herd.terminal(address)?;
            let mut viewer = Viewer::new(address, (record.cols, record.rows));
            for step in 0..60 {
                let bytes: Vec<u8> = (0..dice.roll(40)).map(|_| dice.roll(256) as u8).collect();
                for bytes in [bytes.as_slice(), "日本\r".as_bytes()] {
                    // A random Ctrl-D ends the shell.
                    if herd.terminal(address)?.live() {
                        herd.input(address, bytes)?;
                    }
                }
                herd.advance(step * 500);
                viewer.follow(&herd)?;
            }
        }
    }
    Ok(())
}

#[test]
fn the_lines_for_a_browser_match_the_screen() -> Outcome {
    let mut herd = DemoHerd::new(0);
    herd.resize("t1", 100, 40)?;
    herd.input("t1", b"1")?;
    herd.advance(5_000);
    herd.input("t1", "次は「送料」も見て".as_bytes())?;
    let lines = herd.screen("t1")?;
    let text: Vec<String> = words(&lines.lines)
        .iter()
        .map(|line| line.trim_end().to_owned())
        .collect();
    let screen = fresh(&herd, "t1", (100, 40))?;
    let tail = &text[text.len() - screen.text().len().min(text.len())..];
    assert_eq!(screen.text(), tail);
    assert_eq!(screen.cursor().0, lines.column);
    assert!(text[lines.row].contains("次は「送料」も見て"));
    herd.input("t1", ESC)?;
    herd.input("t1", ENTER)?;
    Ok(())
}
