//! Which rows belong together.

use super::*;

fn page(rows: &[&str]) -> (Page, Vec<Piece>) {
    let (mut page, mut all) = (Page::default(), Vec::new());
    for (at, row) in rows.iter().enumerate() {
        page.push_text(row, at as u64 * 1_000);
        pieces(&page, at, &mut all);
    }
    (page, all)
}

fn joined(rows: &[&str]) -> Vec<String> {
    let (page, pieces) = page(rows);
    chains(&page, &pieces, |_| true)
        .into_iter()
        .map(|chain| chain.text)
        .collect()
}

#[test]
fn a_row_is_cut_at_its_frames() {
    let (page, pieces) = page(&["  │ one two │日本 │  end ", "", "plain  "]);
    let texts: Vec<_> = pieces
        .iter()
        .map(|piece| (piece.row, piece.lane, &page.text[piece.text.clone()]))
        .collect();
    assert_eq!(
        texts,
        [
            (0, 3, "one two"),
            (0, 13, "日本"),
            (0, 19, "end"),
            (2, 0, "plain")
        ]
    );
    assert_eq!(pieces[1].frame, Some(18));
}

#[test]
fn full_rows_of_a_box_are_one_text() {
    assert_eq!(
        joined(&[
            "│ key sk-ant-Zx8 │",
            "│ Qw7Er6Ty5Ui4Op │",
            "│ 3As ok         │"
        ]),
        ["key sk-ant-Zx8Qw7Er6Ty5Ui4Op3As ok"]
    );
    assert_eq!(
        joined(&[
            "│ key sk-ant-Zx8 │ Zx8Qw7Er6 │",
            "│ Qw7            │ Ty5Ui4Op3 │"
        ]),
        ["key sk-ant-Zx8Qw7", "Zx8Qw7Er6Ty5Ui4Op3"]
    );
}

#[test]
fn rows_that_end_early_are_not() {
    assert_eq!(
        joined(&["│ a short row    │", "│ another one    │"]),
        Vec::<String>::new()
    );
    // Without a frame a word is not the rest of a value.
    assert_eq!(
        joined(&["token ghp_a1B2c3D4e5", "Compiling the crate"]),
        Vec::<String>::new()
    );
    assert_eq!(
        joined(&["  ghp_a1B2c3D4e5F6g7", "  H8i9J0k1L2m3"]),
        ["ghp_a1B2c3D4e5F6g7H8i9J0k1L2m3"]
    );
}

#[test]
fn a_range_of_a_chain_goes_back_to_the_page() {
    let (page, pieces) = page(&[
        "│ key sk-ant-Zx8 │",
        "│ Qw7Er6Ty5Ui4Op │",
        "│ 3As ok         │",
    ]);
    let chains = chains(&page, &pieces, |_| true);
    let chain = &chains[0];
    assert_eq!(chain.crosses(&(0..5)), None);
    assert_eq!(chain.crosses(&(4..31)), Some(true));
    let parts: Vec<_> = chain
        .in_page(&(4..31))
        .into_iter()
        .map(|range| &page.text[range])
        .collect();
    assert_eq!(parts, ["sk-ant-Zx8", "Qw7Er6Ty5Ui4Op", "3As"]);
}

#[test]
fn a_bar_is_a_frame_only_below_another() {
    let texts = |rows: &[&str]| -> Vec<String> {
        let (page, pieces) = page(rows);
        let texts = pieces.iter().filter(|piece| piece.row == 1);
        texts
            .map(|piece| page.text[piece.text.clone()].to_owned())
            .collect()
    };
    assert_eq!(texts(&["ok", "cat a | sort", "b"]), ["cat a | sort"]);
    assert_eq!(texts(&["| a | b |", "| c | d |"]), ["c", "d"]);
    assert_eq!(texts(&["+---+---+", "| c | d |", "+---+---+"]), ["c", "d"]);
    // The rest of the value stands at the edge of the pane, not behind the bar.
    assert_eq!(
        joined(&[
            "web-1 | up            │ other",
            "web-1 | key sk-ant-Zx8│ pane",
            "Qw7Er6Ty5Ui4Op3As2    │ here",
        ]),
        ["key sk-ant-Zx8Qw7Er6Ty5Ui4Op3As2"]
    );
}

#[test]
fn marks_of_a_row_are_no_part_of_a_text() {
    const FIRST: &str = "key ghp_a1B2c3D4e5";
    const REST: &str = "F6g7H8i9J0k1L2";
    for (above, below, after) in [
        ("# ", "# ", ""),
        ("+ ", "+ ", ""),
        ("> ", "> ", ""),
        ("  1 ", "\u{21aa} ", ""),
        ("12:00:01 ", "12:00:02 ", ""),
        ("2026-12-25 12:00:01 INFO ", "2026-12-25 12:00:01 INFO ", ""),
        ("* ", "* ", " *"),
        ("", "", " \\"),
        ("", "", "\\"),
        ("x = \"", "    \"", "\" +"),
    ] {
        let rows = [
            format!("{above}{FIRST}{after}"),
            format!("{below}{REST}{after}"),
        ];
        let found = joined(&[&rows[0], &rows[1]]);
        assert!(
            found.len() == 1 && found[0].contains("ghp_a1B2c3D4e5F6g7H8i9J0k1L2"),
            "{rows:?}: {found:?}"
        );
    }
}

#[test]
fn text_in_columns_is_cut_where_two_rows_begin_again() {
    let texts = |rows: &[&str]| -> Vec<(usize, String)> {
        let (page, _) = page(rows);
        let pieces = columns(&page, 0..rows.len()).into_iter();
        pieces
            .map(|piece| (piece.row, page.text[piece.text].to_owned()))
            .collect()
    };
    let cut = texts(&["ghp_a1B2c3   running tests", "D4e5F6g7H8   ok", "end"]);
    assert_eq!(
        cut,
        [
            (0, "ghp_a1B2c3".to_owned()),
            (0, "running tests".to_owned()),
            (1, "D4e5F6g7H8".to_owned()),
            (1, "ok".to_owned()),
        ]
    );
    assert_eq!(texts(&["a  b", "abc  d"]), []);
    assert_eq!(texts(&["one two", "one two"]), []);
    assert_eq!(texts(&[]), []);
}

#[test]
fn cells_are_what_a_person_sees() {
    let of = |text: &str| -> Vec<(String, usize, bool)> {
        let cells = cells(text).into_iter();
        cells
            .map(|cell| (text[cell.bytes].to_owned(), cell.start, cell.last))
            .collect()
    };
    assert_eq!(
        of(" name | API key  日本  x"),
        [
            ("name".to_owned(), 1, true),
            ("API key".to_owned(), 8, false),
            ("日本".to_owned(), 17, false),
            ("x".to_owned(), 23, true),
        ]
    );
    assert_eq!(of("  | "), []);
}
