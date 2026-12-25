//! What a line on a page can mean depends on the text before it and on what was
//! found before, and is remembered with both.

use super::*;
use crate::mask::{sight::Sight, tests::rules};
use alacritty_terminal::index::Line;
use yebisu_recall::tap::{Nothing, Tap};

/// `rows` as a page of the screen.
fn page(rows: &[&str]) -> Page {
    let mut tap = Tap::new(80, rows.len() as u16, 0, Nothing).with_origins();
    tap.feed(rows.join("\r\n").as_bytes());
    let mut page = Page::default();
    for line in 0..rows.len() as i32 {
        let mut row = Sight::default();
        row.look(&tap.grid()[Line(line)][..], usize::MAX, false);
        // Any number will do that is another one for another text.
        row.hash = row.text.bytes().fold(7, |hash: u64, byte| {
            hash.wrapping_mul(0x100_0000_01b3) ^ u64::from(byte)
        });
        page.push_row(&row, 0);
    }
    page
}

fn quiet(page: &Page, rules: &Rules, clean: &mut Clean) -> Vec<bool> {
    let known = rules.memory().generation();
    let quiet = Quiet::of(page, rules, clean, known);
    let is_quiet = |voice: &Voice| *voice == Voice::Quiet;
    quiet.lines().map(|(_, voice)| is_quiet(voice)).collect()
}

#[test]
fn a_line_is_not_quiet_after_every_other_one() {
    let (rules, mut clean) = (rules(), Clean::default());
    let mut ask = |rows: &[&str]| quiet(&page(rows), &rules, &mut clean);
    let rest = "word: is what follows";
    assert_eq!(ask(&["some words", rest, "and more"]), [true; 3]);
    // The label is broken over two rows.
    assert_eq!(ask(&["the pass", rest, "and more"]), [true, false, true]);
    assert_eq!(ask(&["some words", rest, "and more"]), [true; 3]);
    assert_eq!(ask(&[rest]), [true]);
    // Both rows look like pieces of one random value.
    let value = ["x8Kq2Vb5", "Wt4Zn9Lm3Rc6"];
    assert_eq!(ask(&[value[0], "", value[1]]), [true; 3]);
    assert_eq!(ask(&value), [true, false]);
}

#[test]
fn a_line_is_judged_again_once_a_value_is_known() {
    let (rules, mut clean) = (rules(), Clean::default());
    let shown = page(&["the end is Zt4Wn9Lm3Rc6 here", "nothing"]);
    assert_eq!(quiet(&shown, &rules, &mut clean), [true; 2]);
    rules.memory_mut().learn("x8Kq2Vb7Zt4Wn9Lm3Rc6", 0, false);
    assert_eq!(quiet(&shown, &rules, &mut clean), [false, true]);
}

#[test]
fn only_what_is_not_quiet_is_searched() {
    let rules = rules();
    let long = "words that say nothing at all and go on for a while, up to here";
    let page = page(&[long, long, "token = abc", long, long, long]);
    let quiet = Quiet::of(&page, &rules, &mut Clean::default(), 0);
    let loud = |voice: &Voice| *voice != Voice::Quiet;
    let [(part, start)] = &quiet.parts(&page, rules.reach(), loud)[..] else {
        panic!("more than one part");
    };
    assert_eq!(&page.text[*start..part.end], "token = abc");
    assert_eq!(start - part.start, rules.reach());
    // Where nothing is known about the lines, everything is.
    let all = Quiet::nothing(&page).parts(&page, rules.reach(), loud);
    assert_eq!(all, [(0..page.text.len(), 0)]);
}
