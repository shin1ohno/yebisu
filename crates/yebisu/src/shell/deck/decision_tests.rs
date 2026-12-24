//! Choices that do not fit turn the page, and none is lost.
use super::page_of;

#[test]
fn every_choice_is_on_some_page() {
    assert_eq!(page_of(4, 4, 0), (0, 4));
    assert_eq!(page_of(4, 4, 7), (0, 4));
    for (count, fit) in [(5, 4), (9, 3), (64, 5), (3, 2)] {
        let pages = count_pages(count, fit);
        let shown = (0..pages)
            .flat_map(|page| {
                let (from, to) = page_of(count, fit, page);
                assert!(to - from < fit, "one row turns the page");
                from..to
            })
            .collect::<Vec<_>>();
        assert_eq!(shown, (0..count).collect::<Vec<_>>());
        assert_eq!(page_of(count, fit, pages), page_of(count, fit, 0));
    }
}

fn count_pages(count: usize, fit: usize) -> usize {
    count.div_ceil(fit - 1)
}
