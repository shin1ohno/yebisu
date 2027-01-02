//! The plays of the first stages, and of those that the app does without a hand.
use super::{ime, keys, session::Hand};

/// The app does all of it, in its own time: its workers and the practice hosts
/// cannot be hurried by a clock that skips.
fn app_alone(hand: &mut Hand<'_>) {
    hand.watch();
}

plays! {
    start_build: "start.build" => |_| {},
    alone_launch: "alone.launch" => app_alone,
    alone_quiet: "alone.quiet" => app_alone,
    alone_memory: "alone.memory" => app_alone,
    alone_first_start: "alone.first_start" => app_alone,
    alone_key: "alone.key" => app_alone,
    alone_h1: "alone.h1" => app_alone,
    alone_h2: "alone.h2" => app_alone,
    alone_four: "alone.four" => app_alone,
    alone_prefix_h1: "alone.prefix_h1" => app_alone,
    alone_prefix_h2: "alone.prefix_h2" => app_alone,
    alone_cat_h1: "alone.cat_h1" => app_alone,
    alone_cat_h2: "alone.cat_h2" => app_alone,
    alone_other_hand: "alone.other_hand" => app_alone,
    alone_tabs: "alone.tabs" => app_alone,
    alone_agent: "alone.agent" => app_alone,
    alone_options: "alone.options" => app_alone,
    alone_reports: "alone.reports" => app_alone,
    alone_returns: "alone.returns" => app_alone,
    alone_widths: "alone.widths" => app_alone,
    alone_widths_compact: "alone.widths_compact" => app_alone,
    alone_row_two: "alone.row_two" => app_alone,
    alone_row_one: "alone.row_one" => app_alone,
    alone_board: "alone.board" => app_alone,
    alone_image: "alone.image" => app_alone,
    keys_printf: "keys.printf" => keys::printf,
    keys_text: "keys.text" => keys::text,
    keys_emoji: "keys.emoji" => keys::emoji,
    keys_arrow_held: "keys.arrow_held" => keys::arrow_held,
    keys_ctrl_held: "keys.ctrl_held" => keys::ctrl_held,
    keys_cat: "keys.cat" => keys::cat,
    keys_escape: "keys.escape" => keys::escape,
    ime_sentence: "ime.sentence" => ime::sentence,
    ime_rotate: "ime.rotate" => ime::rotate,
    ime_emoji_clause: "ime.emoji_clause" => ime::emoji_clause,
    ime_escape: "ime.escape" => ime::escape,
    ime_pane_switch: "ime.pane_switch" => ime::pane_switch,
    ime_right_edge: "ime.right_edge" => ime::right_edge,
    end_runs: "end.runs" => app_alone,
    end_sequences: "end.sequences" => app_alone,
    end_hosts: "end.hosts" => app_alone,
    end_trips: "end.trips" => app_alone,
    end_key: "end.key" => app_alone,
    end_results: "end.results" => app_alone,
}
