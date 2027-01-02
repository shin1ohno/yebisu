"""What is typed, and what the app does in between.

A scenario is (name, input source, steps). Steps are words:

  n, return, space, 3     a key
  ^space  +a  ~e  !v      the key with Control, Shift, Option, Command
  @down:n  @up:n          half a key press (only with the key injector)
  @hold:delete:1.5        a key held for that many seconds
  @burst:hello            keys without waiting between them
  @act:clear.text         the app does this now, in a main queue turn of its own (ProbeController.act)
  @arm:HOOK:ACTION:WHEN   the app does this when HOOK comes next (HOOK#3: the third time); WHEN is inline, async,
                          delay0, or after.300 (that many ms later)
  @stall:400              the main thread sleeps that many ms, so that keys wait
  @fast:gksrmf            these keys at once, without a pause
  @paced:40:abc           these keys, one every 40 ms; `%300` between them waits 300 ms
  @echo:drops             the view does not take a word that UIKit marks again after its commit (App: Echo)
  @screentap              a touch on the pad below the text, also while the main thread sleeps
  @tapsoon                the same by XCUITest's own tap, not waited for
  @trace                  every run loop activity, and the call stack of every press
  @queries                every question UIKit asks, with the answer
  @consume:all            the view inserts plain characters itself and keeps the press from UIKit (App: Consume)
  @native                 UIKit's own text field takes the keyboard (App/NativeField.swift)
  @keep:nothing           what the document still answers after a commit (App: Keep), as a terminal would
  @pick:日本               a touch on the candidate with this label
  @tree                   keeps the element tree
  @wait:500               milliseconds
"""
from pending import BEHIND_A_SIGN, CANDIDATES, ECHOES, KEPT, PENDING, RETURNING, RETURNS, SIGNS
from stalls import ACCENTS, DEAD_KEYS, DEAD_PLACES, DELETES, HELD_PLACES, STALLS, TAPS, TOUCH_DELETES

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
    ("E1.double-space", EN, "a space space b space space space c"),
    ("E1.double-space.nothing", EN, "@keep:nothing a space space b space space space c"),
    ("E1.double-space.consumed", EN, "@consume:latin a space space b space space c return"),
    ("E1.double-space.ko-nothing", KO, "@keep:nothing r k space space r k space space return"),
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


# 私の名前は花子です and more: longer than UIKit keeps marked at once.
LONG = [("E2.ja.long", JA, " ".join("watashinonamaehahanakodesukonnichiha") + " space return return"),
        ("E2.pinyin.long", PINYIN, " ".join("womenmingtianqubeijing") + " space space return")]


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


# F9 of docs/uikit-facts.md: told while a key is pending, UIKit went on with the old composition.
CURES = ("place.text", "place.twice", "place.hop", "place.hopTell", "place.waitTell", "place.again", "place.againLate",
         "resignPlace")


def cures(mode):
    """What makes UIKit forget a composition while a key is pending; then whether F10 (told before `super`) holds
    while earlier keys are pending."""
    compose, more = COMPOSE[mode]
    name = SHORT[mode]
    keys = compose.split()
    last, rest = keys[-1], " ".join(keys[:-1])
    fast = "".join(keys)
    found = [(f"E13.{name}.{action}.{when}", mode,
              f"{rest} @arm:pressBegan.after:{action}:{when} {last} @wait:1500 {more} @wait:600 return")
             for action in CURES for when in ("inline", "async")]
    found += [(f"E13.{name}.{action}.before-super.key{number}", mode,
               f"@arm:pressBegan.before#{number}:{action}:inline @stall:500 @fast:{fast} @wait:1500 {more} return")
              for action in ("place.text", "place.twice") for number in (2, len(keys))]
    return found


def drains(mode):
    """A main-queue block that drains UIKit while keys are pending, and a key right after it."""
    compose, more = COMPOSE.get(mode, ("a b c d e", "f g"))
    name = SHORT[mode]
    keys = compose.split()
    fast = "".join(keys)
    return [(f"E14.{name}.key{number}.{when}", mode,
             f"@arm:pressBegan.after#{number}:drain:{when} @stall:500 @fast:{fast} @wait:900 {more} return")
            for number in (1, 2, 3) for when in ("async", "inline")] + [
        (f"E14.{name}.no-drain", mode, f"@stall:500 @fast:{fast} @wait:900 {more} return")]


def soft_drains(mode):
    """A drain that UIKit might not take for the end of the composition: with nothing pending, and with keys."""
    compose, more = COMPOSE[mode]
    name = SHORT[mode]
    keys = compose.split()
    fast = "".join(keys)
    found = []
    for how in ("text", "selection", "willText", "willSelection"):
        found += [
            (f"E15.{name}.{how}.idle", mode, f"{compose} @act:drain.{how} {more} @wait:500 return"),
            (f"E15.{name}.{how}.mid", mode, f"{' '.join(keys[:-1])} @act:drain.{how} {keys[-1]} {more} return"),
            (f"E15.{name}.{how}.pending", mode,
             f"@arm:pressBegan.after#2:drain.{how}:async @stall:500 @fast:{fast} @wait:900 {more} return"),
            (f"E15.{name}.{how}.then-place", mode,
             f"{compose} @act:drain.{how} @act:place.twice {more} @wait:500 return"),
        ]
    return found


# Korean, typed into a document that a terminal could offer (docs/uikit-facts.md, F14).
KEEPS = ("all", "nothing", "nothingTold", "tail.1", "tail.2", "tail.3", "tailTold.1", "tailTold.2", "word")
# 한글 안녕하세요 값이 갑시 닭 달기
WORDS = ("gksrmf", "dkssudgktpdy", "rkqtdl", "rkqtl", "ekfr", "ekfrl")
HANGUL = "한글 안녕하세요 값이 갑시 닭 달기"
HANGUL_ENDS = {
    "space": "space", "return": "return", "delete": "delete", "delete3": "delete delete delete", "escape": "escape",
    "left": "left", "command": "!k", "place": "@act:place.text", "place-pending": "@act:nothing",
}


def hangul_words(keep, fast):
    typed = [("@fast:" + word + " @wait:700" if fast else " ".join(word)) for word in WORDS]
    return f"@keep:{keep} " + " space ".join(typed)


HANGUL_TYPED = [(f"E12.ko.{keep}.{'fast' if fast else 'words'}", KO, hangul_words(keep, fast))
                for fast in (False, True) for keep in KEEPS]
HANGUL_ENDED = []
for _keep in ("nothing", "tail.2", "word"):
    for _end, _steps in HANGUL_ENDS.items():
        _typed = "g k s r m"
        if _end == "place-pending":
            _typed, _steps = "g k s r @arm:pressBegan.after:place.text:async m", "@wait:300"
        HANGUL_ENDED.append((f"E12.ko.{_keep}.{_end}", KO, f"@keep:{_keep} {_typed} {_steps} f k space"))
    HANGUL_ENDED += [
        (f"E12.ko.{_keep}.ends-{_end}", KO, f"@keep:{_keep} @consume:ends g k s r m {_end} f k {_end}")
        for _end in ("return", "escape", "left")]
    HANGUL_ENDED.append((f"E12.ko.{_keep}.ends-pending", KO,
                         f"@keep:{_keep} @consume:ends @stall:500 @fast:gksrm,return,fk @wait:900 return"))


TERMINAL = [(f"E11.{SHORT[mode]}.{keep}", mode, f"@keep:{keep} {typed}")
            for mode, typed in ((JA, "n i h o n return g o return delete a delete return"),
                                (PINYIN, "n i h a o space m a space delete"), (ZHUYIN, "s u 3 c l 3 return delete"),
                                (EN, "a b delete delete c space return"), (FR, "[ e [ x delete"))
            for keep in ("nothing", "nothingTold")]


# The core's design for a terminal: the document keeps the open syllable only, UIKit is not told of what leaves,
# and whatever ends a syllable is drain, hand over, tell. 한글 안녕하세요 값이 닭
SYLLABLE_WORDS = ("gksrmf", "dkssudgktpdy", "rkqtdl", "ekfr")
SYLLABLE_ENDS = {"space": "space", "return": "return", "delete": "delete", "escape": "escape", "left": "left",
                 "command": "!k"}


def syllable(end, fast):
    """The four words, each followed by `end`; fast ones come while the main thread sleeps, `end` with them."""
    step = SYLLABLE_ENDS[end]
    if fast:
        words = [f"@stall:400 @fast:{word},{step} @wait:700" for word in SYLLABLE_WORDS]
    else:
        words = [" ".join(word) + " " + step for word in SYLLABLE_WORDS]
    if end == "delete":
        words = [word + " space" for word in words]
    return "@keep:syllable @consume:ends " + " ".join(words)


SYLLABLE = [(f"E16.ko.{end}.{'fast' if fast else 'slow'}", KO, syllable(end, fast))
            for end in SYLLABLE_ENDS for fast in (False, True)]
for _action in ("leave", "place.twice"):
    SYLLABLE += [
        (f"E16.ko.{_action}.slow", KO, "@keep:syllable @consume:ends " + " ".join(
            " ".join(_word) + f" @act:{_action}" for _word in SYLLABLE_WORDS) + " f k space"),
        (f"E16.ko.{_action}.pending", KO, "@keep:syllable @consume:ends " + " ".join(
            f"@arm:pressBegan.after#{len(_word)}:{_action}:async @stall:400 @fast:{_word} @wait:700"
            for _word in SYLLABLE_WORDS) + " f k space"),
        (f"E16.ko.{_action}.next-key", KO, "@keep:syllable @consume:ends "
         f"@arm:pressBegan.after#5:{_action}:async @stall:400 @fast:gksrmfkrk @wait:700 space"),
    ]
# From a field, which keeps all its text, into such a terminal: what is UIKit's first call for the next jamo?
SYLLABLE += [(f"E17.ko.{action}.{when}", KO,
              ("g k s r m @act:" + action if when == "idle" else f"g k s r @arm:pressBegan.after:{action}:async m")
              + " @wait:300 f k space r k return")
             for action in ("terminal.text", "terminal.twice", "terminal.silent") for when in ("idle", "pending")]
TOUCH_SYLLABLE = [(f"E16.ko.{end}", KO, syllable(end, False)) for end in ("space", "return", "delete")]
TOUCH_SYLLABLE.append(("E17.ko.terminal.text", KO, "g k s r m @act:terminal.text @wait:300 f k space r k return"))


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
    # A6 of docs/input-core.md: which key repeats while two are down, and after either is released. Letters do not
    # repeat in English, so one of the two is always a key that does.
    ("E9.pair.delete-letter", EN,
     "@burst:abcdefghijklmnop @wait:500 @down:delete @wait:900 @down:a @wait:900 @up:a @wait:900 @up:delete c"),
    ("E9.pair.return-letter", EN, "@down:return @wait:900 @down:b @wait:900 @up:b @wait:900 @up:return c"),
    ("E9.pair.return-tab", EN, "@down:return @wait:900 @down:tab @wait:900 @up:tab @wait:900 @up:return c"),
    ("E9.pair.return-tab-first-up", EN, "@down:return @wait:900 @down:tab @wait:300 @up:return @wait:900 @up:tab c"),
    ("E9.pair.return-shift", EN, "@down:return @wait:900 @down:shift @wait:900 @up:shift @wait:900 @up:return c"),
    ("E9.pair.ja-letters", JA, "@down:a @wait:900 @down:i @wait:900 @up:i @wait:900 @up:a return"),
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
# What run.py's --phases names.
GROUPS = {
    "keys": E1,
    "repeat": REPEAT,
    "hangul": [*HANGUL_TYPED, *HANGUL_ENDED],
    "syllable": SYLLABLE,
    "stalls": STALLS,
    "pending": PENDING,
    "returns": RETURNS,
    "kept": KEPT,
    "echoes": ECHOES,
    "returning": RETURNING,
    "signs": SIGNS,
    "candidates": CANDIDATES,
    "behind-a-sign": BEHIND_A_SIGN,
    "taps": TAPS,
    "dead-keys": DEAD_KEYS,
    "dead-places": DEAD_PLACES,
    "accents": ACCENTS,
    "held-places": HELD_PLACES,
    "deletes": DELETES,
    "soft-zhuyin": [item for item in soft_drains(ZHUYIN) if ".selection." in item[0] or ".text." in item[0]],
    "long": LONG,
    "drains": [scenario for mode in (JA, KO, EN, PINYIN) for scenario in drains(mode)],
    "soft-drains": [scenario for mode in (KO, JA, PINYIN) for scenario in soft_drains(mode)],
    "terminal": TERMINAL,
    "commits": [scenario for mode in LANGUAGES for scenario in commits(mode)] + KANA_KEYS,
    "dead": [*DEAD, *LAYOUT],
    "commands": COMMANDS,
    "swaps-en": swaps(EN),
    "places-en": places(EN),
}
for _mode in LANGUAGES:
    GROUPS["cures-" + SHORT[_mode]] = cures(_mode)
    GROUPS["changes-" + SHORT[_mode]] = changes(_mode)
    GROUPS["places-" + SHORT[_mode]] = places(_mode)
    # These need a source the person switched to (run.py's `switched` phases): they ask whether it stays.
    GROUPS["swaps-" + SHORT[_mode]] = swaps(_mode)
    GROUPS["language-" + SHORT[_mode]] = [item for item in LANGUAGE if item[1] == _mode]
GROUPS["language-ja"] += CONSUME
HARDWARE = [scenario for group in GROUPS.values() for scenario in group]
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


TOUCH_HANGUL = [(f"E12.ko.{keep}.words", KO, hangul_words(keep, False))
                for keep in ("nothing", "tail.1", "tail.2", "word")]
TOUCH_HANGUL += [(f"E12.ko.{keep}.place", KO, f"@keep:{keep} g k s r m @act:place.text f k space")
                 for keep in ("nothing", "tail.2", "word")]


def touches(modes=LANGUAGES):
    """The software keyboard."""
    found = [("E1.keys", EN, "a b return space delete"), ("E9.hold-delete", EN, "a b c d e f g h @hold:delete:1.5")]
    for mode in modes:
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
