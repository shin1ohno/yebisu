# UIKit facts (iPadOS 27.2 Simulator, iPad Pro 13-inch M5, Xcode 27.2)

What UIKit does with a custom text view that has a hardware or software keyboard, recorded by
`scripts/ios/uikit-probe`. The input core's model of UIKit (`docs/input-core.md`) has to agree with this.

Run 1 is GitHub Actions run 51566022690, commit 5b80f93, 171 scenarios. `hid` is
`scripts/ios/uikit-probe/recordings/51566022690-hid.jsonl.gz` (hardware key events through CoreSimulator, key-down
and key-up separate), `touch` is `51566022690-touch.jsonl.gz` beside it (software keyboard). Numbers after `#` are
`seq` in that file; `report.py FILE --scenario NAME` prints a scenario. The probe's view keeps its whole text,
selection and marked range; yebisu's terminal does not (see "Open"). Simulator only: no fact here is about a Magic
Keyboard.

## When the text of a press arrives (E1): A1 and A2 are refuted

| # | Fact | Evidence |
|---|---|---|
| F1 | Text of a plain key does NOT come inside `pressesBegan`. It comes in a later run loop turn, from a source0: UIKit's own `UIKeyboardTaskQueue`, by `performSelector:onMainThread`. Not from the main queue. | hid, all scenarios: 1001 presses, 918 with text; 839 outside the press. E1.keys #30-36, #44-49 |
| F2 | It comes AFTER a `DispatchQueue.main.async` block queued in `pressesBegan`: in all 839. 800 of them also after a second main-queue hop AND `perform(afterDelay: 0)`, 18 after async and delay-0, 21 after async only. No fixed number of hops is safe. | hid; E1.keys #33-36 |
| F3 | Delay from the press: median 13 ms, 95% under 79 ms, longest 440 ms (first key after launch). Turns: up to 15. | hid, 918 presses |
| F4 | Text can come after `pressesEnded` and its markers: 8 of 918 presses. | hid E2.zhuyin.return, E2.ja.punctuation, E3.layout.fr, E1.consume-then-ja #642-654 |
| F5 | Synchronous, inside `pressesBegan`, are: Return and Escape that end a Japanese, Pinyin or Zhuyin composition (64 of 64 Return, 7 of 7 Escape); Space in Japanese and Pinyin compositions (11 of 11); arrows, when they do anything; the mark of a first dead key. NOT synchronous: Space in Zhuyin (6 of 7 later), Delete (always later), every key after a dead key. | hid E2.ja.return #1586-1590; E3.dead.fr #13192-13194; E1.controls #183-185; E2.zhuyin.space-return #17271 |
| F6 | `inputDelegate.textWillChange` (and so `selectionWillChange`) DRAINS pending keys: the text of a press still in the queue is delivered synchronously, inside that call, before it returns. Stack: `textWillChange:` > `selectionWillChange:` > `prepareForSelectionChange` > `UIKeyboardTaskQueue waitUntilAllTasksAreFinished`. `resignFirstResponder` does the same. | hid E4.ja.clear.text.pressBegan.after.inline #7241; E7.ja.place.text.pressBegan.after.inline #9392, .async #9524; E7.en the same two; 5 of 5 |

## Changing the text under a composition (E4, E7): A5 holds only if no key is pending

| # | Fact | Evidence |
|---|---|---|
| F7 | Told with `textWillChange/DidChange` (or the selection pair, or both, or one turn late) with no key pending: UIKit DROPS the composition. No callback at all, no commit. The next key starts a new composition. Even when nothing changed. | hid E4.ja.nothing.text, clear.text/selection/both/late, replace.text, unmark.text `.later`; E7.ja.place.text.later |
| F8 | NOT told: UIKit goes on with the old composition and marks ALL of it again in the new text at the next key (`にほn`, change, `g` gives `にほんg`, then `日本語`). In E7 the old word moves into the new document. | hid E4.ja.clear.silent.later #5557-5581; E7.ja.place.later #7512-7536 |
| F9 | Told while a key IS pending: `textWillChange` drains it into the old document (F6), and yet the composition survives. About 0.45 s later a candidate refresh marks the old text in the NEW document, and the next key continues it. | hid E4.ja.clear.text.pressBegan.after.inline #7241-7275; E7.ja.place.text.pressBegan.after.inline #9391-9426 and .async #9523-9557; 3 of 3 |
| F10 | Told in `pressesBegan` before `super`: that key starts a new composition in the new document (`n`, not `にほn`). | hid E7.ja.place.text.pressBegan.before.inline #9258-9265 |
| F11 | UIKit repeats `setMarkedText` with unchanged text about 430 ms after a Japanese key (candidate refresh): 312 times in Japanese. It is not a reply to any key. | hid, stack `generateCandidatesAsynchronously...` > `assertIntermediateText:` |
| F12 | Plain English after a place change goes to the document that is current when the text ARRIVES, so a key typed before a silent change lands in the new one; if told, F6 puts it in the old one. | hid E7.en.place.pressBegan.after.* (`p2:bcd`), E7.en.place.text.pressBegan.after.* (`p2:cd`) |

## How compositions end (E2, E3)

| # | Fact | Evidence |
|---|---|---|
| F13 | Japanese, Return: `setMarkedText` (same text), `unmarkText`, `setMarkedText("")`, all inside the press. Never `insertText`, never `"\n"`. The next Return gives `insertText("\n")`. | hid E2.ja.return #1585-1608 |
| F14 | KOREAN NEVER MARKS TEXT. It inserts, then rewrites what it inserted: `setSelectedTextRange` over the last one or two syllables, `deleteBackward`, `insertText`. 한ㄱ + ㅡ: select [0,2], delete, insert `한`, insert `그`. The syllable stays open: after Escape twice, the next key still rewrote it (한그 to 한금). Return gives one `"\n"`, Space one `" "`. | hid E2.ko.return #3428-3525; E2.ko.escape #4030-4066; E2.ko.delete |
| F14a | Every commit of marked text by Return, Space, a tapped candidate, the next letter or punctuation is `setMarkedText(final)` then `unmarkText`, and then at most the NEW text (`insertText("，")`, `setMarkedText("g")`). The committed text is never inserted again. Pinyin Return commits the letters (`nihao`). | hid E2.pinyin.punctuation #16571, E2.pinyin.return #15303; touch E2.ja.next-word #139, E2.ja.pick #1436, E2.pinyin.pick #1466 |
| F14b | Escape: Japanese and Pinyin clear the text (`setMarkedText("")`); a converted Japanese word needs two. ZHUYIN COMMITS it, by `insertText("你好")`. | hid E2.ja.escape #2109-2126; E2.pinyin.escape #15802; E2.zhuyin.escape #17713-17717 |
| F14c | Command-V in a Japanese or Pinyin composition commits it (`unmarkText`) inside the press. | hid E2.ja.commands #3234; E2.pinyin.commands #16877 |
| F14d | Space twice after a word becomes `". "`: `replaceRange` of the first space by `.`, inside the press, then `insertText(" ")`. Seen in Korean although every correction trait is off; not tried in English yet. | hid E2.ko.space-space-return #3758-3763 |
| F15 | Hardware Delete outside a composition is `setSelectedTextRange` over one character and then `deleteBackward`; with nothing before the cursor only `deleteBackward`. | hid E1.controls #142-143; E2.ko.delete #4424 |

## Keys from the press alone (E1 no-super, E3 dead keys)

| # | Fact | Evidence |
|---|---|---|
| F16 | A press not passed to `super` gives no text callback, alone or in a burst; the next key that is passed on works. A composition started later in the same view works (it was Zhuyin: Control-Space chose that source; Japanese is still to be recorded). | hid E1.consume, E1.consume-burst, E1.consume-then-ja |
| F17 | A dead key is recognisable: `characters` is empty while `charactersIgnoringModifiers` is not. Seen for US Option-e n u `` ` ``; French ^; US International ' ` ~ " ^. | hid E3.dead.* |
| F18 | Exception: with a dead key already open, the next dead key has `characters` = the first accent. Marked text exists then, so "marked text goes to UIKit" covers it. | hid E3.dead.fr #13318 |
| F19 | The key after a dead key carries the result in `characters` (`é`, `´x`), and with Return UIKit inserts ONE string ending in `\r`, not `\n` (`"¨\r"`). | hid E3.dead.en-option #13116-13122 |
| F20 | Escape after a dead key gives no callback: the accent stays marked and the next key replaces it. | hid E3.dead.en-option #13156-13175 |

## Repeat (E9)

| # | Fact | Evidence |
|---|---|---|
| F21 | A held letter does not repeat in English (one `insertText` in 1.2 s) or Korean; it does in Japanese. Delete, Return, Tab and arrows repeat. A6 is therefore not tested yet: its scenarios held letters. | hid E9.repeat.*, E9.hold-second |

## Open

- **Terminal-like document.** Korean (F14) selects and deletes text it inserted before. What it does when the
  document answers "empty" after each insertion, as a terminal's does, is NOT recorded. Next run.
- Whether telling twice (drain first, then change and tell) avoids F9. Next run.
- E5, E6, E8, E10, E9 with two repeating keys, Pinyin and Korean E4/E7 with hardware keys: not recorded yet.
- Whether the language survives a view swap or resign/become: the recorded cases are not usable, because the probe
  chose the source by overriding `textInputMode` and not by a real switch.
