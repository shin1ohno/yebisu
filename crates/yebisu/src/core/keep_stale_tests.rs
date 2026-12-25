//! Issue 2155: light cells that stay behind text the program drew long since.
//! The computer's tab is on the screen while the person is somewhere else, at
//! the computer or in another app, and its panes are attached anew: what is
//! drawn then is what the terminal shows, without a cell of the old screen.
use super::*;

/// The background of what Claude Code marks, as a cell carries it.
const LIGHT: u32 = 2 << 24 | 0x00f0_f0f0;
const MARKED: &str = "\x1b[48;2;240;240;240m";

impl Fixture {
    /// How many cells of `row`, or of every row, are light.
    fn light(&self, row: Option<u16>) -> usize {
        let live = self.live();
        let Some(surface) = live.surface.as_ref() else {
            return 0;
        };
        let width = usize::from(surface.frame.width).max(1);
        let rows = surface.frame.cells.chunks(width).enumerate();
        rows.filter(|(y, _)| row.is_none_or(|row| usize::from(row) == *y))
            .flat_map(|(_, cells)| cells)
            .filter(|cell| cell.bg == LIGHT)
            .count()
    }

    fn deliver(&self, text: &str) {
        self.host.history().deliver_fixture("t1", text.as_bytes());
    }

    fn attaches(&self) -> usize {
        let attaches = self.host.viewers().attaches();
        attaches.iter().filter(|v| v.terminal == "t1").count()
    }
}

/// The host answers an attach some time before it sends the screen, and what it
/// sends names only the rows that hold something.
#[test]
fn issue_2155_a_tab_attached_anew_keeps_no_cell_of_the_old_screen() -> Outcome {
    let host = host()?;
    host.history().enable(100);
    host.history().print("t1", 3);
    let fixture = Fixture::on(host, "keep-anew", true, THERE)?;
    fixture.deliver(&format!("\x1b[20;5H{MARKED}marked\x1b[0m"));
    wait("the marked text", || fixture.light(None) == 6);

    fixture
        .host
        .viewers()
        .paint_after(Duration::from_millis(150));
    fixture.type_text("a")?;
    wait("the iPad's size", || fixture.frame() == Some(HERE));
    wait("the host's screen", || {
        let live = fixture.live();
        live.surface
            .as_ref()
            .is_some_and(|surface| surface.frame.cells[0].symbol == "t")
    });
    assert_eq!(fixture.light(None), 0);
    Ok(())
}

/// The computer's window grows while this iPad watches. What the program drew
/// for the new width came here at the old one, so its rows are broken; it does
/// not draw them again by itself.
#[test]
fn issue_2155_a_watched_tab_is_drawn_anew_once_its_size_settled() -> Outcome {
    let host = host()?;
    host.viewers().size_elsewhere("t1", (80, 24));
    let fixture = Fixture::on(host, "keep-settled", true, (80, 24))?;
    let before = fixture.attaches();
    fixture.deliver(&format!(
        "\x1b[?1049h\x1b[3;1H{MARKED}{}\x1b[0m\x1b[4;1Hplain",
        " ".repeat(120)
    ));
    wait("the broken row", || fixture.light(Some(3)) == 35);
    for cols in [100, 110, 120] {
        fixture.host.viewers().size_elsewhere("t1", (cols, 40));
        std::thread::sleep(Duration::from_millis(600));
    }
    wait("the new size", || fixture.frame() == Some((120, 40)));
    wait("the row as the program drew it", || {
        fixture.light(Some(3)) == 0
    });
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(fixture.attaches(), before + 1, "once, after the last size");
    assert_eq!(
        fixture.attached().map(|(observe, _)| observe),
        Some(true),
        "it is still only watched"
    );
    assert!(fixture.host.viewers().resizes().is_empty());
    assert_eq!(fixture.frame(), Some((120, 40)));
    Ok(())
}

/// Issue 2152: the first key attaches the watched tab anew. What is typed
/// while the host has not answered yet comes after it, in order.
#[test]
fn issue_2152_keys_typed_while_the_tab_attaches_anew_keep_their_order() -> Outcome {
    let fixture = Fixture::new("keep-typed", true)?;
    fixture
        .host
        .viewers()
        .paint_after(Duration::from_millis(200));
    for key in ["a", "b", "c"] {
        fixture.type_text(key)?;
    }
    for key in ["a", "b", "c"] {
        let (_, typed) = fixture.wire.recv_timeout(Duration::from_secs(5))?;
        assert_eq!(typed, key.as_bytes());
    }
    Ok(())
}
