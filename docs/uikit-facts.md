# UIKit facts (iPadOS 27.2 Simulator, iPad Pro 13-inch M5, Xcode 27.2)

What UIKit does with a custom text view that has a hardware or software keyboard, recorded by
`scripts/ios/uikit-probe`. The input core's model of UIKit (`docs/input-core.md`) has to agree with this.

Every fact names its evidence: a recording in `scripts/ios/uikit-probe/recordings`, a scenario, and after `#` the
`seq` of the lines. `python3 scripts/ios/uikit-probe/report.py FILE --scenario NAME` prints them.

| Short name | File | Run |
|---|---|---|
| R1 hid, R1 touch | `51566022690-hid`, `51566022690-touch` | 51566022690, commit 5b80f93, 171 scenarios |
| R2 hangul, R2 cures, R2 drains, R2 terminal, R2 touch | `51573921730-hid-hangul`, `-hid-cures-ja_cures-pinyin_cures-zhuyin`, `-hid-drains_keys_repeat_commands`, `-hid-terminal_swaps-en`, `-touch-hangul` | 51573921730, commit 6db04c7, 201 scenarios |
| R3 syllable, R3 ko, R3 pinyin, R3 touch, R3 touch-syllable, R3 typekey | `51584888838-hid-syllable_long_soft-drains`, `-hid-changes-ko_places-ko`, `-hid-changes-pinyin_places-pinyin`, `-touch`, `-touch-syllable`, `-typekey` | 51584888838, commit 3554eeb, 205 scenarios |
| R3 sw-ja, R3 sw-ko, R3 sw-pinyin | `51584888838-switched-ja_JP-Romaji`, `-switched-ko_KR`, `-switched-zh_Hans-Pinyin`: the source was chosen by Control-Space, as a person does | the same run |
| R4 hid, R4 touch | `51751921683-hid-stalls_dead-keys_held-places_deletes_soft-zhuyin`, `-touch-deletes` | 51751921683, commit fc469ca, 146 scenarios |
| R5 hid | `51760804119-hid-taps_accents_dead-places` | 51760804119, commit f55812e, 73 scenarios |
| R6 hid | `51780147783-hid-pending`: many keys at once, also typed into a `UITextField` of UIKit's own | 51780147783, commit ad34db2, 66 scenarios |
| R7 hid | `51786036487-hid-kept_returns-1`, `-hid-kept_returns-2`: Return and Escape right behind letters | 51786036487, commit fc4b518, 115 scenarios |
| R8 hid | `51793412897-hid-echoes`: Return and a place change some time after the last letter | 51793412897, commit e982d31, 160 scenarios |
| R9 hid | `53131539192-hid-candidates_signs`: Space and signs for the candidates, arrows, Escape; also in UIKit's own `UITextField` | 53131539192, commit ee0b444, 113 scenarios |
| R10 hid | `53166536824-hid-behind-a-sign`: Pinyin, a key right behind a comma or a Delete that ends the word; also in UIKit's own `UITextField` | 53166536824, commit 2a7c9a7, 32 scenarios |

`hid` means hardware key events sent through CoreSimulator, key-down and key-up separate; `touch` means the software
keyboard. The view keeps its whole text unless a fact says otherwise. **Simulator only**: nothing here is about a
Magic Keyboard, and times are those of a shared CI machine. On that machine some keys stayed down long enough to
repeat; scenarios where that happened are not used as evidence for the text they produced.

The pauses BETWEEN keys that a scenario asks for (`@paced:60`) were not kept up to R8: a pause of 30 ms took some 160 ms
on that machine. The recordings have the real time of every press; facts use those.

"Fast, with keys pending" in R2 and R3 means keys sent back to back while UIKit still held the text of earlier ones.
Keys that come while the main thread SLEEPS are recorded in R4 and R5 only.

Numbers stay: a fact that a later run changed keeps its number and says **Corrected**.

## When the text of a press arrives

| # | Fact | Evidence |
|---|---|---|
| F1 | Text of a plain key does NOT come inside its own `pressesBegan`. It comes in a later run loop turn from a source0: UIKit's `UIKeyboardTaskQueue`, by `performSelector:onMainThread`, not from the main queue. | R1 hid, all scenarios: 1001 presses, 918 with text, 839 outside the press. E1.keys #30-49 |
| F2 | It comes AFTER a `DispatchQueue.main.async` block queued in `pressesBegan`: all 839. 800 of them also after a second main-queue hop AND `perform(afterDelay: 0)`. No fixed number of hops is safe. | R1 hid; E1.keys #33-36 |
| F3 | Delay from the press: median 13 ms, 95% under 79 ms, longest 440 ms (first key after launch). | R1 hid, 918 presses |
| F4 | Text can come after the release and its markers: 8 of 918 presses. XCUITest's `typeKey` releases at once: there 23 of 47 texts came after the release. | R1 hid E2.zhuyin.return, E1.consume-then-ja #642-654; R3 typekey |
| F5 | Synchronous, inside `pressesBegan`: Return and Escape that end a Japanese, Pinyin or Zhuyin composition (64 of 64, 7 of 7); Space in Japanese and Pinyin compositions (11 of 11); arrows, when they do anything; a dead key if no key is pending (else F71). NOT: Space in Zhuyin (6 of 7 later), Delete (never), keys after a dead key. | R1 hid E2.ja.return #1586-1590; E3.dead.fr #13192-13194; E2.zhuyin.space-return #17271 |
| F6 | When keys come faster than their text, the text of an EARLIER key can come inside `pressesBegan` or `pressesEnded` of a later one. Text belongs to the oldest press still without text. | R2 drains E14.ko.key1.async #902-914; R2 hangul E12.ko.nothing.ends-pending #13414-13433 |

## Keys that waited for a sleeping main thread

The main thread slept for 300 or 900 ms (400 in the other languages) inside `pressesBegan`, before or after `super`,
or in a main-queue block, while two or four more keys were made.

| # | Fact | Evidence |
|---|---|---|
| F55 | Presses that waited come back to back. Of 131 neighbouring pairs 122 came in the same run loop turn, from one source, with no run loop activity between them, and nothing that the first one had queued ran in between: not `DispatchQueue.main.async`, `CFRunLoopPerformBlock` (common modes), `perform(afterDelay: 0)` or `performSelector(onMainThread:)`. For the other 9 there was at least one turn, and the blocks did run. Neither order can be relied on. | R4 hid E18.*, E19.*; E18.en.queue.900.abcd #4745-5035 |
| F56 | The press that slept itself, or whose block slept, mostly gets its blocks before the next press: 30 of 39. In 9 it did not. | R4 hid E18.en.before-super.900.ab #1020-1296, E18.en.block.300.ab #2760-3038 |
| F57 | UIKit runs the task of an older key when the NEXT key event goes to `super` (`handleKeyEvent:` > `UIKeyboardTaskQueue addTask:` > `continueExecutionOnMainThread`), else from its own source. In English, Pinyin and Korean a waiting key's text usually came inside the next release or press. In Japanese all four presses of かき came before any text. | R4 hid E18.ko.queue.rksk #6529-6839, E18.ja.after-super.kaki #5036-5405 |
| F58 | Letter, shortcut that opens an empty field, letter, all waiting. Document changed in the shortcut's press and UIKit told from a block: WRONG 9 of 9, the second letter joined the old composition in the new field (か, ni, 가). Drain, change, tell in the shortcut's press: right 9 of 9. The same in the next letter's press before `super`: right 9 of 9. | R4 hid E19.ja.told-by-block.queue #6840-7379, E19.pinyin.told-by-block.queue #14061-14523, E19.ko.told-by-block.queue #20299-20884; E19.ja.shortcut-tells.composing #9864-10479, E19.ja.letter-tells.queue #10480-11021 |
| F59 | The drain has to come while the document still answers for the OLD place. Changed in the shortcut's press and only drained and told in the next letter's press, the first letter's text was marked in the NEW field in 4 of 9. | R4 hid E19.ja.changed-then-letter-tells.composing #13401-14060, E19.pinyin.changed-then-letter-tells.queue #18736-19217 |
| F66 | A touch made during the sleep waits in the same queue: key, touch, key came in the order they were made, in ONE run loop turn, with nothing queued running in between, 12 of 12. A touch that opens an empty field behaves as the shortcut in F58: told from a block WRONG 3 of 3; drain, change, tell in `touchesBegan` right 3 of 3, in the next letter's press right 2 of 2. | R5 hid E20.en.none #6-698, E20.ja.told-by-block #1217-1810, E20.ko.told-by-block #5533-6517; E20.ja.touch-tells #1811-2502, E20.ko.letter-tells #7328-7831 |

## Draining and telling UIKit

`tell` is `inputDelegate.textWillChange` then `textDidChange`; `drain` is a `tell` without a change. *Idle* means that
no key is pending.

| # | Fact | Evidence |
|---|---|---|
| F7 | `textWillChange` delivers the text of every pending key synchronously, before it returns (`selectionWillChange` > `prepareForSelectionChange` > `UIKeyboardTaskQueue waitUntilAllTasksAreFinished`). So does `resignFirstResponder`. | R1 hid E4.ja.clear.text.pressBegan.after.inline #7241 (stack); R1 hid E7 5 of 5 |
| F8 | One drain delivers 1 to 4 pending keys in the order typed, 24 of 24. A key pressed right after it is neither lost nor doubled. | R2 drains E14.*, for example E14.ja.key3.async #499-622 |
| F9 | A `tell` with NO key pending ends the composition: no callback, no commit. It does so even when nothing changed. The document still has its marked text, and the next key's `setMarkedText` REPLACES it: that text is lost unless the app kept it. | R1 hid E4.ja.nothing.text.later #5426-5435; E4.ja.clear.*, E7.ja.place.text.later |
| F10 | **Corrected.** In Korean a `tell` closes the open syllable if the text before the cursor changed, or if a key was pending: a drain between two jamo gave `ㅎㅏㄴ그라` or `하ㄴ그라` for 한그라. An IDLE `tell` with the text unchanged does NOT close it: the next jamo still rewrites the syllable. "Unchanged" is measured against what UIKit's own calls left there, not against the text it read last: where the document is empty after each insertion, so before and after the `tell`, the next call is `insertText` alone, 81 of 81. | closes: R2 drains E14.ko.key1.async #885-976, E14.ko.key2.inline #1254-1383; closes against an empty document: R2 hangul E12.ko.nothingTold.words, .fast; stays open: R3 ko E4.ko.nothing.text.later #6-154, R3 syllable E15.ko.text.idle #10185-10337, E15.ko.text.mid #10338-10489 |
| F11 | NOT told: UIKit goes on and marks the WHOLE old composition again in the new text at the next key. | R1 hid E4.ja.clear.silent.later #5557-5581; E7.ja.place.later #7512-7536 |
| F12 | A single `tell` around the change while a key IS pending does not end the composition: 10 of 10 in Japanese, Pinyin and Zhuyin. The pending text goes to the old document, and then the old word is marked in the NEW one, by a candidate refresh about 0.45 s later or by the next key. Korean is different: there it closes the syllable, 4 of 4. | R2 cures E13.ja.place.text.inline #6-132; R1 hid E7.ja.place.text.pressBegan.after.*; R3 pinyin E4.pinyin.clear.text.pressBegan.after.inline; Korean: R3 ko E7.ko.place.text.pressBegan.after.inline #4539-4687, E4.ko.clear.text.pressBegan.after.inline #2089-2236 |
| F13 | These end it, 6 of 6 each: drain, then change and tell in the same block; the same one main-queue hop later; drain and change, tell one hop later; tell with the change, tell again one hop later; `resignFirstResponder` before the change (this one commits into the old document). | R2 cures E13.*.place.twice, .hop, .hopTell, .again, resignPlace; E13.ja.place.twice.inline #264-395 |
| F14 | Waiting 500 ms before the last `tell` is wrong: the old word was marked in the new document in 3 of 6. | R2 cures E13.ja.place.waitTell.async #1180-1311 |
| F15 | Telling once in `pressesBegan` before `super` works only if nothing is pending: with earlier keys pending the composition survived 5 of 5. Drain first, then change and tell: ended 6 of 6. | R2 cures E13.*.before-super.*; E13.ja.place.text.before-super.key5 #2228-2351 |
| F16 | UIKit repeats `setMarkedText` with unchanged text about 430 ms after a Japanese key (candidate refresh), without any key. | R1 hid, 312 times, stack `generateCandidatesAsynchronously...` |
| F17 | Plain English after a place change goes to the document that is current when the text arrives. | R1 hid E7.en.place.pressBegan.after.* (`p2:bcd`), E7.en.place.text.pressBegan.after.* (`p2:cd`) |
| F45 | A pair `selectionWillChange`, `selectionDidChange` WITHOUT a change drains and does not end a Japanese, Pinyin or Zhuyin composition (idle, between keys, keys pending: 9 of 9). A change with a proper `tell` afterwards still ends it (3 of 3). In Korean it closes the syllable (3 of 3). | R3 syllable E15.ja.selection.idle #13164-13310, E15.pinyin.selection.idle #15482-15621, E15.ko.selection.mid #10937-11082; R4 hid E15.zhuyin.selection.idle #47494-47668, E15.zhuyin.selection.pending #47844-48013 |
| F46 | **Never send half a pair.** `textWillChange` or `selectionWillChange` alone drains and seems harmless, but afterwards even drain, change and tell does not end the composition: the old word moved into the new document, 4 of 4 in Japanese and Pinyin, and in Korean after `textWillChange`. | R3 syllable E15.ja.willText.then-place #14182-14333, E15.pinyin.willText.then-place #16458-16601, E15.ko.willText.then-place #11830-11985, E15.ja.willSelection.then-place #14770-14919 |
| F60 | One view, a key held down in Japanese or Pinyin, a place change: told, its repeats STOP and nothing reaches the new place until another key is pressed (6 of 6: told once, drained first, or handed over). Not told, they go on in the new place (2 of 2). | R4 hid E22.ja.place.text #43356-43450, E22.pinyin.leave #43960-44052; E22.ja.place #43188-43355, E22.pinyin.place #43644-43777 |

## Many keys at once, and Return behind them

Four, six, eight and twelve letters came while the main thread slept 700 ms, in Japanese and Pinyin (R6, E26). UIKit
hands over older letters inside later presses, so at most six were pending when the last press came.

| # | Fact | Evidence |
|---|---|---|
| F72 | ONE `tell` delivers everything that is pending, in order: 1 to 6 letters, 40 of 40. A second `tell` in the same block brings nothing, 16 of 16. Afterwards comes only the candidate refresh in Japanese (`setMarkedText` with the same text, 215 to 459 ms later, 19 of 20); in Pinyin nothing. | R6 hid E26.ja.12.once #7360-7455, E26.ja.8.once-async #5554-5655, E26.pinyin.12.two-async #19235-19382 |
| F73 | A second `tell` right behind one that delivered text does not reliably end the composition. Japanese went on, 8 of 8. Pinyin ended 4 of 8 times: the next Return then says `setMarkedText("")`, and the text is lost unless the app kept it. After one `tell` the composition went on 24 of 24 times. | R6 hid E26.ja.*.two*; E26.pinyin.8.two #16462, E26.pinyin.12.two-async #19519; went on: E26.pinyin.12.two #18697 |
| F74 | **UIKit itself loses text when Return comes while Japanese letters are pending.** Inside Return's press it delivers the letters, then marks a converted text it had shown BEFORE them and commits that: k-a-k-i-k-u-k-e and Return gave 書き instead of 書きくけ. The same in UIKit's own `UITextField` when each press costs 60 ms. When all letters had arrived before Return, nothing was lost. | R6 hid custom view E26.ja.idle.none #11667-11673, E26.ja.busy.none #11057-11063; UIKit's field E26.ja.busy.native #11542-11547; right: E26.ja.idle.native #12131-12135 |
| F75 | Return behind pending Pinyin letters does not commit. It marks the plain letters (`womendou`), and 50 ms later the composition is back (`wo men dou`); the next letter joins it, the next Return commits. The same in UIKit's own field, 2 of 2 each. | R6 hid E26.pinyin.idle.none #21919-21951, E26.pinyin.busy.native #21805-21811 |

## What to do with a Return behind pending letters

R7: `kakikuke` or `nihao` and Return without a pause, then a second word. *Kept* (E28) means that the view did not give
Return to UIKit: it told UIKit once, committed the marked text by itself and told UIKit again. In E27 the view told UIKit
first and then gave it the Return. Not counted: E28.ja.stalled.later.1 (the keyboard still typed Latin),
E28.ja.stalled.later.2 (the app stopped answering, reason unknown), and the text after the Escape in
E28.ja.stalled.escape.1 and its twin in UIKit's own field (keys repeated).

| # | Fact | Evidence |
|---|---|---|
| F76 | Kept Return: the first `tell` brought every pending letter, up to 8, and all of the word was committed: Japanese 16 of 16, Pinyin 18 of 18 Returns with letters pending. A word typed right behind it started a new composition of its own. | R7 hid E28.ja.stalled.at-once.1 #1099-1107, E28.ja.busy.at-once.1 #17950-17990, E28.pinyin.busy.at-once.2 #41007-41053 |
| F77 | What Pinyin has marked holds U+2006 between syllables (`ni hao`). UIKit takes them out in its own Return (`nihao`); a view that commits the marked text by itself has to do that. | R7 hid E28.pinyin.idle.later.1 #27489; UIKit's Return: E27.pinyin.idle.drain.1 #60354-60358 |
| F78 | The candidate refresh of a word (F72) can come AFTER its commit and mark the word a second time. Kept Return: 1 of 36 in Japanese, inside the second `tell`, with no letter pending. UIKit's own field, with UIKit's own Return: 3 of 22, 83 to 122 ms after the press. Custom view with Return given to UIKit: 0 of 46. Pinyin: none. | R7 hid E28.ja.busy.at-once.2 #21743-21747; UIKit's field E27.ja.idle.native.1 #52216-52220, E28.ja.idle.escape-native.2 #7689-7693 |
| F79 | ONE `tell` in Return's press BEFORE `super` cures F74 and F75: UIKit's Return then commits everything, Pinyin without U+2006, and the next letter starts a new composition. Japanese 8 of 8, Pinyin 8 of 8, half of them told by `selectionWillChange`/`selectionDidChange`. Without it, with letters pending: Japanese lost text 2 of 2, Pinyin did not commit 4 of 4. **Only with a key pending**: with none, the `tell` ends the composition (F9), and the Return marks the word again instead of committing it, 18 of 18; the next letter joins it. | R8 hid E29.ja.280.given.1 #2792; R7 hid E27.ja.stalled.drain.1 #43683-43694, E27.pinyin.idle.drain.1 #60351-60359; without: E27.ja.stalled.none.1 #42705-42713 |
| F80 | TWO `tell`s before that `super` break the Return. Japanese does not commit, 4 of 4: the next letter joins the word. Pinyin says `setMarkedText("")`, 4 of 4; the composition came back 3 times, once the text was gone. | R7 hid E27.ja.idle.two.1 #49880-50022, E27.pinyin.stalled.two.1 #57393-57403, came back: E27.pinyin.idle.two.1 #61305-61347 |
| F81 | UIKit's own field loses the last letter also when nobody types fast. Letters came 170 to 400 ms apart, Return 244 and 251 ms after the last one, whose text had not arrived yet: 柿久k instead of 書きくけ, 2 of 2. With Return 365 ms after it, all was there, 1 of 1. Back to back it kept only k or か, 4 of 4. **Corrected**: this said 60 and 40 ms from key to key, which was what the scenario asked for. | R7 hid E27.ja.paced-60.native #54458-54462, E27.ja.paced-40.native #55584-55588, E27.ja.stalled.native.1 #46443-46453 |
| F82 | Escape in Japanese, letters pending or not: UIKit delivers them, then marks the word unconverted (かきくけ). The composition stays open and the next letters join it, nothing is lost. 16 of 16, UIKit's own field included. | R7 hid E28.ja.idle.escape.1 #3818-3823, E28.ja.busy.escape-native.1 #19829-19837 |
| F83 | Escape in Pinyin behind pending letters does nothing: the letters arrive and the composition goes on, 12 of 12. With no letter pending it cleared the word 2 of 4 times, cleared it and brought it back 38 ms later once, and did nothing once. | R7 hid E28.pinyin.idle.escape.1 #29092-29097, E28.pinyin.paced-60.escape.1 #34070-34073, came back: E28.pinyin.paced-60.escape-native.1 #34768-34772, nothing: E28.pinyin.paced-60.escape.2 #37021 |
| F84 | The word comes back after its commit (F78) when Return comes just before the candidate refresh, which is due some 440 ms after the last letter. Kept Return, refresh not seen yet: 457 to 517 ms after the letter 5 of 6, under 450 ms 0 of 32. UIKit's own field: 386 to 483 ms 10 of 10, earlier 0 of 7. Custom view with Return given to UIKit: 0 of 15 between 350 and 500 ms. | R7 and R8 hid; R8 hid E29.ja.120.kept.takes.1 #267, E29.ja.360.kept.drops.2 #10386; UIKit's field E29.ja.440.native.1 #5422 |
| F85 | A place change with a `tell` before it and a `tell` around it: the word never came back in the new text, and the next word was clean. 72 of 72, Japanese and Pinyin, with letters pending or 54 to 500 ms after the last one. No Japanese change came in the last 30 ms before the refresh was due, which is where a Return brought it back. | R8 hid E30.ja.360.takes.1 #14327, E30.ja.pending.takes.1 #18826, E30.pinyin.200.takes.1 #20285 |
| F86 | **UIKit loses a Space that comes in Pinyin while letters are on their way**: no candidate is chosen, the letters stay marked, and Return then commits them (`nihao`). Custom view 1 of 1, UIKit's own field 2 of 2. Once in 8 it did so with no letter pending, 120 ms after the last one (custom view). | R9 hid E34.pinyin.space.stalled.view.2 #3199-3365, E34.pinyin.space.120.view.1 #516-681; UIKit's field E34.pinyin.space.stalled.native.1 #6378-6439 |
| F87 | A Space that changes nothing in Japanese or Zhuyin marks the SAME text three times, in one run loop turn or two, before the next key acts. The same in UIKit's own field. 28 of 28 Spaces that changed nothing at first, letters pending or not. Otherwise a Space marks the next candidate, once. New candidates (F16) come once. | R9 hid E34.ja.space.stalled.view.1 #1783-1972, E34.zhuyin.space.0.native.1 #6738-6802 |
| F88 | Arrows in a converted Japanese word choose a part of it. The first Return behind them only ends that; the second commits. In Zhuyin Return behind Space does not commit either: the next letter joins the word. The same in UIKit's own field. Escape gives the unconverted word back also when nothing is pending. | R9 hid E34.ja.arrows.view.1 #2728-2963, E34.ja.escape.native.1 #7521-7611; UIKit's field E34.ja.arrows.native.1 #7430-7520 |
| F89 | A comma with Delete right behind it. In Pinyin the comma marks the converted word, unmarks it and inserts `，`; then `deleteBackward`, which finds nothing where the document hands all over. In Japanese and Zhuyin the comma joins the marked text and the Delete takes it out of it. Custom view: Japanese and Zhuyin 20 of 20, Pinyin 9 of 10; once Pinyin marked `nihao，` as well. UIKit's own field ends with the same text, 15 of 15. | R9 hid E33.pinyin.stalled.terminal.1 #8902-9071 |
| F90 | **UIKit drops a Space or an arrow right behind a comma in Pinyin**, with the letters and the comma on their way: nothing is heard of the Space (8 of 8), and no arrow moved the caret (8 of 8). The same in UIKit's own field: what is typed next stands behind the comma; once the arrow changed the word there instead. Tab is not dropped: a custom view gets it as `insertText("\t")` behind the sign, 4 of 4. | R10 hid E35.pinyin.comma.space.idle.terminal.1 #622-790, E35.pinyin.comma.left.stalled.terminal.2 #1400-1568, E35.pinyin.comma.tab.idle.terminal.1 #960-1130; UIKit's field E35.pinyin.comma.space.idle.native.1 #2671-2728, E35.pinyin.comma.left.idle.native.1 #2729-2786 |
| F91 | A Space right behind a Delete that empties a Pinyin word is never a space. After a stall it is dropped (4 of 4); without one UIKit mostly chooses a candidate of the letter that was just deleted, `你` (3 of 4), also in its own field. | R10 hid E35.pinyin.delete.space.stalled.terminal.1 #525-621; UIKit's field E35.pinyin.delete.space.idle.native.1 #2851-2890 |

## How compositions end

| # | Fact | Evidence |
|---|---|---|
| F18 | Japanese, Return: `setMarkedText` (same text), `unmarkText`, `setMarkedText("")`, all inside the press. Never `insertText`, never `"\n"`. The next Return gives `insertText("\n")`. | R1 hid E2.ja.return #1585-1608 |
| F19 | Every commit by Return, Space, a tapped candidate, the next letter or punctuation is `setMarkedText(final)`, `unmarkText`, and then at most NEW text. The committed text is never inserted again. Pinyin Return commits the letters. | R1 hid E2.pinyin.punctuation #16571, E2.pinyin.return #15303; R1 touch E2.ja.next-word #139, E2.ja.pick #1436, E2.pinyin.pick #1466 |
| F20 | Escape: Japanese and Pinyin clear the text (`setMarkedText("")`; a converted Japanese word needs two). ZHUYIN COMMITS it, by `insertText`. | R1 hid E2.ja.escape #2109-2126; E2.zhuyin.escape #17713-17717 |
| F21 | **Corrected.** A held vowel in Japanese commits its FRONT by itself from 11 characters on: `insertText(front)` while the marked range is still there (it replaces the marked text), then `setMarkedText(rest)` in the SAME turn, 6 to 9 ms later. 4 of 4. A real sentence of 36 keys did not do this: all of it stayed marked until Return. | R1 hid E9.repeat.ja-letter #1173-1177; R2 drains E9.pair.ja-letters #5571-5575; R3 syllable E2.ja.long #9106-9773 |
| F22 | Command-V in a Japanese or Pinyin composition commits it inside the press, then calls `paste:`, also inside that press. A `UIKeyCommand` action runs inside the press as well. | R1 hid E2.ja.commands #3234-3246; R2 drains E10.paste #5849-5851, E10.key-command #5908-5910 |
| F47 | Control-Space in a composition: nothing happens at the press. At the RELEASE of Control, inside its `pressesEnded`, Japanese commits as with Return and Pinyin commits its raw letters; then `currentInputModeDidChange` comes. In Korean the syllable is closed without any callback. The globe key of the software keyboard commits the same way, in a turn of its own. | R3 sw-ja E8.ja.control-space #1863-1890; R3 sw-pinyin E8.pinyin.control-space #1668-1850; R3 sw-ko E8.ko.typed-then-switch #2100-2187; R3 touch E8.ja.next-keyboard #417-443 |
| F48 | Caps Lock does not switch the source here and leaves the composition or syllable open; a letter typed with it joins the composition. | R3 sw-ja E8.ja.caps #1959-2135 |

## Korean

| # | Fact | Evidence |
|---|---|---|
| F23 | Korean never marks text. It inserts, then rewrites what it inserted: `setSelectedTextRange` over the open syllable, `deleteBackward`, `insertText`. If the document shows a character before the syllable, whatever it is, UIKit selects that too and then inserts it again in a call of its own (`Z`, then `라`). It ALWAYS does: of 490 rewrites with two or more characters before the caret, in every Korean scenario of all runs, 490 selected two. A Delete that takes the last letter of a syllable selects one, and the next Delete goes on with the syllable before it. | R1 hid E2.ko.return #3428-3525, E2.ko.delete; R3 ko E4.ko.replace.text.later #1166-1169; R4 hid E23.ko.all.slow |
| F24 | It needs NO text in the document. Against one that answers "empty" after every insert, UIKit leaves out the selection and rewrites one syllable by `deleteBackward`, `insertText`. All of 한글 안녕하세요 값이 갑시 닭 달기 were right, typed slowly, fast, and by touch. | R2 hangul E12.ko.nothing.words #219-899, .fast; R2 touch E12.ko.nothing.words #6-171 |
| F25 | A document that keeps the last 1, 2 or 3 characters and drops older ones without telling works as well (6 of 6 hardware, 2 of 2 touch). | R2 hangul E12.ko.tail.*; E12.ko.tail.1.words #1596-2278 |
| F26 | Telling after each insert, or whenever a character is dropped, breaks the syllables apart. | R2 hangul E12.ko.nothingTold.words #900-1595, E12.ko.tailTold.* |
| F27 | Space and Return close a syllable. Escape, arrows and Command keys do NOT: the next jamo still rewrites it. | R2 hangul E12.ko.nothing.escape #12240-12385, .command #12531-12689 |
| F28 | If the view keeps such a key, drains, hands the text over, tells and only then acts, the next jamo starts a new syllable. Right for Return, Escape and left arrow, also with four keys pending. | R2 hangul E12.ko.*.ends-*; E12.ko.nothing.ends-pending #13389-13523 |
| F49 | A document that keeps only the open syllable, drops what is older without telling, and ends a syllable by drain, hand over, tell: right for 한글 안녕하세요 값이 닭 with Space, Return and Escape (each slowly, and fast with keys pending), left arrow (slowly), Command-K (fast), and by touch with Space and Return. Left arrow fast and Command-K slowly were not recorded: the machine stalled. | R3 syllable E16.ko.*; E16.ko.escape.fast #3572-4108, E16.ko.command.fast #4688-5280; R3 touch-syllable E16.ko.* |
| F50 | Delete inside a syllable is `setSelectedTextRange`, `deleteBackward`, `insertText(what is left)`; with nothing left, no `insertText`. **It can reach the syllable BEFORE the open one:** 세요 less ㅛ is 셍. With one syllable in the document that is a second `deleteBackward` on the now EMPTY document and then `insertText("셍")`, 2 of 2. That second call has to delete a character on the host. | R3 syllable E16.ko.delete.fast #2750-2753; R3 touch-syllable E16.ko.delete #339-342 |
| F61 | Delete until nothing is left of 안녕하세요: a document that always answers EMPTY gives the same steps as one that keeps everything, jamo by jamo (셍 세 핫 하 ㅎ, 녀 ㄴ, 아 ㅇ). With one syllable kept the first 7 are the same; from the 8th on UIKit deletes whole syllables. The text stays consistent. One recording of each. | R4 hid E23.ko.all.slow #44053-44644, E23.ko.nothing.slow #45215-45789, E23.ko.syllable.slow #44645-45214 |
| F51 | No callback commits an open syllable when its place is left. Drain, change, tell without handing it over left it in the old document, 8 of 8. Drain, hand over, change, tell was right, 8 of 8, also with keys pending. | R3 syllable E16.ko.place.twice.slow #6591-7163; E16.ko.leave.slow #5281-5856, E16.ko.leave.pending #5857-6409 |
| F52 | From a field that keeps its text into an empty terminal: told once, idle or with a key pending, the first call for the next jamo is `insertText` of that jamo. NOT told, it is `deleteBackward` on the empty document, and then the old syllable is written again. | R3 syllable E17.ko.terminal.text.idle #7893-8092, E17.ko.terminal.text.pending #8093-8292, E17.ko.terminal.silent.idle #8695-8895; R3 touch-syllable E17.ko.terminal.text #395-442 |

## Keys from the press alone

| # | Fact | Evidence |
|---|---|---|
| F29 | A press not passed to `super` gives no text callback, alone or in a burst; the next key that is passed on works. After a switch to Japanese the next composition in the same view is right. | R1 hid E1.consume, E1.consume-burst; R3 sw-ja E1.consume-then-ja #2136-2394 |
| F30 | In English, French and US International `insertText` equals `UIKey.characters`: 257 of 258 plain presses; in the other one the text of two keys came together. | R1 hid |
| F31 | A dead key is recognisable: `characters` is empty, `charactersIgnoringModifiers` is not. Seen for US Option-e n u `` ` ``; French ^; US International ' ` ~ " ^. | R1 hid E3.dead.* |
| F32 | With a dead key already open, the next dead key has `characters` = the first accent. Marked text exists then. | R1 hid E3.dead.fr #13318 |
| F33 | The key after a dead key carries the result (`é`, `´x`); with Return UIKit inserts ONE string ending in `\r`, not `\n`. | R1 hid E3.dead.en-option #13116-13122 |
| F34 | Escape after a dead key gives no callback: the accent stays marked and the next key replaces it. | R1 hid E3.dead.en-option #13156-13175 |
| F62 | A dead key and then a key that is no letter, passed to `super`: the next letter is plain, 20 of 20, so that key uses the dead key up. Escape, arrows, F1 and Control-C give NO callback, an arrow does not move the cursor, the accent stays marked and the next letter replaces it: the accent is lost. Return and Tab insert accent and key as one string (`"^\r"`, `"^\t"`). Delete selects the accent and deletes it. | R4 hid E21.fr.escape.super #36135-36232, E21.intl.left.super #38020-38116, E21.fr.return.super #36420-36515, E21.fr.delete.super #36617-36715; R5 hid E21.fr.right.super #15645-15742, E21.fr.down.super #15743-15839 |
| F63 | The same keys NOT passed to `super`, the view takes the accent as its own text, then drain, change, tell: accent and key both arrive and the next letter is plain, 20 of 20. | R4 hid E21.*.kept; E21.fr.escape.kept #36926-37023, E21.intl.return.kept #39403-39500 |
| F64 | If the view answers `markedTextRange` nil while UIKit marked an accent, the next letter is `insertText("ê")` with no selection or deletion before it: the accent doubles (`^ê`, `^^x`). Escape gives no callback and the accent stays as plain text. An arrow then does move the cursor. | R4 hid E21.fr.unmarked.e-c #39909-40151, E21.fr.unmarked.escape-e-c #40394-40664, E21.fr.unmarked.left-e-c #40994-41288 |
| F65 | A dead key lives in the key translation, not in the text state: with no key in between, `tell` or drain, change, tell does not end it, and the next letter still is `ê`, 6 of 6. | R4 hid E21.fr.unmark.twice.e #42768-42851, E21.intl.clear.twice.e #43104-43187 |
| F67 | The key after a dead key carries the result in `characters` whatever UIKit has done: all 18 letters that waited for a sleeping main thread did, 2 of them before UIKit had marked the accent. The dead key need not go to UIKit at all: kept by the view, the next letter still has `ê`, and passed on it gives `insertText("ê")` (3 layouts). XCUITest's `typeKey` does NOT do this, its letters stay plain. | R5 hid E25.fr.stall.super #10577-10706, E25.intl.stall.block #11994-12122, E25.intl.dead-kept #11740-11817; R3 typekey E1.typekey-dead |
| F68 | **The core's way works** on French, US International and US Option-e: dead key to `super`, accent kept outside the document with `markedTextRange` nil, the next key kept and typed from its `characters`. UIKit calls nothing by itself for the kept key. Told once from a block, or drained and told in the press, the letter after it is plain in `characters` and in `insertText`. Right slowly, 123 to 449 ms apart, and back to back during a sleep. | R5 hid E25.fr.letter.block #9025-9157, E25.en.letter.now #12548-12713, E25.intl.paced.block #10974-11101, E25.intl.stall.block #11994-12122 |
| F69 | Dead key twice: the second press has `characters` = the accent and the dead key stays OPEN, the third press is `ê`. Kept or passed on, the text is `^ê`. Passed on, UIKit inserts the first accent and marks the second, both later than the press. Dead key, Space: `characters` = the accent, the next letter is plain. | R5 hid E25.fr.twice.block #9681-9777, E25.fr.twice.super #9778-9876, E25.en.space.block #13458-13570 |
| F70 | A dead key survives a touch, a place change and `resignFirstResponder` with `becomeFirstResponder`: the first letter in the new place is `ê` (6 of 6 after a place change, 3 of 3 with the accent held outside, 2 of 2 after resigning in US English). It ends with any next key, also a Command key the view keeps (4 of 4), and with a change of the input source (4 of 4). That Command key's `characters` are `^j`: match shortcuts by `charactersIgnoringModifiers`. | R5 hid E24.fr.tap #14625-14711, E24.fr.leave #14540-14624, E25.fr.tap.block #9974-10062, E25.en.resign.super #13868-13970; E24.fr.shortcut #14712-14828, E24.intl.shortcut-stalled #15424-15556 |
| F71 | The mark of a dead key is synchronous only if no earlier key is pending. Otherwise `setMarkedText` came inside a LATER key event, twice after the next letter's `pressesBegan` had begun. A dead key has to be recognised from the press (F31), not from the mark. | R5 hid E25.fr.stall.super #10606-10608 |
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
| F40 | A key held while another view takes over: the OLD view gets `pressesEnded`, even after it left its window. The NEW view gets the key's repeats as text until the release: in Japanese and Pinyin all of them, in English one letter although letters do not repeat, in Korean none. | R2 terminal E5.en.held-key #1734-1752; R3 sw-ja E5.ja.held-key #721-796; R3 sw-pinyin E5.pinyin.held-key #727-735; R3 sw-ko E5.ko.held-key #643-815 |
| F41 | A swap in `pressesBegan` before `super` loses that key: no view gets its text. | R2 terminal E5.en.in-press #1836-1862 |
| F42 | A swap after `super` delivers the pending text to the OLD view, while it resigns. | R2 terminal E5.en.after-press #1921-1928 |
| F43 | With no first responder presses go to the view controller and give no text. | R2 drains E10.no-responder #5971-5979 |
| F44 | `resignFirstResponder` calls `unmarkText` even when nothing is marked. `reloadInputViews` calls nothing, and a composition goes on across it. | R2 terminal E6.en.*; R3 sw-ja E6.ja.reload #1624-1769 |
| F53 | The input source a person chose survives a new view (four orders of swapping) and resign/become (three ways): 21 of 21 in Japanese, Korean and Pinyin. The open composition is committed in the OLD view, inside its `resignFirstResponder` (`setMarkedText`, `unmarkText`; in Korean only `unmarkText`), and the next key starts a new one. | R3 sw-ja E5.*, E6.*; E5.ja.swap.resign #154-307, E6.ja.resign-become #1157-1307; R3 sw-ko, R3 sw-pinyin the same |
| F54 | `textInputMode.primaryLanguage` was there at every press: 4,051 of 4,051 in runs 2 and 3. The view's own answer equals the application's, also while the view is not first responder; a view without a window answers nil. | R2, R3, all scenarios |

## Open

- Dead keys on other layouts than the three here, and chords of two dead keys.
- What a Korean field needs when Escape or a Command key leaves its text unchanged (F10: the syllable stays open).
- Dictation: no scenario triggers it.
- Everything a real iPad and a Magic Keyboard do differently.
