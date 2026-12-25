use super::*;
use crate::shell::night::fake;

const FACE: Face = Face {
    width: 0.6,
    line: 1.25,
};

fn area(width: f32, height: f32) -> Size<Pixels> {
    size(px(width), px(height))
}

#[test]
fn a_whole_screen_is_inside_the_window_at_any_size() {
    for (width, height) in [
        (1376., 760.),
        (744., 800.),
        (375., 560.),
        (320., 200.),
        (1000., 90.),
    ] {
        for (cols, rows) in [(200, 120), (80, 24), (100, 30), (300, 20), (20, 200)] {
            let fit = Fit::whole(FACE, cols, rows, area(width, height));
            let extent = fit.size(cols, rows);
            let fits = extent.width <= px(width) && extent.height <= px(height);
            assert!(
                fits || fit.font == SMALLEST,
                "{cols}x{rows} in {width}x{height}: {fit:?}"
            );
            assert!(fit.font <= LARGEST);
            assert_eq!(fit.font % STEP, 0.);
        }
    }
    // Nothing recorded, nothing to divide by.
    assert_eq!(Fit::whole(FACE, 0, 0, area(0., 0.)).font, SMALLEST);
}

/// The size of an agent without a viewer: its screen opens so that it can be
/// read, as wide as the window where that is enough.
#[test]
fn a_screen_too_large_to_read_is_enlarged() {
    let zoom = |area, cols, rows| {
        let whole = Fit::whole(FACE, cols, rows, area);
        (Zoom::Auto.enlarges(whole), whole.font)
    };
    let large = area(1376., 746.);
    assert!(zoom(large, 200, 120).0, "{:?}", zoom(large, 200, 120));
    assert!(!zoom(large, 100, 30).0);
    let fit = Fit::legible(FACE, 200, 13., large);
    assert_eq!(fit.font, 11.25);
    assert!(fit.size(200, 120).width <= large.width);
    // On a small window reading comes before seeing every column.
    assert_eq!(Fit::legible(FACE, 200, 13., area(375., 500.)).font, LEGIBLE);
    // Never larger than the terminal's own text.
    assert_eq!(Fit::legible(FACE, 40, 13., large).font, 13.);
}

/// Words that stand there many times: the newest ones are the hit, all of
/// their rows.
#[test]
fn the_newest_words_are_the_ones_opened() {
    let mut picture = fake::picture(fake::NOW, 1);
    picture.frame = Arc::new(fake::frame(
        20,
        4,
        &["空き 容量", "x 空き", "容量 y", "空き容量"],
    ));
    let mark = |row, columns| crate::recordings::play::Mark { row, columns };
    picture.marks = Arc::new([mark(0, 0..9), mark(1, 2..6), mark(2, 0..4)]);
    assert_eq!(newest(&picture, "空き 容量"), 1);
    picture.marks = Arc::new([mark(0, 0..9), mark(3, 0..8)]);
    assert_eq!(newest(&picture, "空き容量"), 1);
    let fit = Fit::at(FACE, 20.);
    assert_eq!(reveal(&picture, fit, area(400., 75.)).y, px(-25.));
    // Nothing marked, or a quote that is not what is marked.
    picture.marks = Arc::default();
    assert_eq!(newest(&picture, "空き容量"), 0);
    picture.marks = Arc::new([mark(9, 0..9)]);
    assert_eq!(newest(&picture, "空き容量"), 0);
}

#[test]
fn playing_follows_what_the_program_writes() {
    let mut picture = fake::picture(fake::NOW, 1);
    let mut frame = (*picture.frame).clone();
    frame.cursor = Some(sheprd_client::protocol::CursorState {
        x: 0,
        y: 25,
        visible: true,
        shape: Default::default(),
    });
    picture.frame = Arc::new(frame);
    let fit = Fit::at(FACE, 20.);
    let shown = area(600., 300.);
    let top = |y: f32| point(px(0.), px(y));
    assert!(!sees_cursor(&picture, fit, shown, top(0.)));
    assert!(sees_cursor(&picture, fit, shown, top(-450.)));
    picture.marks = Arc::default();
    let start = reveal(&picture, fit, shown);
    assert!(sees_cursor(&picture, fit, shown, start), "{start:?}");
}

#[test]
fn an_enlarged_screen_starts_at_the_marked_words() {
    let mut picture = fake::picture(fake::NOW, 1);
    let fit = Fit::at(FACE, 20.);
    // 1200 by 750 points; the mark is in row 10, columns 2 to 42.
    let shown = area(600., 300.);
    let start = reveal(&picture, fit, shown);
    assert_eq!(start, point(px(0.), px(100. - 250.)));
    // The mark is on the screen now.
    let top = px(10. * fit.line) + start.y;
    assert!(top >= px(0.) && top + px(fit.line) <= shown.height);
    // Without one, the end of the screen is where a program writes.
    picture.marks = Arc::default();
    assert_eq!(reveal(&picture, fit, shown).y, px(300. - 750.));
    // What fits is not moved.
    assert_eq!(
        reveal(&picture, Fit::at(FACE, 5.), shown),
        point(px(0.), px(0.))
    );
}
