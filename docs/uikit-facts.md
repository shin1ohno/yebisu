# UIKit facts (iPadOS 27.2 Simulator, iPad Pro 13-inch M5, Xcode 27.2)

What UIKit does with a custom text view that has a hardware or software keyboard, recorded by
`scripts/ios/uikit-probe`. The input core's model of UIKit (`docs/input-core.md`) has to agree with this.

Every fact names its evidence: a recording in `scripts/ios/uikit-probe/recordings`, a scenario, and after `#` the
`seq` of the lines. `python3 scripts/ios/uikit-probe/report.py FILE --scenario NAME` prints them.

| Short name | File | Run |
|---|---|---|
| R1 hid, R1 touch | `51566022690-hid`, `51566022690-touch` | 51566022690, commit 5b80f93, 171 scenarios |
| R2 hangul, R2 cures, R2 drains, R2 terminal, R2 touch | `51573921730-hid-hangul`, `-hid-cures-ja_cures-pinyin_cures-zhuyin`, `-hid-drains_keys_repeat_commands`, `-hid-terminal_swaps-en`, `-touch-hangul` | 51573921730, commit 6db04c7, 201 scenarios |

`hid` means hardware key events sent through CoreSimulator, key-down and key-up separate; `touch` means the software
keyboard. The view keeps its whole text unless a fact says otherwise. **Simulator only**: nothing here is about a
Magic Keyboard, and times are those of a shared CI machine. On that machine some keys stayed down long enough to
repeat; scenarios where that happened are not used as evidence for the text they produced.

## When the text of a press arrives

| # | Fact | Evidence |
|---|---|---|
| F1 | Text of a plain key does NOT come inside its own `pressesBegan`. It comes in a later run loop turn from a source0: UIKit's `UIKeyboardTaskQueue`, by `performSelector:onMainThread`, not from the main queue. | R1 hid, all scenarios: 1001 presses, 918 with text, 839 outside the press. E1.keys #30-49 |
| F2 | It comes AFTER a `DispatchQueue.main.async` block queued in `pressesBegan`: all 839. 800 of them also after a second main-queue hop AND `perform(afterDelay: 0)`. No fixed number of hops is safe. | R1 hid; E1.keys #33-36 |
| F3 | Delay from the press: median 13 ms, 95% under 79 ms, longest 440 ms (first key after launch). | R1 hid, 918 presses |
| F4 | Text can come after the release and its markers: 8 of 918 presses. | R1 hid E2.zhuyin.return, E1.consume-then-ja #642-654 |
| F5 | Synchronous, inside `pressesBegan`: Return and Escape that end a Japanese, Pinyin or Zhuyin composition (64 of 64, 7 of 7); Space in Japanese and Pinyin compositions (11 of 11); arrows, when they do anything; a first dead key. NOT: Space in Zhuyin (6 of 7 later), Delete (never), keys after a dead key. | R1 hid E2.ja.return #1586-1590; E3.dead.fr #13192-13194; E2.zhuyin.space-return #17271 |
| F6 | When keys come faster than their text, the text of an EARLIER key can come inside `pressesBegan` or `pressesEnded` of a later one. Text belongs to the oldest press still without text. | R2 drains E14.ko.key1.async #902-914; R2 hangul E12.ko.nothing.ends-pending #13414-13433 |

## Draining and telling UIKit

`tell` is `inputDelegate.textWillChange` then `textDidChange`; `drain` is a `tell` without a change.

| # | Fact | Evidence |
|---|---|---|
| F7 | `textWillChange` delivers the text of every pending key synchronously, before it returns (`selectionWillChange` > `prepareForSelectionChange` > `UIKeyboardTaskQueue waitUntilAllTasksAreFinished`). So does `resignFirstResponder`. | R1 hid E4.ja.clear.text.pressBegan.after.inline #7241 (stack); R1 hid E7 5 of 5 |
| F8 | One drain delivers 1 to 4 pending keys in the order typed, 24 of 24. A key pressed right after it is neither lost nor doubled. | R2 drains E14.*, for example E14.ja.key3.async #499-622 |
| F9 | A `tell` with NO key pending ends the composition: no callback, no commit. It does so even when nothing changed. The document still has its marked text, and the next key's `setMarkedText` REPLACES it: that text is lost unless the app kept it. | R1 hid E4.ja.nothing.text.later #5426-5435; E4.ja.clear.*, E7.ja.place.text.later |
| F10 | In Korean every `tell` ends the open syllable, with or without a pending key: a drain between two jamo gives `ㅎㅏㄴ그라` or `하ㄴ그라` for 한그라. **A drain is only for ending a composition.** | R2 drains E14.ko.key1.async #885-976, E14.ko.key2.inline #1254-1383 |
| F11 | NOT told: UIKit goes on and marks the WHOLE old composition again in the new text at the next key. | R1 hid E4.ja.clear.silent.later #5557-5581; E7.ja.place.later #7512-7536 |
| F12 | A single `tell` around the change while a key IS pending does not end the composition (6 of 6; ja, pinyin, zhuyin). The pending text goes to the old document, and then the old word is marked in the NEW one, by a candidate refresh about 0.45 s later or by the next key. | R2 cures E13.ja.place.text.inline #6-132; R1 hid E7.ja.place.text.pressBegan.after.* |
| F13 | These end it, 6 of 6 each: drain, then change and tell in the same block; the same one main-queue hop later; drain and change, tell one hop later; tell with the change, tell again one hop later; `resignFirstResponder` before the change (this one commits into the old document). | R2 cures E13.*.place.twice, .hop, .hopTell, .again, resignPlace; E13.ja.place.twice.inline #264-395 |
| F14 | Waiting 500 ms before the last `tell` is wrong: the old word was marked in the new document in 3 of 6. | R2 cures E13.ja.place.waitTell.async #1180-1311 |
| F15 | Telling once in `pressesBegan` before `super` works only if nothing is pending: with earlier keys pending the composition survived 5 of 5. Drain first, then change and tell: ended 6 of 6. | R2 cures E13.*.before-super.*; E13.ja.place.text.before-super.key5 #2228-2351 |
| F16 | UIKit repeats `setMarkedText` with unchanged text about 430 ms after a Japanese key (candidate refresh), without any key. | R1 hid, 312 times, stack `generateCandidatesAsynchronously...` |
| F17 | Plain English after a place change goes to the document that is current when the text arrives. | R1 hid E7.en.place.pressBegan.after.* (`p2:bcd`), E7.en.place.text.pressBegan.after.* (`p2:cd`) |

## How compositions end

| # | Fact | Evidence |
|---|---|---|
| F18 | Japanese, Return: `setMarkedText` (same text), `unmarkText`, `setMarkedText("")`, all inside the press. Never `insertText`, never `"\n"`. The next Return gives `insertText("\n")`. | R1 hid E2.ja.return #1585-1608 |
| F19 | Every commit by Return, Space, a tapped candidate, the next letter or punctuation is `setMarkedText(final)`, `unmarkText`, and then at most NEW text. The committed text is never inserted again. Pinyin Return commits the letters. | R1 hid E2.pinyin.punctuation #16571, E2.pinyin.return #15303; R1 touch E2.ja.next-word #139, E2.ja.pick #1436, E2.pinyin.pick #1466 |
| F20 | Escape: Japanese and Pinyin clear the text (`setMarkedText("")`; a converted Japanese word needs two). ZHUYIN COMMITS it, by `insertText`. | R1 hid E2.ja.escape #2109-2126; E2.zhuyin.escape #17713-17717 |
| F21 | A long Japanese composition commits its FRONT by itself: `insertText(front)` while the marked range is still there (it replaces the marked text), then `setMarkedText(rest)` in the SAME turn, 6 to 9 ms later. 4 of 4; first at 11 characters. | R1 hid E9.repeat.ja-letter #1173-1177; R2 drains E9.pair.ja-letters #5571-5575 |
| F22 | Command-V in a Japanese or Pinyin composition commits it inside the press, then calls `paste:`, also inside that press. A `UIKeyCommand` action runs inside the press as well. | R1 hid E2.ja.commands #3234-3246; R2 drains E10.paste #5849-5851, E10.key-command #5908-5910 |

## Korean

| # | Fact | Evidence |
|---|---|---|
| F23 | Korean never marks text. It inserts, then rewrites what it inserted: `setSelectedTextRange` over the last one or two syllables, `deleteBackward`, `insertText`. | R1 hid E2.ko.return #3428-3525 |
| F24 | It needs NO text in the document. Against one that answers "empty" after every insert, UIKit leaves out the selection and rewrites one syllable by `deleteBackward`, `insertText`. All of 한글 안녕하세요 값이 갑시 닭 달기 were right, typed slowly, fast, and by touch. | R2 hangul E12.ko.nothing.words #219-899, .fast; R2 touch E12.ko.nothing.words #6-171 |
| F25 | A document that keeps the last 1, 2 or 3 characters and drops older ones without telling works as well (6 of 6 hardware, 2 of 2 touch). | R2 hangul E12.ko.tail.*; E12.ko.tail.1.words #1596-2278 |
| F26 | Telling after each insert, or whenever a character is dropped, breaks the syllables apart. | R2 hangul E12.ko.nothingTold.words #900-1595, E12.ko.tailTold.* |
| F27 | Space and Return close a syllable. Escape, arrows and Command keys do NOT: the next jamo still rewrites it. | R2 hangul E12.ko.nothing.escape #12240-12385, .command #12531-12689 |
| F28 | If the view keeps such a key, drains, hands the text over, tells and only then acts, the next jamo starts a new syllable. Right for Return, Escape and left arrow, also with four keys pending. | R2 hangul E12.ko.*.ends-*; E12.ko.nothing.ends-pending #13389-13523 |

## Keys from the press alone

| # | Fact | Evidence |
|---|---|---|
| F29 | A press not passed to `super` gives no text callback, alone or in a burst; the next key that is passed on works. | R1 hid E1.consume, E1.consume-burst |
| F30 | In English, French and US International `insertText` equals `UIKey.characters`: 257 of 258 plain presses; in the other one the text of two keys came together. | R1 hid |
| F31 | A dead key is recognisable: `characters` is empty, `charactersIgnoringModifiers` is not. Seen for US Option-e n u `` ` ``; French ^; US International ' ` ~ " ^. | R1 hid E3.dead.* |
| F32 | With a dead key already open, the next dead key has `characters` = the first accent. Marked text exists then. | R1 hid E3.dead.fr #13318 |
| F33 | The key after a dead key carries the result (`é`, `´x`); with Return UIKit inserts ONE string ending in `\r`, not `\n`. | R1 hid E3.dead.en-option #13116-13122 |
| F34 | Escape after a dead key gives no callback: the accent stays marked and the next key replaces it. | R1 hid E3.dead.en-option #13156-13175 |
| F35 | Delete outside a composition is `setSelectedTextRange` over one character and `deleteBackward`; with nothing before the cursor only `deleteBackward`. | R1 hid E1.controls #142-143; R2 terminal E11.*.nothing |
| F36 | Space twice after a word becomes `". "`: `replaceRange` of the first space inside the press, then `insertText(" ")`, although every correction trait is off. Not when the document answers empty, and not when the view types the characters itself. | R2 drains E1.double-space #3890-3898, .nothing #3976-4103, .consumed #4104-4209; R1 hid E2.ko.space-space-return #3758-3763 |

## Repeat

| # | Fact | Evidence |
|---|---|---|
| F37 | A held letter does not repeat in English or Korean; it does in Japanese. Delete, Return, Tab and arrows repeat: first after about 0.41 s, then about every 0.105 s. A repeat is only more text, no new `pressesBegan`. | R1 hid E9.repeat.*; R2 drains E9.pair.return-tab |
| F38 | Only the last key pressed repeats. Another key, even a letter that does not repeat or Shift alone, stops the first one, and it does not start again. | R2 drains E9.pair.return-letter #5299-5357, .return-tab #5358-5420, .return-shift #5480-5536 |
| F39 | One last repeat of the first key can still come inside `pressesBegan` of the second. | R2 drains E9.pair.return-letter #5322-5324 |

## Views and first responder

| # | Fact | Evidence |
|---|---|---|
| F40 | A key held while another view takes over: the OLD view gets `pressesEnded`, even after it left its window. The NEW view got one more `insertText` of that key, a letter that does not normally repeat. | R2 terminal E5.en.held-key #1734-1752 |
| F41 | A swap in `pressesBegan` before `super` loses that key: no view gets its text. | R2 terminal E5.en.in-press #1836-1862 |
| F42 | A swap after `super` delivers the pending text to the OLD view, while it resigns. | R2 terminal E5.en.after-press #1921-1928 |
| F43 | With no first responder presses go to the view controller and give no text. | R2 drains E10.no-responder #5971-5979 |
| F44 | `resignFirstResponder` calls `unmarkText` even when nothing is marked. `reloadInputViews` calls nothing. | R2 terminal E6.en.* |

## Open

- A drain that does not end the composition (`textWillChange` or `selectionWillChange` alone).
- The core's own Korean design: a document of one open syllable, every way to end it, by hardware and by touch.
- Whether the input source survives a view swap or resign/become. The recorded cases chose the source by overriding
  `textInputMode`, which UIKit forgets, so they say nothing about a source the person switched to.
- E8 (switching the source or Caps Lock while composing) with hardware keys; Pinyin and Korean E4, E5, E7.
- Dictation: no scenario triggers it.
