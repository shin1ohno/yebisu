# Third-party code in the browser build

`build.py` compiles patched copies of the packages below. Only the patches are
in this repository; the packages come from their own sources at the pinned
version (`parts.py`), and the copies stay under `$YEBISU_UX_WORK`. The browser
build is a lab tool. No shipped version of yebisu contains any of this.

| Patch | Package | Licence | What it changes |
|---|---|---|---|
| `patches/std.patch` | the Rust standard library of toolchain 1.99.1, `library/std` (https://github.com/rust-lang/rust, revision 58cf8f9c35b355199727627d07ae34a4e2846d67), Copyright (c) The Rust Project Contributors | MIT or Apache-2.0; used under Apache-2.0 | threads that take turns on one browser thread, locks and clocks for them, files in memory. `sys/thread/green.rs` is new |
| `patches/gpui-pre.patch` | gpui-pre, Zed's `gpui` with the changes of https://github.com/shin1ohno/gpui-pre (revision fb53487295ce2034d42db1c8c4c52062c7d9d176), Copyright Zed Industries, Inc. | Apache-2.0 | a page can ask which control a touch reaches |
| `patches/gpui-web.patch` | gpui-pre-web 0.3.12, Zed's `gpui_web` (https://github.com/zed-industries/zed, revision d2a4fb6ded7c470be25d1541281da3882495b65b), Copyright Zed Industries, Inc. | Apache-2.0 | wakes without shared memory; Inter as the system font |
| `patches/alacritty_terminal.patch` | alacritty_terminal 0.26.0 (https://github.com/alacritty/alacritty, revision 94e7c8874e526b1e67b349d9ba30ddf81669119e) | Apache-2.0 | leaves out the pty and its event loop |
| `patches/herdr-gpui.patch` | herdr-gpui (https://github.com/shin1ohno/herdr-gpui, revision 23a1c60596547623b9cd06d712ae5790bb50fd8a), adapted from Sheprd, Copyright 2026 Fabien Penso | Apache-2.0 | an in-memory stream for a socket; every SSH dial fails |

`shims/unixstream` and `shims/web-time` are written for this build and take
the place of `std::os::unix::net::UnixStream` and of the crate `web-time`.

The programs that run on the build machine only, and are not on the page:
wasm-bindgen 0.2.128 (MIT or Apache-2.0) and Binaryen 125 (Apache-2.0). The
JavaScript file `yebisu.js` is wasm-bindgen's output.

The page draws with SauceCodePro Nerd Font Mono (SIL Open Font License 1.1,
`assets/fonts/SauceCodePro/`) and Inter (SIL Open Font License 1.1, Copyright
2016-2023 The Inter Project Authors, from the Linux package `fonts-inter`).
`site.py` puts the licence texts beside them.
