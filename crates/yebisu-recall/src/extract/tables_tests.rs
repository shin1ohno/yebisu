//! Tables and panes: what a person reads across, and what one after the other.

use super::{Line, play::Play};

const FULL_SCREEN: &str = "\x1b[?1049h\x1b[H";

#[test]
fn a_table_without_a_frame_is_read_across() {
    // `less` with a file, and `psql` through it: no line closes the table.
    let head = [" id  | name     | took", "-----+----------+--------"];
    for (bar, head) in [("|", &head[..]), ("|", &[]), ("│", &[])] {
        let mut play = Play::new(80, 24);
        let mut frame = String::from(FULL_SCREEN);
        for row in head {
            frame.push_str(&format!("{row}\r\n"));
        }
        let body = |row: usize| format!("job {row:03}  {bar} worker {row} {bar}  7{row} ms\r\n");
        let rows = 23 - head.len();
        frame.extend((0..rows).map(body));
        play.show(frame + ":", 60_000);
        // The next page looks the same but for its numbers, then `q`.
        let next: String = (rows..rows + 23).map(body).collect();
        play.show(format!("\r\x1b[K{next}:"), 3_000);
        play.show("\x1b[?1049l", 1_000);
        for row in 0..rows + 23 {
            let typed = format!("job {row:03} {bar} worker {row} {bar} 7{row} ms");
            assert!(play.finds(&typed), "{typed}");
        }
        // The columns say nothing that the rows do not.
        let alone = |line: &&Line| line.text.trim() == "job 005";
        assert_eq!(play.lines.iter().find(alone), None);
    }
}

/// Midnight Commander: two frames that touch, each with three columns.
fn commander(selected: usize, first: usize) -> String {
    let twice = |panel: String| format!("{panel}{panel}\r\n");
    let line = "─".repeat(28);
    let mut frame = String::from("\x1b[H  Left     File     Command\r\n");
    frame += &twice(format!("┌{line}┐"));
    for row in first..first + 12 {
        let mark = if row == selected { '*' } else { ' ' };
        let panel =
            |name: &str| format!("│{mark}{name}{row:02}   │ 4{row:02}6│Dec {row:02} 10:04│");
        frame += &format!("{}{}\r\n", panel("doc"), panel("mod"));
    }
    frame += &twice(format!("├{line}┤"));
    frame += &twice(format!("│UP--DIR{}│", " ".repeat(21)));
    frame += &twice(format!("└{line}┘"));
    frame + "1Help  2Menu  3View"
}

#[test]
fn a_list_of_files_in_frames_is_read_across() {
    let mut play = Play::new(60, 18);
    play.show("\x1b[?1049h", 10);
    // The bar goes down, and the lists scroll: neither makes panes of columns.
    for step in 0..20_usize {
        play.show(commander(step, step.saturating_sub(11)), 400);
    }
    for row in 0..20 {
        for name in ["doc", "mod"] {
            let typed = format!("{name}{row:02} 4{row:02}6 Dec {row:02} 10:04");
            assert!(play.finds(&typed), "{typed}");
        }
    }
}

#[test]
fn panes_that_scroll_on_their_own_are_not_read_across() {
    let mut play = Play::new(61, 12);
    play.show("\x1b[?1049h", 10);
    for step in 0..100 {
        let mut frame = String::from("\x1b[H");
        for row in 0..11 {
            frame.push_str(&format!(
                "a paragraph that stays, line {row:<2}│out {}\x1b[K\r\n",
                step + row
            ));
        }
        play.show(frame, 200);
    }
    let texts = play.texts();
    let stays = texts.iter().filter(|text| text.contains("line 7"));
    // Once as a part of the first screen, and once in its pane.
    assert!(stays.count() <= 3, "{texts:?}");
    assert!(play.finds("out 104"));
}

#[test]
fn a_sentence_goes_on_inside_its_pane_or_cell() {
    let rows = [
        "この文は左の列の端で折り返され │ 状態 │",
        "て次の行に続いています         │ 失敗 │",
        "the words of this one break at │ 成功 │",
        "a blank and go on below it     │ 成功 │",
        "short                          │ 失敗 │",
        "too                            │ 失敗 │",
        "of no meaning                  │ 失敗 │",
        "and so on                      │ 失敗 │",
        "until the end                  │ 失敗 │",
    ];
    let mut play = Play::new(60, 10);
    play.show(format!("{FULL_SCREEN}{}", rows.join("\r\n")), 3_000);
    assert!(play.finds("折り返されて次の行"));
    assert!(play.finds("break at a blank and go on"));
    assert!(play.finds("次の行に続いています │ 失敗"));
}

#[test]
fn a_sentence_is_whole_although_its_pane_scrolls() {
    // Each step takes the upper rows of a wrapped line first.
    let words = |line: usize| {
        format!("{line}行目は区画の右の端で折り返されて、次の行の終わり{line}まで続きます。")
    };
    let rows: Vec<String> = (0..40)
        .flat_map(|line| {
            let chars: Vec<char> = words(line).chars().collect();
            let part = |part: &[char]| part.iter().collect::<String>();
            [part(&chars[..19]), part(&chars[19..])]
        })
        .collect();
    let mut play = Play::new(60, 12);
    play.show("\x1b[?1049h", 10);
    let mut first = 0;
    for step in 0.. {
        let mut frame = String::from("\x1b[H");
        for row in 0..11 {
            let left = if row == 3 { step } else { row };
            let right = rows.get(first + row).map_or("", |row| row);
            frame.push_str(&format!("left {left:<14}│{right}\x1b[K\r\n"));
        }
        play.show(frame, 150);
        first += [1, 2, 9, 1, 4][step % 5];
        if first >= rows.len() {
            break;
        }
    }
    for line in 0..40 {
        assert!(play.finds(&words(line)), "{line}");
    }
}

/// A table as agents print it, between other text on the normal screen.
const REPORT: &str = "結果は次の通りです。\r\n\
    ┌──────────┬──────────────────────┬────────┐\r\n\
    │ 項目     │ 内容                 │ 結果   │\r\n\
    ├──────────┼──────────────────────┼────────┤\r\n\
    │ 記録     │ 夜の間に動いた端末を │ 成功   │\r\n\
    │          │ すべて保存しました。 │        │\r\n\
    ├──────────┼──────────────────────┼────────┤\r\n\
    │ search   │ finds a phrase that  │ passed │\r\n\
    │          │ runs over two rows   │        │\r\n\
    └──────────┴──────────────────────┴────────┘\r\n\
    以上です。\r\n";

#[test]
fn a_sentence_goes_on_inside_a_cell_on_the_normal_screen() {
    let mut play = Play::new(60, 20);
    play.show(REPORT, 3_000);
    for typed in [
        "端末をすべて保存",
        "a phrase that runs over",
        "記録 │ 夜の間に動いた端末を │ 成功",
    ] {
        assert!(play.finds(typed), "{typed}");
    }
    // Drawn again, it writes nothing more.
    let count = play.lines.len();
    play.show(format!("\x1b[2J\x1b[H{REPORT}"), 3_000);
    assert_eq!(play.end().len(), count);
    // The row and its cell lead to the same moment.
    let spans = play.spans("すべて保存しました。");
    assert_eq!(spans, [(0, 3_000), (0, 3_000)]);
}

#[test]
fn the_values_of_a_long_list_are_not_sentences() {
    let mut list = String::new();
    for row in 0..12 {
        list.push_str(&format!(
            "│ {row:02} │ fix flaky test {row:02} │ done │\r\n"
        ));
    }
    let mut play = Play::new(60, 20);
    play.show(list, 3_000);
    assert_eq!(play.texts().len(), 12);
}
