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
    chains(&page, &pieces)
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
    let chains = chains(&page, &pieces);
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
