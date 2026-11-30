use super::Census;
use sheprd_backend::{FrameData, ScrollPosition};
use sheprd_client::protocol::CellData;

fn frame(ordinals: &[usize]) -> FrameData {
    let mut cells = Vec::new();
    for ordinal in ordinals {
        let row = format!("t7:{ordinal:07}");
        for symbol in row.chars().chain(std::iter::repeat(' ')).take(20) {
            cells.push(CellData {
                symbol: symbol.to_string(),
                fg: 0,
                bg: 0,
                modifier: 0,
                skip: false,
                hyperlink: None,
            });
        }
    }
    FrameData {
        width: 20,
        height: 3,
        cells,
        cursor: None,
        hyperlinks: vec![],
        graphics: vec![],
    }
}

fn scroll(offset: usize) -> ScrollPosition {
    ScrollPosition {
        history: 5,
        offset,
        rows: 3,
    }
}

#[test]
fn physical_page_overlap_is_consumed_once() -> crate::Result<()> {
    let mut census = Census::new("t7", 20, 3, 5, 11)?;
    assert_eq!(census.page(&frame(&[3, 4, 5]), scroll(5))?, Some(3));
    assert_eq!(census.page(&frame(&[6, 7, 8]), scroll(2))?, Some(2));
    assert_eq!(census.page(&frame(&[8, 9, 10]), scroll(0))?, None);
    let result = census.finish()?;
    assert_eq!(result.first, "t7:0000003");
    assert_eq!(result.last, "t7:0000010");
    assert_eq!(result.history_rows, 5);
    assert_eq!(result.digest.len(), 64);
    Ok(())
}

#[test]
fn duplicate_gap_and_changed_geometry_fail() -> crate::Result<()> {
    for (bad, reason) in [
        ([5, 7, 8], "duplicate"),
        ([7, 8, 9], "missing or reordered"),
    ] {
        let mut census = Census::new("t7", 20, 3, 5, 11)?;
        census.page(&frame(&[3, 4, 5]), scroll(5))?;
        let result = census.page(&frame(&bad), scroll(2));
        assert!(result.is_err_and(|error| error.to_string().contains(reason)));
    }
    let mut census = Census::new("t7", 20, 3, 5, 11)?;
    let mut wrong = frame(&[3, 4, 5]);
    wrong.width = 19;
    assert!(census.page(&wrong, scroll(5)).is_err());
    assert!(census.finish().is_err());
    Ok(())
}
