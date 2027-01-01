use super::*;
use crate::remote_scene::tests::{
    stage::{Stage, app, area, region, regions},
    support::Outcome,
};
use yebisu_scene_wire::{ClientControl, TextLine};

const WINDOW: Area = Area {
    x: 0,
    y: 0,
    w: 1000,
    h: 1000,
};

fn line(x: u16, y: u16, text: &str) -> TextLine {
    TextLine {
        area: area(x, y, 40, 10),
        text: text.to_owned(),
    }
}

fn said(notes: &Notes) -> Vec<(String, bool)> {
    let all = spoken(notes, WINDOW).into_iter();
    all.map(|one| (one.label, one.is_button)).collect()
}

fn text(label: &str) -> (String, bool) {
    (label.to_owned(), false)
}

fn button(label: &str) -> (String, bool) {
    (label.to_owned(), true)
}

#[test]
fn a_button_says_what_is_written_on_it() {
    let mut notes = regions(vec![
        // The whole window can be pressed, and a card on it, and a button in that.
        region(0, 0, 500, 500, Kinds::CLICK),
        region(100, 100, 200, 100, Kinds::CLICK),
        region(110, 150, 50, 20, Kinds::PRESS),
        region(300, 0, 20, 20, Kinds::CLICK),
        region(0, 300, 200, 20, Kinds::HOVER | Kinds::SCROLL),
    ]);
    notes.lines = vec![
        line(115, 155, "Install"),
        line(150, 120, "by a\u{202e} friend"),
        line(110, 105, "A card"),
        line(10, 300, "Only text"),
        line(10, 10, "  "),
    ];
    let wanted = [
        button("Unnamed button"),
        button("A card by a  friend"),
        button("Install"),
        text("Only text"),
    ];
    assert_eq!(said(&notes), wanted);
}

#[test]
fn a_host_cannot_make_too_many() {
    let many = 5_000_u16;
    let mut notes = regions(
        (0..many)
            .map(|at| region(at % 490, at / 490, 1, 1, Kinds::CLICK))
            .collect(),
    );
    notes.lines = (0..many).map(|at| line(at % 400, at / 400, "x")).collect();
    assert_eq!(spoken(&notes, WINDOW).len(), MAX_SPOKEN);
}

#[test]
fn what_is_read_out_lies_where_it_is_and_hinders_no_finger() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let mut notes = regions(vec![region(100, 100, 80, 44, Kinds::CLICK)]);
    notes.lines = vec![line(110, 110, "Go")];
    stage.show(1, 2, notes)?;
    assert!(
        stage.cx.debug_bounds("remote-voice-0").is_none(),
        "nobody listens"
    );
    stage.act(|this, _, cx| {
        this.test_listens = true;
        cx.notify();
    });
    let there = stage.cx.debug_bounds("remote-voice-0").ok_or("no button")?;
    let wanted = crate::remote_scene::tests::stage::at(100.0, 100.0);
    assert_eq!(there.origin, wanted);
    stage.tap(110.0, 110.0);
    let said = stage.said()?;
    assert!(
        matches!(said, ClientControl::Press { x, y, .. } if (x, y) == (110.0, 110.0)),
        "{said:?}"
    );
    Ok(())
}
