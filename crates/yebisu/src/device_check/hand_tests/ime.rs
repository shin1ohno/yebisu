//! The stage `ime` of the catalog. The conversions are what iPadOS offers for
//! these readings.
use super::{eyes::Sight, session::Hand};

fn sentence_looked(sight: Sight, partly: &'static str) -> &'static str {
    match sight {
        Sight::Whole => "whole",
        Sight::Partly => partly,
        Sight::Gone => "gone",
    }
}

pub(super) fn sentence(hand: &mut Hand<'_>) {
    hand.ipad.type_kana("きょうはにほんごをにゅうりょくする");
    hand.ipad.convert(&["今日は", "日本語を", "入力する"], 1);
    let candidates = hand.ipad.candidate_window();
    hand.ipad.confirm();
    hand.answer("candidates", candidates);
    let looked = sentence_looked(hand.ipad.marked_text, "partly");
    hand.answer("text", looked);
}

pub(super) fn rotate(hand: &mut Hand<'_>) {
    hand.ipad.type_kana("あしたはとうきょうへしゅっちょうする");
    hand.ipad.convert(&["明日は", "東京へ", "出張する"], 1);
    let mut look = || {
        hand.ipad.turn();
        (
            hand.ipad.candidate_window(),
            hand.ipad.marked_at_the_prompt(),
        )
    };
    let (landscape, portrait) = (look(), look());
    hand.ipad.confirm();
    hand.answer("landscape", landscape.0);
    hand.answer("portrait", portrait.0);
    hand.answer(
        "text",
        match (landscape.1, portrait.1) {
            (true, true) => "both",
            (false, true) => "landscape_off",
            (true, false) => "portrait_off",
            (false, false) => "neither",
        },
    );
}

pub(super) fn emoji_clause(hand: &mut Hand<'_>) {
    hand.ipad.type_kana("かなえがおへんかん");
    hand.ipad.convert(&["かな", "😀", "変換"], 1);
    hand.ipad.delete_clause();
    hand.ipad.type_kana_between("かな", "も", "変換");
    hand.ipad.wait(300);
    hand.ipad.confirm();
}

pub(super) fn escape(hand: &mut Hand<'_>) {
    hand.ipad.type_kana("けしてください");
    hand.ipad.wait(300);
    hand.ipad.cancel();
    hand.ipad.wait(600);
    let marked = hand.ipad.marked_row().is_some() || hand.ipad.composing.is_some();
    let typed = hand.ipad.last_row().contains("けして");
    hand.ipad.tap_key("escape");
    hand.answer(
        "text",
        match (marked, typed) {
            (true, _) => "stayed",
            (_, true) => "typed",
            _ => "gone",
        },
    );
}

pub(super) fn pane_switch(hand: &mut Hand<'_>) {
    hand.ipad.type_kana("ふるいきろく");
    hand.ipad.convert(&["古い", "記録"], 0);
    // The cue comes 7 seconds after the first letter.
    hand.ipad.wait(5000);
    let other = "h1/p2 $";
    hand.ipad.until(|ipad| ipad.last_row().starts_with(other));
    hand.ipad.wait(500);
    let old = hand.ipad.composing.is_some();
    let moved = hand.ipad.last_row().contains("古い");
    hand.ipad.confirm();
    hand.ipad.wait(300);
    hand.ipad.tap_terminal();
    hand.ipad.wait(300);
    hand.ipad.type_kana("あたらしいぶんしょう");
    hand.ipad.convert(&["新しい", "文章"], 0);
    hand.ipad.confirm();
    hand.answer(
        "text",
        match (old, moved) {
            (true, _) => "old",
            (_, true) => "new",
            _ => "gone",
        },
    );
}

pub(super) fn right_edge(hand: &mut Hand<'_>) {
    hand.ipad
        .type_kana("みぎはしまでながいぶんをへんかんしてみる");
    hand.ipad
        .convert(&["右端まで", "長い文を", "変換して", "みる"], 1);
    let candidates = hand.ipad.candidate_window();
    hand.ipad.confirm();
    hand.answer("candidates", candidates);
    let looked = sentence_looked(hand.ipad.marked_text, "cut");
    hand.answer("text", looked);
}
