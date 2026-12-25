//! Commands against the pinned emulator: where pictures are after the text
//! around them moved.
use super::*;
use sheprd_backend::Size;
use sheprd_terminal::Damage;
use std::time::{Duration, Instant};

pub(in crate::core::pictures) struct Screen {
    pub(in crate::core::pictures) emulator: Emulator,
    pub(in crate::core::pictures) board: Board,
}

/// Left, top, width and height in cells, and the blue of the first pixel.
type Seen = (f32, f32, f32, f32, u8);

impl Screen {
    pub(in crate::core::pictures) fn new(cols: u16, rows: u16) -> Self {
        let size = Size::new(cols, rows).unwrap_or_else(|e| panic!("size: {e}"));
        Self {
            emulator: Emulator::new(size, 50),
            board: Board::default(),
        }
    }

    pub(in crate::core::pictures) fn feed(&mut self, output: &str) {
        self.board.feed(&mut self.emulator, output.as_bytes());
    }

    pub(in crate::core::pictures) fn feed_bytes(&mut self, output: &[u8]) {
        self.board.feed(&mut self.emulator, output);
    }

    /// Prints `output`, waits for its images and draws.
    pub(in crate::core::pictures) fn print(&mut self, output: &str) -> Vec<Seen> {
        self.feed(output);
        self.settle();
        self.seen()
    }

    pub(in crate::core::pictures) fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        self.board.poll();
        while !self.board.idle() {
            assert!(Instant::now() < deadline, "an image is not decoded");
            std::thread::sleep(Duration::from_millis(1));
            self.board.poll();
        }
    }

    /// Draws what is there now, decoded or not.
    pub(in crate::core::pictures) fn seen(&mut self) -> Vec<Seen> {
        let mut update = match self.emulator.take_damage() {
            Damage::Full(frame) => SurfaceUpdate::Frame(frame),
            Damage::Rows { rows, cursor } => SurfaceUpdate::Rows { cursor, rows },
        };
        self.board.strip(&mut update);
        self.board.changed();
        let items = self.board.shown.iter();
        items
            .map(|item| {
                let blue = item.picture.image.pixels().first().copied();
                let at = (item.left, item.top, item.width, item.height);
                (at.0, at.1, at.2, at.3, blue.unwrap_or_default())
            })
            .collect()
    }

    fn cursor(&self) -> (u16, u16) {
        let cursor = self.emulator.frame().cursor;
        cursor.map_or((0, 0), |cursor| (cursor.x, cursor.y))
    }

    pub(in crate::core::pictures) fn resize(&mut self, cols: u16, rows: u16) {
        let size = Size::new(cols, rows).unwrap_or_else(|e| panic!("size: {e}"));
        self.emulator.resize(size);
    }

    pub(in crate::core::pictures) fn answers(&mut self) -> Vec<String> {
        std::iter::from_fn(|| self.board.answer())
            .map(|answer| String::from_utf8_lossy(&answer).into_owned())
            .collect()
    }

    pub(in crate::core::pictures) fn text(&self) -> String {
        let mut frame = self.emulator.frame();
        marks::take(&mut frame.cells);
        frame
            .cells
            .iter()
            .map(|cell| cell.symbol.as_str())
            .collect()
    }
}

/// One pixel of blue `blue`, with `keys` besides its format and size.
fn dot(keys: &str, blue: u8) -> String {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let data = STANDARD.encode([0, 0, blue]);
    format!("\x1b_Gf=24,s=1,v=1,{keys};{data}\x1b\\")
}

#[test]
fn f39_a_picture_scrolls_with_its_text_and_comes_back_in_history() {
    let mut screen = Screen::new(20, 6);
    let seen = screen.print(&format!("one\r\n{}", dot("a=T,c=4,r=3", 9)));
    assert_eq!(seen, [(0., 1., 4., 3., 9)]);
    // The cursor stands after the picture's last row.
    assert_eq!(screen.cursor(), (4, 3));
    assert_eq!(screen.print("\r\na\r\nb\r\nc"), [(0., 0., 4., 3., 9)]);
    // Its first rows are above the screen.
    assert_eq!(screen.print("\r\nd\r\ne"), [(0., -2., 4., 3., 9)]);
    assert_eq!(screen.print("\r\nf"), []);
    screen.emulator.scroll(Scroll::Lines(3));
    assert_eq!(screen.seen(), [(0., 0., 4., 3., 9)]);
    screen.emulator.scroll(Scroll::Bottom);
    assert_eq!(screen.seen(), []);
    assert!(screen.text().starts_with('a'), "{}", screen.text());
}

#[test]
fn f39_a_picture_printed_while_the_view_is_in_history_lands_at_the_live_cursor() {
    let mut screen = Screen::new(20, 4);
    screen.print("1\r\n2\r\n3\r\n4\r\n5\r\n6");
    screen.emulator.scroll(Scroll::Lines(2));
    assert_eq!(screen.print(&dot("a=T,c=2,r=1", 9)), []);
    assert_eq!(screen.emulator.scroll_metrics().offset, 2);
    screen.emulator.scroll(Scroll::Bottom);
    assert_eq!(screen.seen(), [(1., 3., 2., 1., 9)]);
}

#[test]
fn f39_a_picture_at_the_bottom_makes_room_and_one_at_the_edge_wraps_the_cursor() {
    let mut screen = Screen::new(10, 4);
    let seen = screen.print(&format!("\x1b[4;1H{}", dot("a=T,c=2,r=3", 9)));
    assert_eq!(seen, [(0., 1., 2., 3., 9)]);
    assert_eq!(screen.cursor(), (2, 3));
    let mut screen = Screen::new(10, 4);
    assert_eq!(
        screen.print(&format!("\x1b[1;9H{}", dot("a=T,c=4,r=1", 9))),
        [(8., 0., 4., 1., 9)]
    );
    assert_eq!(screen.cursor(), (0, 1));
    // In the last column, with and without a wrap that waits.
    for before in ["\x1b[2;10H", "\x1b[2;10Hx"] {
        let mut screen = Screen::new(10, 4);
        let seen = screen.print(&format!("{before}{}", dot("a=T,c=1,r=2,C=1", 9)));
        assert_eq!(seen, [(9., 1., 1., 2., 9)], "{before:?}");
        screen.print("y");
        let wrapped = before.ends_with('x');
        assert_eq!(screen.cursor(), if wrapped { (1, 2) } else { (9, 1) });
    }
}

#[test]
fn f39_a_picture_can_leave_the_cursor_and_the_text_where_they_are() {
    let mut screen = Screen::new(10, 5);
    let seen = screen.print(&format!("ab\r\ncd\x1b[1;2H{}X", dot("a=T,c=2,r=9,C=1", 9)));
    assert_eq!(seen, [(1., 0., 2., 9., 9)]);
    assert_eq!(screen.cursor(), (2, 0));
    assert!(
        screen.text().starts_with("aX        cd"),
        "{}",
        screen.text()
    );
    // Rows other than its first keep it known.
    assert_eq!(screen.print("\x1b[5;1H\n\n"), [(1., -2., 2., 9., 9)]);
    // Origin mode: only the first row can be marked, and nothing moves.
    let mut screen = Screen::new(10, 6);
    screen.print("\x1b[2;5r\x1b[?6h\x1b[2;1H");
    assert_eq!(screen.cursor(), (0, 2));
    let seen = screen.print(&dot("a=T,c=2,r=2,C=1", 9));
    assert_eq!((seen, screen.cursor()), (vec![(0., 2., 2., 2., 9)], (0, 2)));
}

#[test]
fn f39_a_scroll_region_moves_only_the_pictures_in_it() {
    let mut screen = Screen::new(10, 6);
    let both = format!(
        "\x1b[1;1H{}\x1b[4;1H{}\x1b[3;6r",
        dot("a=T,c=1,r=1", 1),
        dot("a=T,c=1,r=1", 2)
    );
    screen.print(&both);
    assert_eq!(
        screen.print("\x1b[6;1H\n"),
        [(0., 0., 1., 1., 1), (0., 2., 1., 1., 2)]
    );
    assert_eq!(screen.print("\n"), [(0., 0., 1., 1., 1)]);
}

#[test]
fn f39_resize_and_reflow_keep_a_picture_at_its_text() {
    let mut screen = Screen::new(20, 6);
    screen.print(&format!("{}\r\n{}", "x".repeat(18), dot("a=T,c=2,r=2", 9)));
    screen.resize(9, 6);
    // The line above takes two rows now, the first of them in history.
    assert_eq!(screen.emulator.scroll_metrics().history, 1);
    assert_eq!(screen.seen(), [(0., 1., 2., 2., 9)]);
    assert_eq!(screen.text()[..10], *"xxxxxxxxx ");
    screen.resize(20, 6);
    assert_eq!(screen.seen(), [(0., 1., 2., 2., 9)]);
    screen.resize(20, 2);
    assert_eq!(screen.seen(), [(0., 0., 2., 2., 9)]);
    // Text below it that takes more rows moves it up.
    let mut screen = Screen::new(20, 6);
    let picture = dot("a=T,c=2,r=1", 9);
    screen.print(&format!("a\r\nb\r\n{picture}\r\n{}", "y".repeat(18)));
    assert_eq!(screen.seen(), [(0., 2., 2., 1., 9)]);
    screen.resize(9, 6);
    assert_eq!(screen.seen(), [(0., 1., 2., 1., 9)]);
}

#[test]
fn f39_clearing_drops_a_picture_rather_than_leaving_it_in_a_wrong_place() {
    let mut screen = Screen::new(10, 4);
    let picture = dot("a=T,c=2,r=1", 9);
    screen.print(&picture);
    assert_eq!(screen.print("\x1b[H\x1b[2J"), []);
    assert_eq!(screen.print(&picture).len(), 1);
    assert_eq!(screen.print("\x1b[H\x1b[J"), []);
    assert_eq!(screen.print(&picture).len(), 1);
    assert_eq!(screen.print("\x1bcnew"), []);
    assert!(screen.board.stores[0].images.is_empty());
}

#[test]
fn f39_the_alternate_screen_has_its_own_pictures() {
    let mut screen = Screen::new(10, 4);
    screen.print(&dot("a=T,i=1,c=2,r=1", 1));
    assert_eq!(screen.print("\x1b[?1049h"), []);
    screen.answers();
    // The main screen's image is not known here.
    screen.print("\x1b_Ga=p,i=1\x1b\\");
    assert_eq!(
        screen.answers(),
        ["\x1b_Gi=1;ENOENT:no such image\x1b\\".to_owned()]
    );
    let seen = screen.print(&format!("\x1b[3;1H{}", dot("a=T,i=1,c=1,r=1", 2)));
    assert_eq!(seen, [(0., 2., 1., 1., 2)]);
    assert_eq!(screen.print("\x1b[?1049l"), [(0., 0., 2., 1., 1)]);
    // Back again it is empty, as its text is.
    assert_eq!(screen.print("\x1b[?1049h"), []);
    assert!(screen.board.stores[1].images.is_empty());
}

#[test]
fn f39_a_picture_takes_its_own_size_or_the_cells_asked_for() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let mut screen = Screen::new(40, 20);
    let raw = STANDARD.encode(vec![7; 30 * 40 * 3]);
    let store = format!("\x1b_Ga=t,f=24,s=30,v=40,i=1;{raw}\x1b\\");
    screen.print(&store);
    // The cursor goes past the cells it covers.
    screen.print("\x1b[1;1H\x1b_Ga=p,i=1\x1b\\");
    assert_eq!(screen.cursor(), (3, 1));
    let mut place = |keys: &str| {
        screen.print(&format!(
            "\x1b_Ga=d\x1b\\\x1b[1;1H\x1b_Ga=p,i=1,{keys}\x1b\\"
        ))[0]
    };
    // Cells are 10 x 20 pixels here.
    assert_eq!(place("p=1"), (0., 0., 3., 2., 7));
    assert_eq!(place("c=6"), (0., 0., 6., 4., 7));
    assert_eq!(place("r=1"), (0., 0., 1.5, 1., 7));
    assert_eq!(place("c=2,r=5"), (0., 0., 2., 5., 7));
    assert_eq!(place("x=10,y=20,w=100,h=10"), (0., 0., 2., 0.5, 7));
    assert_eq!(place("X=5,Y=10"), (0.5, 0.5, 3., 2., 7));
    screen.print("\x1b_Ga=p,i=1,x=30\x1b\\\x1b_Ga=p,i=1,c=5000\x1b\\\x1b_Ga=p,i=1,P=1\x1b\\");
    let answers = screen.answers();
    assert!(answers[answers.len() - 3].contains("EINVAL"));
    assert!(answers[answers.len() - 2].contains("EFBIG"));
    assert!(answers[answers.len() - 1].contains("ENOTSUP"));
}

#[test]
fn f39_every_delete_takes_what_it_names() {
    let grid = || {
        let mut screen = Screen::new(20, 10);
        let mut output = String::new();
        // Pictures 1 to 4 of 2 x 2 cells at (0,0), (4,0), (0,4), (4,4).
        for (id, at) in [(1, "1;1"), (2, "1;5"), (3, "5;1"), (4, "5;5")] {
            let keys = format!("a=T,i={id},p={id},z={id},c=2,r=2,q=2");
            output += &format!("\x1b[{at}H{}", dot(&keys, id));
        }
        screen.print(&output);
        screen
    };
    for (delete, left, kept) in [
        ("a=d", vec![], 4),
        ("a=d,d=A", vec![], 0),
        ("a=d,d=i,i=2", vec![1, 3, 4], 4),
        ("a=d,d=I,i=2", vec![1, 3, 4], 3),
        ("a=d,d=i,i=2,p=9", vec![1, 2, 3, 4], 4),
        ("a=d,d=I,i=2,p=2", vec![1, 3, 4], 3),
        ("a=d,d=i", vec![1, 2, 3, 4], 4),
        ("a=d,d=c", vec![1, 2, 3], 4),
        ("a=d,d=p,x=5,y=2", vec![1, 3, 4], 4),
        ("a=d,d=P,x=5,y=2", vec![1, 3, 4], 3),
        ("a=d,d=p,x=4,y=2", vec![1, 2, 3, 4], 4),
        ("a=d,d=p,x=3,y=2", vec![1, 2, 3, 4], 4),
        ("a=d,d=y,y=3", vec![1, 2, 3, 4], 4),
        ("a=d,d=q,x=5,y=2,z=1", vec![1, 2, 3, 4], 4),
        ("a=d,d=q,x=5,y=2,z=2", vec![1, 3, 4], 4),
        ("a=d,d=x,x=1", vec![2, 4], 4),
        ("a=d,d=X,x=1", vec![2, 4], 2),
        ("a=d,d=y,y=6", vec![1, 2], 4),
        ("a=d,d=z,z=3", vec![1, 2, 4], 4),
        ("a=d,d=Z,z=3", vec![1, 2, 4], 3),
        ("a=d,d=r,x=2,y=3", vec![1, 4], 4),
        ("a=d,d=R,x=2,y=3", vec![1, 4], 2),
        ("a=d,d=f,i=1", vec![1, 2, 3, 4], 4),
        ("a=d,d=x", vec![1, 2, 3, 4], 4),
    ] {
        let mut screen = grid();
        // Into the last picture, for `c`.
        let seen = screen.print(&format!("\x1b[6;6H\x1b_G{delete}\x1b\\"));
        let blues: Vec<u8> = seen.iter().map(|seen| seen.4).collect();
        assert_eq!(blues, left, "{delete}");
        assert_eq!(screen.board.stores[0].images.len(), kept, "{delete}");
        assert!(screen.answers().is_empty());
    }
    // By number: the newest of two.
    let mut screen = Screen::new(20, 10);
    screen.print(&(dot("a=T,I=5,c=1,r=1", 1) + &dot("a=T,I=5,c=1,r=1", 2)));
    assert_eq!(
        screen.answers(),
        ["\x1b_Gi=1,I=5;OK\x1b\\", "\x1b_Gi=2,I=5;OK\x1b\\"]
    );
    let seen = screen.print("\x1b_Ga=d,d=N,I=5\x1b\\");
    assert_eq!(seen, [(0., 0., 1., 1., 1)]);
}

#[test]
fn f39_a_picture_out_of_sight_survives_a_delete_of_the_visible_ones() {
    let mut screen = Screen::new(10, 3);
    screen.print(&dot("a=T,i=1,c=1,r=1", 1));
    screen.print("\r\n\n\n\n");
    screen.print("\x1b_Ga=d,d=A\x1b\\");
    screen.emulator.scroll(Scroll::Top);
    assert_eq!(screen.seen(), [(0., 0., 1., 1., 1)]);
}

#[test]
fn f39_answers_keep_the_order_and_a_query_stores_nothing() {
    let mut screen = Screen::new(10, 4);
    screen.print(
        &[
            dot("a=q,i=31", 1),
            "\x1b_Ga=q,i=32,t=f;L2V0Yy9wYXNzd2Q=\x1b\\".into(),
            "\x1b_Ga=q,i=33,f=24,s=1,v=1;AAA=\x1b\\".into(),
            dot("a=t,i=1", 1),
            "\x1b_Ga=p,i=1,p=4\x1b\\".into(),
            "\x1b_Ga=f,i=1;AAAA\x1b\\".into(),
            dot("a=T", 1),
            "\x1b_Ga=T,i=2,f=100;AAAA\x1b\\".into(),
        ]
        .concat(),
    );
    assert_eq!(
        screen.answers(),
        [
            "\x1b_Gi=31;OK\x1b\\",
            "\x1b_Gi=32;EPERM:only direct transmission is allowed\x1b\\",
            "\x1b_Gi=33;ENODATA:insufficient image data\x1b\\",
            "\x1b_Gi=1;OK\x1b\\",
            "\x1b_Gi=1,p=4;OK\x1b\\",
            "\x1b_Gi=1;ENOTSUP:not supported\x1b\\",
            "\x1b_Gi=2;EBADPNG:not a readable PNG image\x1b\\",
        ]
    );
    let ids: Vec<u32> = screen.board.stores[0].images.iter().map(|i| i.id).collect();
    assert_eq!(ids, [1, 0]);
    // Answers a program prints again are not answered.
    screen.print("\x1b_Gi=31;OK\x1b\\\x1b_Gi=32;EPERM:no\x1b\\");
    assert!(screen.answers().is_empty());
    screen.board.silent = true;
    screen.print(&dot("a=q,i=31", 1));
    assert!(screen.answers().is_empty());
}

/// The whole delete, and the picture in its place, in one synchronized
/// update: no frame between them is without a picture.
#[test]
fn issue_1218_a_picture_replaced_in_a_synchronized_update_never_leaves_an_empty_frame() {
    let mut screen = Screen::new(10, 4);
    let old = [(0., 0., 2., 1., 1)];
    assert_eq!(screen.print(&dot("a=T,i=1,c=2,r=1", 1)), old);
    screen.feed("\x1b[?2026h\x1b_Ga=d,d=A\x1b\\\x1b[H");
    assert!(screen.board.held());
    assert!(screen.board.changed().is_none(), "a held update is shown");
    assert_eq!(screen.board.shown.len(), 1);
    screen.feed(&dot("a=T,i=2,c=2,r=1", 2));
    screen.feed("\x1b[?2026l");
    assert!(!screen.board.held());
    // Its picture is not read yet.
    assert_eq!(screen.seen(), old);
    screen.settle();
    assert_eq!(screen.seen(), [(0., 0., 2., 1., 2)]);
}

#[test]
fn issue_1844_a_delete_and_the_next_picture_in_one_update_show_no_empty_frame() {
    let mut screen = Screen::new(10, 4);
    for blue in 1..=20 {
        let id = 1 + blue % 2;
        screen.feed(&format!(
            "\x1b[?2026h\x1b_Ga=d,d=A\x1b\\\x1b[H{}\x1b[?2026l",
            dot(&format!("a=T,i={id},c=2,r=1"), blue)
        ));
        let seen = screen.seen();
        assert_eq!(seen.len(), usize::from(blue > 1), "picture {blue}");
        screen.settle();
        assert_eq!(screen.seen(), [(0., 0., 2., 1., blue)]);
    }
    // A delete alone still empties the screen.
    assert_eq!(screen.print("\x1b_Ga=d\x1b\\"), []);
}

#[test]
fn issue_1830_a_failed_update_leaves_the_picture_that_was_there() {
    let mut screen = Screen::new(10, 4);
    let old = [(0., 0., 2., 1., 1)];
    screen.print(&dot("a=T,i=1,c=2,r=1", 1));
    screen.answers();
    screen.feed("\x1b[H\x1b_Ga=T,i=1,c=2,r=1,f=24,o=z,s=1,v=1;AAAA\x1b\\");
    assert_eq!(screen.seen(), old);
    screen.settle();
    assert_eq!(screen.seen(), old);
    assert_eq!(
        screen.answers(),
        ["\x1b_Gi=1;EINVAL:compressed data not readable\x1b\\"]
    );
    // One refused before it is read changes nothing at all.
    screen.print("\x1b_Ga=T,i=1,f=24,s=1,v=1,t=f;AAAA\x1b\\");
    assert_eq!(screen.seen(), old);
}

#[test]
fn issue_1689_pictures_that_come_faster_than_they_are_read_still_move() {
    let mut screen = Screen::new(10, 4);
    screen.print(&dot("a=T,i=1,c=2,r=1", 1));
    let mut last = 1;
    for blue in 2..=200 {
        screen.feed(&format!("\x1b[H{}", dot("a=T,i=1,c=2,r=1,q=2", blue)));
        screen.board.poll();
        let seen = screen.seen();
        assert_eq!(seen.len(), 1, "picture {blue}");
        assert!(seen[0].4 >= last, "an older picture came back");
        last = seen[0].4;
        // At most the one being read and the newest wait.
        assert!(screen.board.jobs.waiting() <= 1);
        std::thread::sleep(Duration::from_micros(200));
    }
    assert!(last > 1, "only the first picture was ever shown");
    // Many in one read: one waits, however slow the reading is.
    for _ in 0..50 {
        screen.feed(&format!("\x1b[H{}", dot("a=T,i=1,c=2,r=1,q=2", 200)));
    }
    assert!(screen.board.jobs.waiting() <= 1);
    screen.settle();
    assert_eq!(screen.seen(), [(0., 0., 2., 1., 200)]);
}

#[test]
fn f39_a_program_that_draws_in_one_place_leaves_one_mark_there() {
    let mut screen = Screen::new(10, 4);
    for blue in 0..50 {
        screen.feed(&format!("\x1b[H{}", dot("a=T,c=2,r=3", blue)));
    }
    let frame = screen.emulator.frame();
    assert_eq!(frame.cells[0].symbol.len(), 13);
    assert_eq!(frame.cells[20].symbol.len(), 13);
    screen.settle();
    assert_eq!(screen.seen().last(), Some(&(0., 0., 2., 3., 49)));
}

#[test]
fn f39_placeholders_draw_the_picture_where_they_are() {
    let mut screen = Screen::new(10, 4);
    // 1 x 1 pixels in 4 x 1 cells of 10 x 20: a square of 20 in the middle.
    screen.print(&dot("a=T,U=1,i=42,c=4,r=1", 9));
    assert_eq!(screen.cursor(), (0, 0));
    assert_eq!(screen.seen(), []);
    let holders = "\x1b[2;4H\x1b[38;5;42m\u{10eeee}\u{305}\u{305}\u{10eeee}\x1b[m";
    assert_eq!(screen.print(holders), [(4., 1., 2., 1., 9)]);
    let clip = screen.board.shown[0]
        .clip
        .map(|c| (c.x, c.y, c.width, c.height));
    assert_eq!(clip, Some((3, 1, 2, 1)));
    // A delete of what is visible leaves it; by id it goes.
    assert_eq!(screen.print("\x1b_Ga=d\x1b\\").len(), 1);
    assert_eq!(screen.print("\x1b_Ga=d,d=I,i=42\x1b\\"), []);
}

#[test]
fn f39_a_damaged_picture_shows_no_text_and_what_follows_is_read() {
    let mut screen = Screen::new(30, 4);
    screen.print("\x1b_Ga=T,f=24,s=1,v=1;%%%%%\r\nAAAA\x1b\\one");
    screen.print("\x1b_Gjunk=%;AAAA\x1b\\two");
    screen.print("\x1b_Ga=T,f=24,s=1,v=1,m=1;AAAA\x1b[1mthree");
    let text = screen.text();
    assert!(text.starts_with("onetwothree "), "{text}");
    assert_eq!(screen.board.stores[0].images.len(), 0);
}
