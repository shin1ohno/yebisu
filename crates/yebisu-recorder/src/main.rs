//! `yebisu-recorder`: see docs/night-replay.md.

#[cfg(target_os = "ios")]
fn main() {}

#[cfg(not(target_os = "ios"))]
fn main() -> std::process::ExitCode {
    yebisu_recorder::cli::main(std::env::args_os().skip(1))
}
