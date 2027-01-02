"""Scenarios for many keys that wait at once: what one or two tells deliver, and what UIKit's own field makes of them.

The steps are explained in scenarios.py. The letters of each word differ from kana to kana and from syllable to
syllable, so that a missing or doubled part shows.
"""
JA, PINYIN, ZHUYIN = "ja_JP-Romaji", "zh_Hans-Pinyin", "zh_Hant-Zhuyin"
SHORT = {JA: "ja", PINYIN: "pinyin"}
WORDS = {JA: "kakikukekosasu", PINYIN: "womendoushigea"}
COUNTS = (4, 6, 8, 12)


def each(count, *arms):
    """Every arm once for each of `count` presses."""
    return " ".join(f"@arm:{arm}" for arm in arms for _ in range(count))


def pending(mode):
    """E26. `@stall` holds the main thread while all keys come; the last press has every key before it pending."""
    name, found = SHORT[mode], []
    for count in COUNTS:
        keys = WORDS[mode][:count]
        held = f"@stall:700 @fast:{keys} @wait:1800"
        for how, arms in (
                # One tell, two in a row, both from inside the last press, and one from a block the last press queued.
                ("once", f"@arm:pressBegan.after#{count}:drain:inline "),
                ("two", f"@arm:pressBegan.after#{count}:drain.two:inline "),
                ("once-async", f"@arm:pressBegan.after#{count}:drain:async "),
                ("two-async", f"@arm:pressBegan.after#{count}:drain.two:async "),
                # The first press queues the tell, before the others are seen.
                ("first-async", "@arm:pressBegan.after:drain:async "),
                # No tell at all.
                ("none", "")):
            found.append((f"E26.{name}.{count}.{how}", mode, f"@trace {arms}{held} return"))
        found.append((f"E26.{name}.{count}.native", mode, f"@native {held} return"))
    keys = WORDS[mode][:8]
    # An app that is busy 60 ms with every press, and asks for a block with every press as the input core does.
    busy = each(8, "pressBegan.before:stall.60:inline")
    asks = each(8, "pressBegan.after:drain:async")
    found += [
        (f"E26.{name}.busy.asks", mode, f"@trace {busy} {asks} @fast:{keys},return @wait:2500 a return"),
        (f"E26.{name}.busy.none", mode, f"@trace {busy} @fast:{keys},return @wait:2500 a return"),
        (f"E26.{name}.busy.native", mode, f"@native {busy} @fast:{keys},return @wait:2500 a return"),
        # Without any stall: the speed of real-input's `fast` pace.
        (f"E26.{name}.idle.none", mode, f"@trace @fast:{keys},return @wait:1500 a return"),
        (f"E26.{name}.idle.native", mode, f"@native @fast:{keys},return @wait:1500 a return"),
    ]
    return found


def returns(mode):
    """E27. Return behind letters that are pending: does a tell in Return's press, before `super`, save the text that
    UIKit loses otherwise (F74)?"""
    name, keys = SHORT[mode], WORDS[mode][:8]
    end = "@wait:1500 a return"
    found = []
    for speed, before in (("stalled", "@stall:700 "), ("idle", "")):
        for how, arms in (("none", ""), ("drain", "@arm:pressBegan.before#9:drain:inline "),
                          ("two", "@arm:pressBegan.before#9:drain.two:inline "),
                          ("selection", "@arm:pressBegan.before#9:drain.selection:inline ")):
            found += [(f"E27.{name}.{speed}.{how}.{turn}", mode, f"@trace {arms}{before}@fast:{keys},return {end}")
                      for turn in (1, 2)]
        found += [(f"E27.{name}.{speed}.native.{turn}", mode, f"@native {before}@fast:{keys},return {end}")
                  for turn in (1, 2)]
    # A person who types quickly: 90, 60 and 40 ms from key to key, Return just as soon.
    found += [(f"E27.{name}.paced-{pace}.{how}", mode, f"{first}@paced:{pace}:{keys},return {end}")
              for pace in (90, 60, 40) for how, first in (("none", "@trace "), ("native", "@native "))]
    return found


def kept(mode):
    """E28. The core's way (`@consume:ends`): the view keeps a Return behind pending letters, tells UIKit once, commits
    what is marked then by itself and tells again. Is everything there, and does the next word start clean? And
    Escape behind pending letters, given to UIKit: what is left?"""
    name, found = SHORT[mode], []
    word, following = {JA: ("kakikuke", "sasi"), PINYIN: ("nihao", "women")}[mode]
    slowly = " ".join(following)
    presses = len(word) + 1
    for speed, before, typed in (
            ("stalled", "@stall:700 ", "@fast"), ("idle", "", "@fast"), ("paced-60", "", "@paced:60"),
            ("busy", each(presses, "pressBegan.before:stall.60:inline") + " ", "@fast")):
        for turn in (1, 2):
            found += [
                (f"E28.{name}.{speed}.later.{turn}", mode,
                 f"@trace @consume:ends {before}{typed}:{word},return @wait:1800 {slowly} return"),
                # The next word follows without a pause as well.
                (f"E28.{name}.{speed}.at-once.{turn}", mode,
                 f"@trace @consume:ends {before}{typed}:{word},return,{following},return @wait:2500 {slowly} return"),
                (f"E28.{name}.{speed}.escape.{turn}", mode,
                 f"@trace {before}{typed}:{word},escape @wait:1800 {slowly} return"),
                (f"E28.{name}.{speed}.escape-native.{turn}", mode,
                 f"@native {before}{typed}:{word},escape @wait:1800 {slowly} return"),
            ]
    return found


def echoes():
    """E29. Return comes when UIKit's candidate refresh is due, 120 to 440 ms after the last letter: how often is the
    word marked again after its commit (F78), and what does the next letter do when the view did not take that?"""
    ways = [("native", "@native "), ("given", "@arm:pressBegan.before#5:drain:inline ")]
    ways += [(f"kept.{echo}", f"@consume:ends @echo:{echo} ") for echo in ("takes", "drops", "dropsAndTells")]
    return [(f"E29.ja.{pause}.{way}.{turn}", JA, f"{before}@paced:60:sasi,%{pause},return @wait:900 k a return")
            for turn in (1, 2) for pause in range(120, 441, 40) for way, before in ways]


def places_with_echo():
    """E30. The text changes to another one some time after a word's last letter, with a tell before and a tell after
    the change (`leave`): how often is the word marked in the NEW text within 600 ms, does a further tell end that,
    and does the next word start clean?"""
    ways = [("takes", "", False), ("takes-tell", "", True), ("drops", "@echo:drops ", False),
            ("dropsAndTells", "@echo:dropsAndTells ", False)]
    found = []
    for mode, word, pauses, turns in ((JA, "sasi", (40, 120, 200, 280, 360, 440), (1, 2)),
                                      (PINYIN, "nihao", (40, 200, 360), (1,))):
        last = len(word)
        for turn in turns:
            for pause in pauses:
                for way, echo, tell in ways:
                    more = f"@arm:pressBegan.before#{last}:drain:after.{pause + 700} " if tell else ""
                    found.append((f"E30.{SHORT[mode]}.{pause}.{way}.{turn}", mode,
                                  f"{echo}{more}@arm:pressBegan.after#{last}:leave:after.{pause} @paced:60:{word} "
                                  "@wait:1600 k a return"))
        # The change comes with letters still pending.
        found += [(f"E30.{SHORT[mode]}.pending.{way}.{turn}", mode,
                   f"{echo}@arm:pressBegan.after#{last}:leave:async @fast:{word} @wait:1600 k a return")
                  for turn in (1, 2) for way, echo, tell in ways if not tell]
    return found


def returning():
    """E31, E32. The word comes back when it is ended in the last 60 ms before its candidate refresh, which is due some
    440 ms after the last letter (E29). A key that waits for the view to be quiet hits that moment often, so E31 is
    just words and Returns. In E32 the place changes about then."""
    found = [(f"E31.ja.{echo}.{turn}", JA, f"@consume:ends @echo:{echo} " + "k a return s i return " * 4)
             for turn in range(1, 6) for echo in ("takes", "drops", "dropsAndTells")]
    found += [(f"E32.ja.{pause}.{echo}.{turn}", JA,
               f"@echo:{echo} @arm:pressBegan.after#4:leave:after.{pause} @fast:sasi @wait:1300 k a return")
              for turn in (1, 2, 3) for pause in range(370, 431, 10) for echo in ("takes", "dropsAndTells")]
    return found


def signs():
    """E33. Letters, a comma and Delete right behind each other. The comma ends the word: in which order do the word, the
    sign and the Delete come, and what does a document see that keeps nothing it has handed over, as a terminal's?"""
    found = []
    # Without Shift that key is a letter in Zhuyin.
    for name, mode, word, sign in (("pinyin", PINYIN, "nihao", "comma"), ("ja", JA, "nihonn", "comma"),
                                   ("zhuyin", ZHUYIN, "su3cl3", "+comma")):
        for speed, typed, turns in (("stalled", f"@stall:700 @fast:{word},{sign},delete", (1, 2)),
                                    ("idle", f"@fast:{word},{sign},delete", (1, 2)),
                                    ("slow", " ".join(word) + f" {sign} delete", (1,))):
            for place, before in (("view", ""), ("terminal", "@keep:nothing "), ("native", "@native ")):
                found += [(f"E33.{name}.{speed}.{place}.{turn}", mode, f"{before}{typed} @wait:1200 a return")
                          for turn in turns]
    return found


def candidates():
    """E34. Keys for the candidates: Space that comes while letters are on their way or right behind the last one, what
    Return does after the arrows, and Escape after UIKit converted the word by itself. In UIKit's own field as well."""
    found = []
    for place, before in (("view", ""), ("native", "@native ")):
        for turn in (1, 2):
            for name, mode, word in (("pinyin", PINYIN, "nihao"), ("zhuyin", ZHUYIN, "su3cl3"), ("ja", JA, "nihonn")):
                found.append((f"E34.{name}.space.stalled.{place}.{turn}", mode,
                              f"{before}@stall:700 @fast:{word},space @wait:1500 return @wait:600 a return"))
                found += [(f"E34.{name}.space.{pause}.{place}.{turn}", mode,
                           f"{before}@paced:60:{word},%{pause},space @wait:1500 return @wait:600 a return")
                          for pause in (0, 60, 120, 240)]
            found.append((f"E34.ja.arrows.{place}.{turn}", JA,
                          f"{before}n i h o n n @wait:800 left right return @wait:500 return @wait:500 a return"))
            found.append((f"E34.ja.escape.{place}.{turn}", JA,
                          f"{before}k a k i k u @wait:1000 k e @wait:1000 escape @wait:500 a i return"))
    return found


def behind_a_sign():
    """E35. Pinyin: a key right behind a comma or a Delete that ends the word, with the letters before that on their way.
    UIKit drops a Space behind letters (F86). Does it drop this one, and what becomes of an arrow and of Tab?"""
    found = []
    for place, before in (("terminal", "@keep:nothing "), ("native", "@native ")):
        for turn in (1, 2):
            for speed, stall in (("stalled", "@stall:700 "), ("idle", "")):
                for key in ("space", "left", "tab"):
                    found.append((f"E35.pinyin.comma.{key}.{speed}.{place}.{turn}", PINYIN,
                                  f"{before}{stall}@fast:nihao,comma,{key} @wait:1200 a return"))
                found.append((f"E35.pinyin.delete.space.{speed}.{place}.{turn}", PINYIN,
                              f"{before}{stall}@fast:n,delete,space @wait:1200 a return"))
    return found


BEHIND_A_SIGN = behind_a_sign()
CANDIDATES = candidates()
SIGNS = signs()
RETURNING = returning()
ECHOES = echoes() + places_with_echo()
KEPT = [scenario for mode in (JA, PINYIN) for scenario in kept(mode)]
RETURNS = [scenario for mode in (JA, PINYIN) for scenario in returns(mode)]
PENDING = [scenario for mode in (JA, PINYIN) for scenario in pending(mode)]
