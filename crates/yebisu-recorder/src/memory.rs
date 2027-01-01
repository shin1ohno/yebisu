//! What the system's allocator keeps back.
//!
//! The one of GNU/Linux gives every thread a heap of its own and hardly returns
//! what was freed there. The recorder has nine threads, and some need tens of
//! megabytes for a moment: with 22 agents that was a quarter of its memory (190 to
//! 196 MB, and 145 MB with one heap, measured on 2027-01-01 with the same processor
//! time). The settings are read before a program begins, so it starts itself once
//! more. Only here are they made, for every way in which the recorder is started.

/// Goes on as a program with one heap; it stays the same process. Returns when it is
/// one already, where there is nothing to set, and when it does not work.
pub(crate) fn one_heap() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        use std::{env, os::unix::process::CommandExt as _, process::Command};
        /// Larger pieces go back to the system as soon as they are free.
        const LARGE: &str = "262144";
        let mut arguments = env::args_os();
        if env::var_os(ONE).is_some() {
            return;
        }
        if let (Ok(program), Some(name)) = (env::current_exe(), arguments.next()) {
            // An error only costs memory.
            let _ = Command::new(program)
                .arg0(name)
                .args(arguments)
                .env(ONE, "1")
                .env("MALLOC_MMAP_THRESHOLD_", LARGE)
                .exec();
        }
    }
}

/// Also set by who wants it otherwise. The service must not: then this does nothing.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const ONE: &str = "MALLOC_ARENA_MAX";
