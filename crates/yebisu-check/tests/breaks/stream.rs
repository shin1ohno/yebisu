//! What the hosts received.
use crate::support::{Table, Want::*, table, tape};
use serde_json::json;
use yebisu_check::event::{Event, Field, KeyPhase, Received};

pub fn tables() -> Vec<Table> {
    let start = || tape().wait(300);
    vec![
        table(
            json!({"check":"receives", "stream":"ab <enter>", "at":"h1/p1"}),
            vec![
                ("typed once", Pass, start().types("ab ").presses("enter")),
                (
                    "a host that asked for keys gets the letters as keys",
                    Pass,
                    start()
                        .presses("a")
                        .presses("b")
                        .presses("space")
                        .presses("return"),
                ),
                ("the beginning of it", Pending, start().types("ab")),
                (
                    "a doubled letter",
                    Fail,
                    start()
                        .types("a")
                        .got_text("a")
                        .types("b ")
                        .presses("enter"),
                ),
                (
                    "a letter as text and as a key",
                    Fail,
                    start().types("a").got_key("a", KeyPhase::Down).types("b "),
                ),
                (
                    "a dropped letter",
                    Fail,
                    start().types("a ").presses("enter"),
                ),
                ("another order", Fail, start().types("ba ").presses("enter")),
                (
                    "a second Return a while later",
                    Fail,
                    start()
                        .types("ab ")
                        .presses("enter")
                        .wait(800)
                        .got_key("enter", KeyPhase::Down),
                ),
                (
                    "all of it in another pane",
                    Fail,
                    start().into_pane("h1/p2").types("ab ").presses("enter"),
                ),
                (
                    "the last key in another pane",
                    Fail,
                    start().types("ab ").into_pane("h1/p2").presses("enter"),
                ),
                (
                    "a key with a modifier that nobody held",
                    Fail,
                    start().types("ab ").got_key("ctrl-enter", KeyPhase::Down),
                ),
                (
                    "a paste of the same text",
                    Fail,
                    start().got(Received::Paste("ab ".into())).presses("enter"),
                ),
            ],
        ),
        table(
            json!({"check":"receives", "stream":"x"}),
            vec![
                ("any one pane", Pass, start().into_pane("h2/p7").types("x")),
                (
                    "two panes at once",
                    Fail,
                    start().types("x").into_pane("h1/p2").got_text("x"),
                ),
                ("nothing arrived", Pending, start().letter_down('x')),
            ],
        ),
        table(
            json!({"check":"receives", "stream":"{commit}<enter>", "at":"h1/p1"}),
            vec![
                (
                    "the confirmed text",
                    Pass,
                    start()
                        .mark("今日は", (0, 3))
                        .confirm("今日は")
                        .presses("enter"),
                ),
                (
                    "in two pieces",
                    Pass,
                    start()
                        .mark("今日は", (0, 3))
                        .commit("今日は", true, true)
                        .got_text("今")
                        .got_text("日は")
                        .presses("enter"),
                ),
                (
                    "its reading instead",
                    Fail,
                    start()
                        .mark("今日は", (0, 3))
                        .commit("今日は", true, true)
                        .got_text("きょうは")
                        .presses("enter"),
                ),
                (
                    "a character less",
                    Fail,
                    start()
                        .mark("今日は", (0, 3))
                        .commit("今日は", true, true)
                        .got_text("今は")
                        .presses("enter"),
                ),
                (
                    "twice, in pieces the second time",
                    Fail,
                    start()
                        .mark("今日は", (0, 3))
                        .confirm("今日は")
                        .got_text("今")
                        .got_text("日は")
                        .presses("enter"),
                ),
                (
                    "marked text that nobody confirmed",
                    Fail,
                    start().mark("今日は", (0, 3)).got_text("今日は").wait(200),
                ),
                (
                    "a refused confirmation",
                    Pending,
                    start().mark("今日は", (0, 3)).commit("今日は", true, false),
                ),
                (
                    "the host was a moment faster than the app",
                    Pending,
                    start().mark("今日は", (0, 3)).got_text("今日は").wait(10),
                ),
            ],
        ),
        table(
            json!({"check":"receives", "stream":"{commits}", "at":"h1/p1"}),
            vec![
                (
                    "confirmed in two parts",
                    Pass,
                    start()
                        .mark("今日", (0, 2))
                        .confirm("今日")
                        .mark("は", (0, 1))
                        .confirm("は"),
                ),
                (
                    "the second part twice",
                    Fail,
                    start()
                        .mark("今日", (0, 2))
                        .confirm("今日")
                        .mark("は", (0, 1))
                        .confirm("は")
                        .got_text("は"),
                ),
                (
                    "what a field of yebisu took",
                    Pending,
                    start()
                        .add(Event::Commit {
                            field: Field::Find,
                            text: "今日".into(),
                            composing: true,
                            accepted: true,
                            client: None,
                            retired: false,
                            via: None,
                        })
                        .got_text("今日"),
                ),
                (
                    "nothing was confirmed",
                    Pending,
                    start().mark("今日", (0, 2)),
                ),
            ],
        ),
        table(
            json!({"check":"receives", "stream":"<up>{repeats}<up:up>k", "at":"h1/p1", "releases":true}),
            vec![
                (
                    "held and released",
                    Pass,
                    start().holds("up", 40).types("k"),
                ),
                (
                    "let go before the first repeat",
                    Pass,
                    start().holds("up", 0).types("k"),
                ),
                (
                    "still held",
                    Pending,
                    start().down("up").got_key("up", KeyPhase::Down),
                ),
                (
                    "released twice",
                    Fail,
                    start()
                        .holds("up", 9)
                        .got_key("up", KeyPhase::Up)
                        .types("k"),
                ),
                (
                    "a letter that comes as a key and its release",
                    Pass,
                    start()
                        .holds("up", 9)
                        .presses("k")
                        .got_key("k", KeyPhase::Up),
                ),
                (
                    "a letter that comes as a key and is released twice",
                    Fail,
                    start()
                        .holds("up", 9)
                        .presses("k")
                        .got_key("k", KeyPhase::Up)
                        .got_key("k", KeyPhase::Up),
                ),
                (
                    "a letter released that was not pressed",
                    Fail,
                    start().holds("up", 9).types("k").got_key("k", KeyPhase::Up),
                ),
                (
                    "pressed again instead of repeated",
                    Fail,
                    start()
                        .down("up")
                        .got_key("up", KeyPhase::Down)
                        .got_key("up", KeyPhase::Down)
                        .up("up")
                        .got_key("up", KeyPhase::Up)
                        .types("k"),
                ),
                (
                    "a repeat after the release",
                    Fail,
                    start()
                        .holds("up", 9)
                        .got_key("up", KeyPhase::Repeat)
                        .types("k"),
                ),
                (
                    "never released",
                    Fail,
                    start()
                        .holds("up", 9)
                        .without(|event| {
                            matches!(
                                event,
                                Event::Received {
                                    what: Received::Key {
                                        phase: KeyPhase::Up,
                                        ..
                                    },
                                    ..
                                }
                            )
                        })
                        .types("k"),
                ),
            ],
        ),
        table(
            json!({"check":"receives", "stream":"{maybe:<enter>}k", "at":"h1/p2"}),
            vec![
                ("without it", Pass, start().into_pane("h1/p2").types("k")),
                (
                    "with it",
                    Pass,
                    start().into_pane("h1/p2").presses("enter").types("k"),
                ),
                (
                    "twice",
                    Fail,
                    start()
                        .into_pane("h1/p2")
                        .presses("enter")
                        .presses("enter")
                        .types("k"),
                ),
                (
                    "only it",
                    Pending,
                    start().into_pane("h1/p2").presses("enter"),
                ),
            ],
        ),
        table(
            json!({"check":"receives", "stream":"<paste:A<lt>b<gt>><image><raw:1B5B>", "at":"h1/p1"}),
            vec![
                (
                    "a paste, an image and other bytes",
                    Pass,
                    start()
                        .got(Received::Paste("A<b>".into()))
                        .got(Received::Image {
                            bytes: 9,
                            width: 2,
                            height: 2,
                        })
                        .got(Received::Raw("1B5B".into())),
                ),
                (
                    "the text typed instead of pasted",
                    Fail,
                    start().got_text("A<b>"),
                ),
                (
                    "other bytes",
                    Fail,
                    start()
                        .got(Received::Paste("A<b>".into()))
                        .got(Received::Image {
                            bytes: 9,
                            width: 2,
                            height: 2,
                        })
                        .got(Received::Raw("1B".into())),
                ),
                ("nothing yet", Pending, start()),
            ],
        ),
        table(
            json!({"check":"receives_nothing",
                "given":{"is":"marked"}, "until":{"is":"committed"}}),
            vec![
                (
                    "silent while marked",
                    Pass,
                    start().types("a").reading("かな").confirm("かな"),
                ),
                (
                    "unconfirmed text got out",
                    Fail,
                    start().reading("かな").got_text("か").confirm("かな"),
                ),
                (
                    "a key got out",
                    Fail,
                    start()
                        .reading("かな")
                        .got_key("backspace", KeyPhase::Down)
                        .confirm("かな"),
                ),
                (
                    "unconfirmed text got out and nothing is confirmed",
                    Fail,
                    start().reading("かな").got_text("か").wait(200),
                ),
                (
                    "all of it a moment before the hand confirms",
                    Fail,
                    start()
                        .reading("かな")
                        .got_text("かな")
                        .wait(60)
                        .commit("かな", true, true),
                ),
                (
                    "the host notes the confirmed text before the app does",
                    Pass,
                    start()
                        .reading("かな")
                        .got_text("かな")
                        .commit("かな", true, true),
                ),
                (
                    "a text without its confirmation yet",
                    Pending,
                    start().reading("かな").got_text("かな"),
                ),
                ("never marked", Pending, start().types("abc")),
                ("not confirmed yet", Pending, start().reading("かな")),
            ],
        ),
        table(
            json!({"check":"receives_nothing", "given":{"is":"host", "did":"popup"}}),
            vec![
                ("silent since then", Pass, start().types("a").host("popup")),
                (
                    "a letter after it",
                    Fail,
                    start().host("popup").wait(3000).types("a"),
                ),
                (
                    "a release after it",
                    Fail,
                    start().host("popup").got_key("up", KeyPhase::Up),
                ),
                ("it never came", Pending, start().types("a")),
            ],
        ),
        table(
            json!({"check":"text_once", "text":"🍊"}),
            vec![
                (
                    "picked once",
                    Pass,
                    start().types("ab").commit("🍊", false, true).got_text("🍊"),
                ),
                (
                    "arrived twice",
                    Fail,
                    start()
                        .commit("🍊", false, true)
                        .got_text("🍊")
                        .wait(700)
                        .got_text("🍊")
                        .wait(200),
                ),
                (
                    "arrived twice in one piece",
                    Fail,
                    start().commit("🍊", false, true).got_text("🍊🍊").wait(200),
                ),
                (
                    "arrived just before the app noted it",
                    Pending,
                    start().got_text("🍊"),
                ),
                (
                    "lost, then picked again",
                    Fail,
                    start()
                        .commit("🍊", false, true)
                        .wait(2000)
                        .commit("🍊", false, true)
                        .got_text("🍊"),
                ),
                (
                    "half of it",
                    Fail,
                    start()
                        .commit("🍊", false, true)
                        .got_text("\u{fffd}")
                        .wait(2000),
                ),
                (
                    "on its way",
                    Pending,
                    start().commit("🍊", false, true).wait(100),
                ),
                ("only letters", Pending, start().types("ab")),
            ],
        ),
        table(
            json!({"check":"text_once"}),
            vec![
                (
                    "any one emoji",
                    Pass,
                    start().types("ab").commit("👩‍🌾", false, true).got_text("👩‍🌾"),
                ),
                (
                    "arrived twice",
                    Fail,
                    start()
                        .commit("👩‍🌾", false, true)
                        .got_text("👩‍🌾")
                        .got_text("👩‍🌾")
                        .wait(200),
                ),
                (
                    "its last part arrived twice",
                    Fail,
                    start()
                        .commit("👩‍🌾", false, true)
                        .got_text("👩‍🌾")
                        .got_text("🌾")
                        .wait(200),
                ),
                (
                    "something else came with it",
                    Fail,
                    start()
                        .commit("🍊", false, true)
                        .got_text("\u{fe0f}🍊")
                        .wait(200),
                ),
                (
                    "handed over twice",
                    Fail,
                    start()
                        .commit("🍊", false, true)
                        .got_text("🍊")
                        .commit("🍊", false, true)
                        .got_text("🍊"),
                ),
                (
                    "two different ones",
                    Fail,
                    start()
                        .commit("🍊", false, true)
                        .got_text("🍊")
                        .commit("🍎", false, true)
                        .got_text("🍎"),
                ),
                (
                    "only its first part",
                    Fail,
                    start().commit("👩‍🌾", false, true).got_text("👩").wait(2000),
                ),
                (
                    "yebisu refuses it",
                    Fail,
                    start().commit("🍊", false, false).wait(2000),
                ),
                ("only letters", Pending, start().types("ab")),
            ],
        ),
        table(
            json!({"check":"text_once", "text":"ok-1"}),
            vec![
                ("letter by letter", Pass, start().types("a ok-1 b")),
                (
                    "with a slip corrected",
                    Pass,
                    start().types("okk").presses("backspace").types("-1"),
                ),
                ("twice", Fail, start().types("ok-1 ok-1")),
                (
                    "one letter of it arrived twice",
                    Fail,
                    start().types("ok-1").got_text("1").wait(200),
                ),
                (
                    "a letter after it is on its way",
                    Pending,
                    start().types("ok-1").letter_down('x'),
                ),
                (
                    "a letter after it is lost",
                    Fail,
                    start().types("ok-1").letter_down('x').wait(2000),
                ),
                ("another text", Pending, start().types("ok-2")),
            ],
        ),
        table(
            json!({"check":"line_once", "line":"ls -a"}),
            vec![
                ("sent once", Pass, start().types("ls -a").presses("enter")),
                (
                    "a slip corrected",
                    Pass,
                    start()
                        .types("lss")
                        .presses("backspace")
                        .types(" -a")
                        .presses("enter"),
                ),
                (
                    "a wrong line, then the right one",
                    Pass,
                    start()
                        .types("ks")
                        .presses("enter")
                        .types("ls -a")
                        .presses("enter"),
                ),
                (
                    "sent twice",
                    Fail,
                    start()
                        .types("ls -a")
                        .presses("enter")
                        .types("ls -a")
                        .presses("enter"),
                ),
                ("not sent", Pending, start().types("ls -a")),
                (
                    "a character missing",
                    Pending,
                    start().types("ls a").presses("enter"),
                ),
                (
                    "a character that Backspace did not delete",
                    Pending,
                    start().types("ls -ax").presses("enter"),
                ),
                (
                    "an arrow in it",
                    Pending,
                    start()
                        .types("ls")
                        .presses("left")
                        .types(" -a")
                        .presses("enter"),
                ),
            ],
        ),
        table(
            json!({"check":"lands_in", "at":"h1/p1"}),
            vec![
                ("there", Pass, start().types("ab")),
                (
                    "the last one elsewhere",
                    Fail,
                    start().types("ab").into_pane("h1/p2").types("c"),
                ),
                (
                    "the same pane of another host",
                    Fail,
                    start().into_pane("h2/p1").types("ab"),
                ),
                ("nothing came", Pending, start().down("a")),
            ],
        ),
    ]
}
