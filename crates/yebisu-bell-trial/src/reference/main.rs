//! A small program that follows `docs/bell-contract.md` closely enough to test
//! the test runner, and that can be told to break one rule. It is not the real
//! program, shares no code with it, and must never run on an owner's host.
//!
//! It uses this crate's own reading of the signed and sealed bytes: a misread
//! byte layout would therefore stay hidden here. `tests/vectors.rs` checks the
//! bytes against values computed by another implementation.

use std::process::ExitCode;

mod answers;
mod cards;
mod config;
mod control;
mod der;
mod devices;
mod hook;
mod http;
mod mutant;
mod origin;
mod proof;
mod push;
mod record;
mod serve;

use yebisu_bell_trial::Error;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build();
    let Ok(runtime) = runtime else {
        return ExitCode::FAILURE;
    };
    let outcome = runtime.block_on(async {
        match words.as_slice() {
            ["serve"] => serve::run().await,
            ["hook", "claude"] => {
                // Whatever goes wrong, the agent must not notice.
                let _ = hook::run().await;
                Ok(())
            }
            ["pair", "--json"] => control::pair().await,
            ["revoke", device] => control::revoke(device).await,
            _ => Err(Error::Usage(
                "serve | hook claude | pair --json | revoke DEVICE".to_owned(),
            )),
        }
    });
    // A blocked read of standard input must not keep the process alive.
    runtime.shutdown_background();
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
