# This Mac as an iPad app — `just mac`

`just mac` provisions this Apple silicon Mac when needed, builds the release
binary for `aarch64-apple-ios` through the 6 GiB guard, signs it for team
AL9567565U, installs it as an iPad app ("Designed for iPad") and launches it.
The bundle identifier is always com.shin1ohno.yebisu. `just mac 10` waits ten
seconds instead of five before checking that the app still runs. It never
registers a device; `just mac-register` is the owner's one-time step for that.

## Owner steps

1. In an interactive login shell on this Mac, unlock the login keychain
   yourself if it is locked; enter the password only in the macOS prompt and
   never send it to an agent.
2. Once per Mac: run `just mac-register`. This is outward-facing: Xcode
   registers this Mac's Provisioning UDID with team AL9567565U (one of the
   team's yearly device slots) and downloads a development profile that lists
   it. It builds nothing. An agent must not run it.
3. Run `just mac`. When this Mac is not registered yet, it stops with status 3
   and names `just mac-register`.
4. `just mac` moves every earlier `/Applications/*.app` wrapper of
   com.shin1ohno.yebisu to the Trash itself, by asking Finder, so you do not
   trash anything by hand. macOS shows two dialogs, both yours to answer:
   - Automation, the first time only: "… wants to control Finder". Allow it
     (System Settings > Privacy & Security > Automation if you declined).
   - Authentication, each time: the root-owned wrapper needs Touch ID or your
     password. This is the only step you do.
   If you cancel the authentication, or Finder fails, `just mac` stops at step
   install with status 3, names the wrapper and installs nothing; run it again.
   Other apps are never listed or touched, and `just mac` never uses `rm` or
   `sudo` on `/Applications`.

## Close the window, then click the Dock icon

Closing the window leaves yebisu running with every connection ended. A click
on the Dock icon, or File > New Window, opens a new window, which connects as a
launch does: it shows the last host and space and dials the other hosts. With
`Return: Tap reconnect` it waits for Reconnect.

| Kept | Lost with the window |
|---|---|
| everything on the terminals' screens, also a half-typed command | text still being composed |
| the host, the space and, on Herdr 2, the tab | text in open sheets and fields, and the sheets themselves |
| saved hosts, settings and zoom | scroll positions and port forwards |

`just ios-reopen` closes and opens the window twice in the Simulator with a mock
host (`scripts/ios/reopen-check.py`). It replays the Mac's events, so the owner
checks the real ones, in about two minutes:

1. Open a host's second tab and type `echo abc` without Return. Click the red
   button, then the Dock icon. The same host and tab return with `echo abc`.
2. Do not click into the window. Press Return, then Ctrl-C, then Cmd-comma:
   Settings opens. Close it, open and close Host > Forward port… in the menu
   bar, then compose and confirm one Japanese word.
3. Close the window and click the Dock icon once more. The terminal returns.

If the window is still white, look in yebisu's log (below) for a second
`window_opened`. Without one, macOS did not ask yebisu for a window.

## Minimise the window

A minimised or hidden window keeps every connection and port forward, and a
connection that breaks meanwhile is dialed again as with the window open. The
return starts over for a host that was given up (`Return: Automatic`), and so
does any return from another app: yebisu dials a lost host again whenever it
becomes the active app.
Notifications arrive as when another app is in front. Only the display is no
longer kept awake. A sleeping Mac still loses its connections.

Host tests replay the events. Only a Mac proves that macOS sends them to an
iPad app and lets it go on working, so the owner checks, in about three minutes:

1. Connect two hosts and set Settings > Notifications to Delivery: System. In a
   Herdr 1 tab, start an agent on a task of about one minute; leave that tab
   open and minimise the window with the yellow button.
2. Leave it minimised until the agent ends: its notification appears.
3. Click the Dock icon: every host is connected at once. Hide yebisu with Cmd-H
   and click the Dock icon again: the same.

If you use a port forward, open its page in Safari during step 2: it loads.

yebisu's log (below) then has `background`, `foreground` and `active` with no
`connecting` or `herdr2_connecting` between or right after them.

## Steps and exit statuses

Every failure ends with `error: just mac failed at step STEP: REASON`.

| Step | Checks |
|---|---|
| options | the bundle identifier is com.shin1ohno.yebisu; team and wait are valid |
| preflight | Apple silicon, this Mac's Provisioning UDID, a trusted Apple Development identity (an untrusted one names the WWDR CA G3 intermediate), the iphoneos SDK |
| register / provision | `scripts/ios/provision.sh` finds or asks Xcode for a profile, for the destination `platform=macOS,arch=arm64,variant=Designed for iPad,id=<UDID>` |
| profile-check | the profile's ProvisionedDevices lists this Mac's UDID (ProvisionsAllDevices does not count) |
| build | `scripts/ios/bundle.sh` builds and signs with that profile |
| bundle-check | Info.plist and the signed application-identifier name com.shin1ohno.yebisu; the embedded profile lists this Mac; the signature verifies |
| install | /Applications/yebisu.app is not another app (checked first); after terminate, each com.shin1ohno.yebisu wrapper goes to the Trash through Finder (`osascript`) and must be gone (status 3 otherwise); then the bundle is wrapped as an .ipa and opened, and must land as /Applications/yebisu.app |
| terminate | before the wrappers are trashed, stops only processes running an installed com.shin1ohno.yebisu bundle's executable |
| launch | opens `/Applications/yebisu.app` by path and finds the process running this build's executable |
| running | after the wait the process still runs, with launchd (pid 1) as its parent |

Status 2 is an invalid option or a refused identifier, 3 an unregistered Mac or
an earlier wrapper that Finder did not move to the Trash (canceled
authentication or a Finder failure),
4 an app that exited within the wait, and 1 any other failure. Once installed,
the summary (app, bundle id, device, state, log) is printed whatever the
outcome.

## Evidence

`target/ios-mac/yebisu/` holds `summary.txt`, `launch.txt` (pid, parent pid,
executable), `running.txt` (the process after the wait), `yebisu.ipa`, and
`yebisu.jsonl`, a copy of the app's own log. The guard's record is
`target/disk.log`. The iPad's evidence stays in `target/ios-device/yebisu/`,
so a Mac run never stands in for an iPad run.

## How it installs and launches

Verified on 2026-11-24 on a Mac17,9 with macOS 26.7.3 and Xcode 27.2:

- Opening the signed `.app` directly fails with "incorrect executable format".
- A zip whose root is `Payload/yebisu.app`, named `.ipa` and opened with
  `open`, installs `/Applications/yebisu.app`; the bundle itself is
  `/Applications/yebisu.app/Wrapper/yebisu.app`.
- Finder resolves the wrapper only as a file made from the path before its
  `tell` block, in a variable that is not a Finder term. Verified on
  2026-11-25 (macOS 26.7.3) with a TestFlight wrapper in place: `delete (POSIX
  file (item 1 of argv))` inside the block fails with -1728 before any dialog,
  and so does a variable named `target`, which inside the block is Finder's
  own property. `just mac` sets `wrapperFile` first; the test fake refuses the
  other forms.
- Opening that wrapper (`open /Applications/yebisu.app`, or `open -b
  com.shin1ohno.yebisu` while it is the only copy) starts it under launchd, from
  a translocated copy whose path ends in `Wrapper/yebisu.app/yebisu`. Its
  parent is pid 1, so it keeps running when the launching terminal closes.
- macOS installs every opened .ipa as new, running or not: with a wrapper
  already there it adds `/Applications/yebisu 2.app` instead of updating it
  (MobileInstallation logs "Install (New)"). Numbered wrappers are not used.
- Xcode's own Designed-for-iPad runs install through its IDEInstallService,
  which holds private Apple entitlements; a hand-made wrapper under `target/`
  is refused by Launch Services (error -10670), so there is no install-free
  path for a script.
- The app's log is `Library/Application Support/yebisu/logs/yebisu.jsonl`
  inside the data container in `~/Library/Containers/` whose metadata names
  com.shin1ohno.yebisu. A healthy start logs startup, window_opened,
  foreground and active.
- mise's `just` shim exports `RUSTUP_TOOLCHAIN` for its global Rust, which
  would override `rust-toolchain.toml`; `mac.sh` clears it so the pinned
  toolchain and its iOS targets apply.

`just mac` covers launch on the Mac only. It is not physical-iPad acceptance,
and it does not check IME or hardware-keyboard behavior on the Mac.
