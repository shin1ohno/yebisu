"""What is typed, and what the app does in between.

A scenario is (name, input source, steps). Steps are words:

  n, return, space, 3     a key
  ^space  +a  ~e  !v      the key with Control, Shift, Option, Command
  @down:n  @up:n          half a key press (only with the key injector)
  @hold:delete:1.5        a key held for that many seconds
  @burst:hello            keys without waiting between them
  @act:clear.text         the app does this now, in a main queue turn of its own (ProbeController.act)
  @arm:HOOK:ACTION:WHEN   the app does this when HOOK comes next; WHEN is inline, async or delay0
  @consume:all            the view inserts plain characters itself and keeps the press from UIKit
  @pick:日本               a touch on the candidate with this label
  @tree                   keeps the element tree
  @wait:500               milliseconds
"""
JA, KANA, PINYIN, ZHUYIN, KO = "ja_JP-Romaji", "ja_JP-Kana", "zh_Hans-Pinyin", "zh_Hant-Zhuyin", "ko_KR"
EN, FR, INTL = "en_US", "fr_FR", "en_AU"
# Start of a composition per language, one more key for it, and what ends it by hand.
COMPOSE = {JA: ("n i h o n", "g o"), PINYIN: ("n i h a o", "m a"), ZHUYIN: ("s u 3 c l 3", "s u"),
           KO: ("g k s r m", "f k")}
SHORT = {JA: "ja", KANA: "kana", PINYIN: "pinyin", ZHUYIN: "zhuyin", KO: "ko", EN: "en", FR: "fr", INTL: "intl"}

E1 = [
    ("E1.keys", EN, "a b c"),
    ("E1.controls", EN, "a return b space c delete tab escape left right"),
    ("E1.modified", EN, "+a ^a ^c ~o +1"),
    ("E1.burst", EN, "@burst:hello @wait:500"),
    ("E1.consume", EN, "@consume:all a b return c space @consume:off d"),
    ("E1.consume-burst", EN, "@consume:all @burst:hello @wait:500 @consume:off a"),
]
CONSUME = [
    # Characters the view typed itself in English, then a composition in the same view after a language switch.
    ("E1.consume-then-ja", EN, "@consume:latin a b ^space @tree n i h o n space return ^space a"),
]
DEAD = [
    ("E3.dead.en-option", EN, "~e e ~e x ~e space ~n n ~` a ~u return ~e escape a"),
    ("E3.dead.fr", FR, "[ e [ x [ space [ return [ [ [ escape a [ delete a"),
    ("E3.dead.intl", INTL, "' e ' x ' space ` e ` x +` n +` x +' u +6 e ' return ' escape a"),
    ("E3.dead.intl-caps", INTL, "' ' ' delete a ' left a"),
]
LAYOUT = [("E3.layout." + SHORT[mode], mode, " ".join("abcdefghijklmnopqrstuvwxyz1234567890") + " - = [ ] ; ' ` , . /")
          for mode in (FR, INTL)]


def commits(mode):
    """How a composition ends."""
    compose, more = COMPOSE[mode]
    name = SHORT[mode]
    return [
        (f"E2.{name}.return", mode, f"{compose} return return"),
        (f"E2.{name}.space-return", mode, f"{compose} space return return"),
        (f"E2.{name}.space-space-return", mode, f"{compose} space space return space"),
        (f"E2.{name}.next-word", mode, f"{compose} space {more} return"),
        (f"E2.{name}.escape", mode, f"{compose} escape escape a return"),
        (f"E2.{name}.converted-escape", mode, f"{compose} space escape escape escape a return"),
        (f"E2.{name}.delete", mode, f"{compose} delete delete delete delete delete delete delete delete"),
        (f"E2.{name}.arrows", mode, f"{compose} left right down up return"),
        (f"E2.{name}.digit", mode, f"{compose} space 1 2 return"),
        (f"E2.{name}.punctuation", mode, f"{compose} , . return"),
        (f"E2.{name}.tab", mode, f"{compose} tab tab return return"),
        (f"E2.{name}.commands", mode, f"{compose} !k ^c !v return"),
        (f"E2.{name}.shift-letter", mode, f"{compose} +a b return"),
    ]


def changes(mode):
    """E4: the app changes the text under a composition."""
    compose, more = COMPOSE[mode]
    name = SHORT[mode]
    found = []
    for action in ("nothing.text", "clear.silent", "clear.text", "clear.selection", "clear.both", "clear.late",
                   "replace.silent", "replace.text", "unmark.silent", "unmark.text"):
        found.append((f"E4.{name}.{action}.later", mode, f"{compose} @act:{action} {more} return"))
    last = compose.split()[-1]
    rest = " ".join(compose.split()[:-1])
    for action, hook, when in (("clear.silent", "setMarkedText", "inline"), ("clear.text", "setMarkedText", "inline"),
                               ("clear.text", "setMarkedText", "async"), ("clear.text", "pressBegan.before", "inline"),
                               ("clear.text", "pressBegan.after", "inline"), ("clear.text", "pressEnded.before", "inline")):
        found.append((f"E4.{name}.{action}.{hook}.{when}", mode,
                      f"{rest} @arm:{hook}:{action}:{when} {last} {more} return"))
    return found


def swaps(mode):
    """E5 and E6: another view instance, or the same view without and with first responder."""
    compose, more = COMPOSE.get(mode, ("a b", "c d"))
    name = SHORT[mode]
    found = [(f"E5.{name}.{action}", mode, f"{compose} @act:{action} @wait:300 {more} return")
             for action in ("swap", "swap.resign", "swap.remove", "swap.keep")]
    found += [
        (f"E5.{name}.held-key", mode, f"{compose} @down:a @wait:120 @act:swap @wait:300 @up:a {more} return"),
        (f"E5.{name}.in-press", mode, f"{compose} @arm:pressBegan.before:swap:inline {more} return"),
        (f"E5.{name}.after-press", mode, f"{compose} @arm:pressBegan.after:swap:inline {more} return"),
        (f"E6.{name}.resign-become", mode, f"{compose} @act:resignBecome @wait:300 {more} return"),
        (f"E6.{name}.resign-wait-become", mode, f"{compose} @act:resign @wait:500 @act:become @wait:300 {more} return"),
        (f"E6.{name}.resign-type", mode, f"{compose} @act:resign @wait:500 {more} @act:become @wait:300 {more} return"),
        (f"E6.{name}.reload", mode, f"{compose} @act:reload @wait:300 {more} return"),
    ]
    return found


def places(mode):
    """E7: one view, another document."""
    compose, more = COMPOSE.get(mode, ("a b", "c d"))
    name = SHORT[mode]
    last = compose.split()[-1]
    rest = " ".join(compose.split()[:-1])
    found = [(f"E7.{name}.{action}.later", mode, f"{compose} @act:{action} @wait:300 {more} return {more} return")
             for action in ("place", "place.text", "place.selection", "place.both", "place.late", "placeResign",
                            "resignPlace")]
    for action in ("place", "place.text", "placeResign", "resignPlace"):
        for hook, when in (("pressBegan.before", "inline"), ("pressBegan.after", "inline"),
                           ("pressBegan.after", "async"), ("pressEnded.after", "inline")):
            found.append((f"E7.{name}.{action}.{hook}.{when}", mode,
                          f"{rest} @arm:{hook}:{action}:{when} {last} {more} return"))
    return found


LANGUAGE = [(f"E8.{SHORT[mode]}.control-space", mode, f"{COMPOSE[mode][0]} ^space @wait:600 a ^space @wait:600 a")
            for mode in (JA, KO, PINYIN)]
LANGUAGE += [(f"E8.{SHORT[mode]}.caps", mode, f"{COMPOSE[mode][0]} caps @wait:600 a caps @wait:600 a return")
             for mode in (JA, KO, PINYIN)]
LANGUAGE += [("E8.en.caps", EN, "a caps @wait:600 a caps @wait:600 a"),
             ("E8.ko.typed-then-switch", KO, "g k ^space @wait:600 a")]
REPEAT = [
    ("E9.repeat.letter", EN, "@hold:a:1.2 b"),
    ("E9.repeat.delete", EN, "@burst:abcdefghijklmn @wait:500 @hold:delete:1.2 b"),
    ("E9.repeat.arrow", EN, "a b c @hold:left:1.0"),
    ("E9.repeat.return", EN, "@hold:return:1.0"),
    ("E9.repeat.ja-letter", JA, "@hold:a:1.2 return"),
    ("E9.repeat.ko-letter", KO, "@hold:k:1.2 return"),
    ("E9.two-keys", EN, "@down:a @wait:60 @down:b @wait:60 @up:a @wait:60 @up:b c"),
    # A6 of docs/input-core.md: which key repeats while two are down, and after either is released.
    ("E9.hold-second", EN, "@down:a @wait:900 @down:b @wait:900 @up:b @wait:900 @up:a c"),
    ("E9.hold-release-first", EN, "@down:a @wait:900 @down:b @wait:300 @up:a @wait:900 @up:b c"),
    ("E9.hold-shift", EN, "@down:a @wait:900 @down:shift @wait:600 @up:shift @wait:600 @up:a c"),
    ("E9.rollover.ja", JA, "@down:n @wait:30 @down:i @wait:30 @up:n @wait:30 @up:i @wait:300 return"),
]
KANA_KEYS = [("E2.kana.return", KANA, "t s u space return return"), ("E2.kana.escape", KANA, "t s u escape escape")]
COMMANDS = [
    ("E10.paste", EN, "a !v b"),
    ("E10.key-command", EN, "a !k b"),
    ("E10.no-responder", EN, "a @act:resign @wait:300 b return @act:become @wait:300 c"),
]

LANGUAGES = (JA, KO, PINYIN, ZHUYIN)
# In the order of what the input core needs first.
HARDWARE = [
    *E1, *CONSUME, *REPEAT, *commits(JA), *commits(KO), *changes(JA), *places(JA), *places(EN), *DEAD, *LAYOUT,
    *commits(PINYIN), *commits(ZHUYIN), *swaps(JA), *swaps(EN), *LANGUAGE, *COMMANDS, *KANA_KEYS,
    *changes(KO), *places(KO), *changes(PINYIN), *places(PINYIN), *swaps(KO), *swaps(PINYIN),
]
# typeKey is slower and cannot hold a key: one of each kind, to compare the two routes.
TYPEKEY = [
    ("E1.keys", EN, "a b c return space delete"),
    ("E1.typekey-dead", EN, "~e e ~e x"),
    *[(f"E2.{SHORT[mode]}.space-return", mode, f"{COMPOSE[mode][0]} space return return") for mode in LANGUAGES],
    ("E4.ja.clear.text.later", JA, "n i h o n @act:clear.text g o return"),
    ("E7.ja.place.later", JA, "n i h o n @act:place g o return"),
    ("E7.ja.place.text.later", JA, "n i h o n @act:place.text g o return"),
    ("E5.ja.swap", JA, "n i h o n @act:swap @wait:300 g o return"),
]


def touches():
    """The software keyboard."""
    found = [("E1.keys", EN, "a b return space delete"), ("E9.hold-delete", EN, "a b c d e f g h @hold:delete:1.5")]
    for mode in LANGUAGES:
        compose, more = COMPOSE[mode]
        name = SHORT[mode]
        found += [
            (f"E2.{name}.return", mode, f"{compose} @tree return return"),
            (f"E2.{name}.space", mode, f"{compose} space space return"),
            (f"E2.{name}.next-word", mode, f"{compose} space {more} return"),
            (f"E2.{name}.delete", mode, f"{compose} delete delete delete"),
            (f"E4.{name}.clear.text.later", mode, f"{compose} @act:clear.text {more} return"),
            (f"E4.{name}.clear.silent.later", mode, f"{compose} @act:clear.silent {more} return"),
            (f"E5.{name}.swap", mode, f"{compose} @act:swap @wait:300 {more} return"),
            (f"E6.{name}.resign-become", mode, f"{compose} @act:resignBecome @wait:300 {more} return"),
            (f"E7.{name}.place.later", mode, f"{compose} @act:place {more} return"),
            (f"E7.{name}.place.text.later", mode, f"{compose} @act:place.text {more} return"),
            (f"E7.{name}.placeResign.later", mode, f"{compose} @act:placeResign @wait:300 {more} return"),
        ]
    found += [
        ("E2.ja.pick", JA, "n i h o n @pick:日本 a return"),
        ("E2.pinyin.pick", PINYIN, "n i h a o @pick:你好 m a return"),
        ("E2.zhuyin.pick", ZHUYIN, "s u 3 c l 3 @pick:你好 s u return"),
        ("E8.ja.next-keyboard", JA, "n i h o n @globe @wait:600"),
        ("E8.ko.next-keyboard", KO, "g k s @globe @wait:600"),
    ]
    return found
