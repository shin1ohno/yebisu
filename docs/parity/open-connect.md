# Open items of lane connect

25 of the lane's 102 items are open (2026-12-25). They are grouped by who must act first; where a second party is needed,
the row says so. The full reason is in `open` of each record in `issues.json` or `reviews.json`. "Review" is an App Store
review id.

## The owner decides (11)

| Item | Question | After a yes |
|---|---|---|
| #1505 | May yebisu run Herdr's installer (`https://herdr.dev/core/`) on a host after a tap? Today Add host only shows the command. | A day or less here |
| #1705 | May yebisu save a host file to the iPad, and where does the action stand? | herdr-uikit: a share sheet for a file |
| #62 | May yebisu write files on the host (edit in Changes), and what happens when an agent changed the file meanwhile? | Work here |
| #153 | Does Q1 of `docs/ssh-options.md` allow a fixed `wsl.exe -d <distro>` command, with the distro taken from the host's own list? | herdr-gpui: the sign-in check takes the distro |
| Review 13408590621 | May a saved sudo password be sent although yebisu cannot tell a real prompt from an imitation? Recommended: no, until herdr-core reports that a terminal does not echo. | herdr-core and the pinned client |
| Review 13033855070 | With Face ID in front of the key: what may a reconnect in the background do while locked? | herdr-uikit or yebisu-native: LocalAuthentication; herdr-gpui: a gate in the signer |
| Review 13597859198 | May a host use this iPad's key through agent forwarding? Root on that host could then sign in elsewhere while connected. `-J` covers most uses today. | herdr-gpui |
| Review 1350604254 | May a key file be imported? Its private half would be outside the Secure Enclave. | herdr-gpui: other key types |
| #1722 | May a P-384 or RSA key live in the Keychain, outside the Secure Enclave? | herdr-gpui: other key types; ML-DSA needs a newer russh |
| #1760 | Is a Go dependency (tsnet) and a second tailnet device for each iPad acceptable? | More than a day; herdr-gpui: a dial over a given stream |
| #291 | May a File Provider extension share the device key and the pins with the app? | More than a day; a second app target |

## A change in the pinned herdr-uikit (7)

Two calls close most of these; what follows them is built and tested here through paste.

| Change | Items |
|---|---|
| `UIDropInteraction` on the window view: copy each item into the app container (`NSItemProvider loadFileRepresentation`), then send `FileDropEvent` with the paths | #389, #326, #222 |
| `prompt_for_paths` presents a `UIDocumentPickerViewController` and answers with copies in the chosen order, or `None` | #629, reviews 9918424168, 11353167347, 7760522417 |

Dragging a row of a host file (#222, #326) also needs a list of host files. The way from the host to the iPad (reviews
9918424168, 7760522417) waits for #1705. Live Activities (review 11353167347) and FTP (review 7760522417) are further
wishes for the owner.

## A change in the pinned herdr-gpui (4)

| Item | Change |
|---|---|
| #1277 | `sheprd-core-client`: `Method::MachineList` and `Core::machines()`; then panes of a machine that is away become read-only here |
| #440 | `sheprd-client`, `ssh/in_process.rs`: try the probe and the bridge again through PowerShell when `/bin/sh` cannot run |
| #2138 | `herdr-ssh`, `target.rs`: `validate_user` takes UTF-8 names, still without spaces, control characters, `@`, `:` or a leading `-` |
| Review 1479864748 | `herdr-ssh`, `config.rs` and `classify.rs`: NIST ECDH, AES-GCM-128 and AES-CTR with ETM MACs (no SHA-1, no CBC), and an own failure for "no common algorithm" |

## A Mac or a real iPad (3)

| Item | What must run |
|---|---|
| #2107 | `testIssue2107TerminalDrawsAfterEachReturn` in the Simulator |
| Review 946992656 | `ci-smoke.py --oldest` in a hosted macOS run; the image may lack the iOS 26.0 runtime |
| #1768 | Rows CF4 and CF5 of `docs/device-check.md` on an iPad; the unit test belongs in herdr-uikit |
