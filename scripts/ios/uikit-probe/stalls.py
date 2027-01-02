"""Scenarios for keys that come while the main thread sleeps, and for keys that meet a dead key or a held key.

The steps are explained in scenarios.py. Presses are counted by `#`: Command-J is two of them.
"""
JA, PINYIN, KO = "ja_JP-Romaji", "zh_Hans-Pinyin", "ko_KR"
EN, FR, INTL = "en_US", "fr_FR", "en_AU"
SHORT = {JA: "ja", PINYIN: "pinyin", KO: "ko", EN: "en", FR: "fr", INTL: "intl"}
# Two keys that join when one composition gets both (か, ni, 가), two more keys, and something to compose before.
JOIN = {JA: ("k", "a", "k i", "n i"), PINYIN: ("n", "i", "h a", "w o"), KO: ("r", "k", "s k", "g k"),
        EN: ("a", "b", "c d", "x y")}


def sleeping(where, milliseconds, keys):
    """The keys while the main thread sleeps: before the first press comes, inside it, or in a block it queued."""
    if where == "queue":
        return f"@stall:{milliseconds} @fast:{keys}"
    hook, when = {"before-super": ("pressBegan.before", "inline"), "after-super": ("pressBegan.after", "inline"),
                  "block": ("pressBegan.after", "async")}[where]
    return f"@arm:{hook}:stall.{milliseconds}:{when} @fast:{keys}"


# E18: in which order do the waiting presses, their text and what the first press queued come?
STALLS = [(f"E18.en.{where}.{milliseconds}.{keys}", EN, f"@trace {sleeping(where, milliseconds, keys)} @wait:1400 e")
          for where in ("before-super", "after-super", "block", "queue") for milliseconds in (300, 900)
          for keys in ("ab", "abcd")]
STALLS += [(f"E18.{SHORT[mode]}.{where}.{keys}", mode, f"@trace {sleeping(where, 400, keys)} @wait:1200 return")
           for mode, keys in ((JA, "kaki"), (PINYIN, "niha"), (KO, "rksk")) for where in ("after-super", "queue")]

# E19: letter, a shortcut that opens an empty field, letter. When does UIKit hear of it?
PLACE_CHANGES = {
    # In the shortcut's press, silently; UIKit is told by a block it queues.
    "told-by-block": "@arm:kept:empty.late:inline",
    # Drain, change and tell in the shortcut's press.
    "shortcut-tells": "@arm:kept:empty.twice:inline",
    # Drain, change and tell in the next letter's press, before `super`.
    "letter-tells": "@arm:pressBegan.before#4:empty.twice:inline",
    # Changed in the shortcut's press; the next letter's press only drains and tells.
    "changed-then-letter-tells": "@arm:kept:empty.silent:inline @arm:pressBegan.before#4:nothing.twice:inline",
}
for _mode in (JA, PINYIN, KO):
    _first, _second, _more, _composed = JOIN[_mode]
    for _name, _arm in PLACE_CHANGES.items():
        for _where in ("queue", "after-super"):
            STALLS.append((f"E19.{SHORT[_mode]}.{_name}.{_where}", _mode,
                           f"@trace @consume:shortcut {_arm} {sleeping(_where, 400, f'{_first},!j,{_second}')} "
                           f"@wait:1300 {_more} @wait:500 return"))
        STALLS.append((f"E19.{SHORT[_mode]}.{_name}.composing", _mode,
                       f"{_composed} @trace @consume:shortcut {_arm} "
                       f"{sleeping('queue', 400, f'{_first},!j,{_second}')} @wait:1300 {_more} @wait:500 return"))

# E20: the same with a touch on something else as the second event.
TOUCH_CHANGES = {
    "none": "", "told-by-block": "@arm:touch:empty.late:inline", "touch-tells": "@arm:touch:empty.twice:inline",
    "letter-tells": "@arm:pressBegan.before#2:empty.twice:inline",
}
TAPS = [(f"E20.{SHORT[mode]}.{name}", mode,
         f"@trace {arm} @stall:2500 @fast:{JOIN[mode][0]} @screentap @fast:{JOIN[mode][1]} @wait:3000 "
         f"{JOIN[mode][2]} @wait:500 return")
        for mode in (EN, JA, PINYIN, KO) for name, arm in TOUCH_CHANGES.items() if mode != EN or name == "none"]
# In case `screentap` cannot be made: XCUITest's tap, started before the sleep. The timestamps tell when it came.
TAPS += [(f"E20.en.soon-{delay}", EN, f"@trace @tapsoon @wait:{delay} @arm:pressBegan.after:stall.2000:inline "
          "@fast:a @wait:1500 @fast:b @wait:2000 c") for delay in (200, 500, 900)]

# E21: a dead key, then a key that is no letter; then an e, which would take the accent.
DEAD = {FR: "[", INTL: "'"}
NO_LETTERS = ("escape", "left", "right", "up", "down", "return", "tab", "delete", "^c", "f1")
DEAD_KEYS = [(f"E21.{SHORT[mode]}.{key.replace('^', 'control-')}.{'kept' if kept else 'super'}", mode,
              f"{'@consume:endsAll ' if kept else ''}{dead} {key} e c return")
             for mode, dead in DEAD.items() for kept in (False, True) for key in NO_LETTERS]
# The view says that nothing is marked although UIKit marked the accent.
DEAD_KEYS += [(f"E21.{SHORT[mode]}.unmarked.{'-'.join(keys.split())}", mode,
               f"@queries @arm:setMarkedText:unmark.silent:inline {dead} {keys} return")
              for mode, dead in DEAD.items() for keys in ("e c", "x c", "escape e c", "delete e c", "left e c")]
# Without a word to UIKit, and with one tell only, for comparison with `kept`.
DEAD_KEYS += [(f"E21.{SHORT[mode]}.{action}.e", mode, f"{dead} @act:{action} e c return")
              for mode, dead in DEAD.items() for action in ("unmark.text", "unmark.twice", "clear.twice")]

# E24: a dead key, then another place, then a letter. The accent waits in the key translation (E21 *.twice).
DEAD_PLACES = [(f"E24.{SHORT[mode]}.{name}", mode, steps.format(dead=dead) + " e c return")
               for mode, dead in DEAD.items() for name, steps in (
                   ("place", "{dead} @act:place.twice"), ("leave", "{dead} @act:leave"),
                   ("tap", "@arm:touch:leave:inline {dead} @screentap @wait:300"),
                   ("shortcut", "@consume:shortcut @arm:kept:leave:inline {dead} !j"),
                   ("shortcut-stalled", "@consume:shortcut @arm:kept:leave:inline @stall:400 @fast:{dead},!j,e @wait:900"),
                   ("resign", "{dead} @act:resignPlace @wait:300"))]

# E25: the core's way with a dead key (App: Consume.accent): what does the key after it say, kept or passed on?
ACCENTS = []
for _mode, _dead in ((FR, "["), (INTL, "'"), (EN, "~e")):
    for _name, _steps in (
            # 1: one letter that combines, one that does not, and the letter after each.
            ("letter.block", "@consume:accent {dead} e c {dead} x c"),
            ("letter.now", "@consume:accentNow {dead} e c {dead} x c"),
            # 2: every 40 ms.
            ("paced.block", "@consume:accent @paced:40:{dead},e,{dead},e,x @wait:700 c"),
            ("paced.now", "@consume:accentNow @paced:40:{dead},e,{dead},e,x @wait:700 c"),
            ("paced.super", "@paced:40:{dead},e,{dead},e,x @wait:700 c"),
            # 3: the second dead key kept, and passed on.
            ("twice.block", "@consume:accent {dead} {dead} e c"), ("twice.super", "{dead} {dead} e c"),
            # 4 and 5.
            ("space.block", "@consume:accent {dead} space e c"),
            ("tap.block", "@consume:accent @arm:touch:empty.twice:inline {dead} @screentap @wait:300 e c"),
            # 6: UIKit never sees the dead key.
            ("dead-kept", "@consume:dead {dead} e c"),
            # 7.
            ("resign.block", "@consume:accent {dead} @act:resignBecome @wait:300 e c"),
            ("resign.super", "{dead} @act:resignBecome @wait:300 e c"),
            # The letter comes before UIKit handled the dead key.
            ("stall.block", "@consume:accent @stall:400 @fast:{dead},e,{dead},x,c @wait:1000 c"),
            ("stall.now", "@consume:accentNow @stall:400 @fast:{dead},e,{dead},x,c @wait:1000 c"),
            ("stall.super", "@stall:400 @fast:{dead},e,{dead},x,c @wait:1000 c")):
        ACCENTS.append((f"E25.{SHORT[_mode]}.{_name}", _mode, _steps.format(dead=_dead) + " return"))

# E22: a held key while the one view answers from another document.
HELD_PLACES = [(f"E22.{SHORT[mode]}.{action}", mode,
                f"@down:a @wait:900 @act:{action} @wait:900 @up:a @wait:500 {JOIN[mode][2]} return")
               for mode in (JA, PINYIN) for action in ("place", "place.text", "place.twice", "leave")]

# E23: Delete until nothing is left, against a document that keeps everything: 안녕하세요 has twelve jamo.
_WORD = "d k s s u d g k t p d y"
DELETES = [(f"E23.ko.{keep}.slow", KO, f"@keep:{keep} {_WORD} {' '.join(['delete'] * 14)} r k space")
           for keep in ("all", "syllable", "nothing")]
DELETES += [(f"E23.ko.{keep}.fast", KO,
             f"@keep:{keep} @stall:400 @fast:{_WORD.replace(' ', '')},delete,delete,delete,delete @wait:1200 space")
            for keep in ("all", "syllable", "nothing")]
TOUCH_DELETES = [("E23.ko.syllable", KO, f"@keep:syllable {_WORD} {' '.join(['delete'] * 7)} space")]
