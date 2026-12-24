# Stub iOS SDK for type checks on Linux

`just lint-ios-linux` runs clippy for `aarch64-apple-ios` and `aarch64-apple-ios-sim` without Xcode. Only ring's
build script compiles C for iOS, and it needs a `SDKROOT` directory and these four headers. The objects it makes are
for `cargo clippy` and `cargo check` only: never link them into an app. `just lint-ios` on a Mac stays the gate.
