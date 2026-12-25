# The phone app

Questions of the agents on the owner's hosts, on the iPhone, the iPad and the Apple Watch.
The decisions are in [docs/bell.md](../docs/bell.md), the bytes and rules in
[docs/bell-contract.md](../docs/bell-contract.md).

```sh
cd phone && xcodegen        # writes YebisuPhone.xcodeproj, Info.plists and entitlements
swift test --package-path BellKit                    # on a Mac or on Linux
python3 -I tools/app-icons.py --check                # icons still match assets/app-icon
```

## What is where

| Folder | In which target | Content |
|---|---|---|
| `BellKit` | all | every decision and every format, tested without a simulator |
| `Shared/Keys` | all, the watch too | App Group, Keychain, keys, signer |
| `Shared/Hub` | app, notifications, widgets | pinned transport, what an extension needs of the hub |
| `Shared/Intents` | app, widgets | the button of the Live Activity |
| `Shared/Answering` | app | `Bell` (the one session), `AnswerService`, `NoticeBoard`, `Ground` |
| `App` | app | `AppDelegate`, `AppState`, screens |
| `Notifications` | its own | opens a push, shows the question, then sends receipts |
| `Widgets` | its own | the Live Activity, and the number of waiting questions |
| `Watch` | its own | the watch app; `WatchDesk` in BellKit decides for it |
| `UITests` | its own | |
| `App/Screens` | app | the pages; what they allow is decided in `BellKit/Pages` |
| `Notifications`, `Widgets`, `Watch`, `UITests` | their own | |

A target's texts are in its `Strings.swift`; permission questions are in `project.yml`.

## Rules that are easy to break

- An answer leaves through `AnswerService`, from wherever it was pressed. Nothing else signs.
- After a lost reply only the hub can say that an answer did not arrive. `AnswerDesk` keeps the
  envelope, sends nothing new for the question until a later state lists it, and never lets a try
  that got nowhere take "may have arrived" back.
- Every token of Apple goes through `TokenPost`. iOS starts the closed app for a token and stops it
  right after, so whatever waits for a window comes too late.
- Keys for a terminal go through `TermTyping`. They are no answer, so it refuses whenever it is
  not sure that the person sees the present screen, and it never repeats a request.
- `Bell.shared` works without a window. Code that a press on a notice reaches must not touch
  `AppState`: it is made when a window appears.
- One process writes the inbox: the app, through `HubSession`. The extension adds a push with
  `QuestionStore.add`, readers use `QuestionStore.current(keys:)`.
- The Live Activity shows a button that picks or allows only beside the whole text of its
  question: nobody can scroll there. `FleetSubject` measures that. Each button carries since when
  its question is there (`ActivitySight`), and a press within the first second is not sent.
- The watch app sends with `sendMessageData` and nothing else. The other ways of
  WatchConnectivity deliver later, and an answer must not. After a lost reply only the same
  envelope may go out again.
- The watch app opens a question without a tap when no other waits (`WatchOpening`). Its buttons
  therefore take presses only after a second, and none that answers is the target of a double tap.
- No `WKNotificationScene`: with one, watchOS was seen to lose the text of a reply.
- A device vouches for a new one with `HubClient.endorse`. The format, the two calls and the digits
  that the person compares are in `BellKit/Pairing/Endorsement.swift` and nowhere else.
- A button that answers holds the card it was drawn for, never "the current one", and takes
  presses only after that card has been on the screen for half a second (`QuestionScreen`).
- Text of an agent is drawn with `Text(verbatim:)`: it is never markup. The page of a question
  shows all of it, in the lines of `ShownText`.
- A new file API or `UserDefaults` in a target needs a line in that target's
  `PrivacyInfo.xcprivacy`.

## To check on a real device

No test here proves these. Write down the device, its iOS version and what happened.

- [ ] The app was swiped away and no activity runs. A question starts the Live Activity, and it
      follows the next question without the app being opened.
- [ ] An activity of this morning still runs when a push starts a new one: the new one stays.
- [ ] On the watch, dictate a reply without sending it and tap the notice of another question: its
      page is empty.
- [ ] A question is allowed from the Live Activity in airplane mode, and then denied there: a notice
      says that nothing arrived.

## Launch arguments (debug builds)

`-sample SCENE` shows fixed data and never uses a network; the scenes are the cases of
`SampleScene`. The hub behind it is `SampleHub`, which speaks the real API, so everything above
the transport runs as it does for the owner. The watch app knows the same scenes.
`-pairLink URL` pairs at once.
`-pushToken BASE64` stands in for Apple's token, so a test's own push service gets the pushes.

## UI tests

`UITests` run the pages against the scenes, on an iPhone and an iPad, and keep a named
screenshot of each (`iphone-list`, `ipad-detail-approval`, ...) in the result bundle:

```sh
xcodebuild test -project YebisuPhone.xcodeproj -scheme YebisuPhone \
  -destination 'platform=iOS Simulator,name=NAME' -resultBundlePath out.xcresult
xcrun xcresulttool export attachments --path out.xcresult --output-path screenshots
```

They say nothing about Face ID, a real input method or the camera.

`HostTests` is the one that needs a host. It is skipped unless `scripts/bell/phone_e2e.py` leads it:

```sh
cargo build -p yebisu-bell
python3 scripts/bell/phone_e2e.py --bell target/debug/yebisu-bell --work DIR            # a Mac
python3 scripts/bell/phone_e2e.py --bell target/debug/yebisu-bell --work DIR --pretend  # anywhere
```

The app in the Simulator pairs with the real program, and answers real `yebisu-bell hook claude`
processes there. What the hooks print and the host record decide, never the page. An order that the
script gives has the same name in `HostTests.swift` and in `scripts/bell/phone_lab/pretend.py`, the
pretended app of `--pretend`. This build is signed for the Simulator (`SIGNED` in the script):
without a signature an app has no Keychain, and pairing fails.
