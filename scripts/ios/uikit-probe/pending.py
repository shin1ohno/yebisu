"""Scenarios for many keys that wait at once: what one or two tells deliver, and what UIKit's own field makes of them.

The steps are explained in scenarios.py. The letters of each word differ from kana to kana and from syllable to
syllable, so that a missing or doubled part shows.
"""
JA, PINYIN = "ja_JP-Romaji", "zh_Hans-Pinyin"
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


PENDING = [scenario for mode in (JA, PINYIN) for scenario in pending(mode)]
