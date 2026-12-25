"""The input sources a scenario can name and which key of a US keyboard types what in them.

A Simulator has a US keyboard attached. What its keys mean follows the input source's own hardware layout, as it does
on an iPad: with French AZERTY the key left of S types q. A scenario writes the character that is on the key cap of
the language (`q`, `ㅎ`, `ㄋ`), and this file finds the key.

The Kana source takes romaji from a US keyboard: さくら typed on the kana places of a Japanese keyboard came out as
xほ (run 51760063743). Its kana are keys of the software keyboard only.
"""

ENGLISH, FRENCH, ROMAJI, KANA, PINYIN, ZHUYIN, KOREAN = (
    "en", "fr", "ja", "ja-kana", "zh-pinyin", "zh-zhuyin", "ko")

# What Settings would write into AppleKeyboards for each, and the language UIKit then reports.
SOURCES = {
    ENGLISH: ("en_US@sw=QWERTY;hw=Automatic", "en-US"),
    FRENCH: ("fr_FR@sw=AZERTY-French;hw=Automatic", "fr-FR"),
    ROMAJI: ("ja_JP-Romaji@sw=QWERTY-Japanese;hw=Automatic", "ja-JP"),
    KANA: ("ja_JP-Kana@sw=Kana;hw=Automatic", "ja-JP"),
    PINYIN: ("zh_Hans-Pinyin@sw=Pinyin-Simplified;hw=Automatic", "zh-Hans"),
    ZHUYIN: ("zh_Hant-Zhuyin@sw=Zhuyin;hw=Automatic", "zh-Hant"),
    KOREAN: ("ko_KR@sw=Korean;hw=Automatic", "ko-KR"),
}

# Characters that only the software keyboard has as keys.
SOFT_ONLY = {KANA: "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわをんー"}

# Key cap of the US keyboard -> characters without and with Shift.
US_SHIFTED = dict(zip("`1234567890-=[]\\;',./", '~!@#$%^&*()_+{}|:"<>?'))
KOREAN_KEYS = dict(zip("qwertasdfgzxcvyuiophjklbnm", "ㅂㅈㄷㄱㅅㅁㄴㅇㄹㅎㅋㅌㅊㅍㅛㅕㅑㅐㅔㅗㅓㅏㅣㅠㅜㅡ"))
KOREAN_SHIFTED = dict(zip("qwertop", "ㅃㅉㄸㄲㅆㅒㅖ"))
ZHUYIN_KEYS = dict(zip("1qaz2wsxedcrfv5tgbyhnujm8ik,9ol.0p;/-", "ㄅㄆㄇㄈㄉㄊㄋㄌㄍㄎㄏㄐㄑㄒㄓㄔㄕㄖㄗㄘㄙㄧㄨㄩㄚㄛㄜㄝㄞㄟㄠㄡㄢㄣㄤㄥㄦ"))
ZHUYIN_KEYS.update({"3": "ˇ", "4": "ˋ", "6": "ˊ", "7": "˙"})
# As recorded (scripts/ios/uikit-probe, E3.layout.fr). ^ and ¨ are dead keys.
FRENCH_KEYS = {
    **{letter: letter for letter in "bcdefghijklnoprstuvxy"}, **dict(zip("aqzw;m,./`'", "qawzm,;:=<ù")),
    **dict(zip("1234567890-=[]", "&é\"'(§è!çà)-^$")),
}
FRENCH_SHIFTED = {**dict(zip("[]'`m,./-=", "¨*%>?./+°_")), **{digit: digit for digit in "1234567890"}}


def table(language):
    """Character -> (US key, with Shift)."""
    letters = "abcdefghijklmnopqrstuvwxyz"
    keys = {letter: (letter, False) for letter in letters + "`1234567890-=[]\\;',./"}
    keys.update({letter.upper(): (letter, True) for letter in letters})
    keys.update({shifted: (key, True) for key, shifted in US_SHIFTED.items()})
    plain, shifted = {
        FRENCH: (FRENCH_KEYS, FRENCH_SHIFTED), KOREAN: (KOREAN_KEYS, KOREAN_SHIFTED),
        ZHUYIN: (ZHUYIN_KEYS, {}),
    }.get(language, ({}, {}))
    if language == FRENCH:
        keys = {plain[key].upper(): (key, True) for key in plain if "a" <= plain[key] <= "z"}
    keys.update({character: (key, True) for key, character in shifted.items()})
    keys.update({character: (key, False) for key, character in plain.items()})
    keys[" "] = ("space", False)
    return keys


TABLES = {language: table(language) for language in SOURCES}


def key_for(character, language):
    """The US key that types `character`, and whether Shift is held; None when the language has no such key."""
    return TABLES[language].get(character)
