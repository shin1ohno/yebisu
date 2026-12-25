//! What the kernel knows about a program and its terminal device: when that was
//! made, whether anything was written to it, whether the program has written at
//! all, and where a process looks for its settings.
//! Files are only looked at. Where the system does not say, the answer is that
//! nobody knows.

use std::path::PathBuf;
#[cfg(target_os = "linux")]
use std::{fs::Metadata, os::unix::fs::MetadataExt};
use yebisu_recall::model::Moment;

/// Whether nothing at all was written to the terminal of the process `pid`
/// since `since`. False also when nobody can tell.
///
/// Linux notes when a terminal was last written to, in steps of eight seconds:
/// a later write within the same step leaves no trace. So this is certain only
/// when the last write lies some steps before that of `since`.
#[cfg(target_os = "linux")]
pub(crate) fn is_still(pid: u32, since: Moment, now: Moment) -> bool {
    // A clock that was set back says nothing about what came before.
    if now < since {
        return false;
    }
    // One step more, for a clock that was set back a little meanwhile.
    let step = i64::try_from(since.0 / 1000 / STEP).unwrap_or(0) - 1;
    let is_old = |at: i64| at.div_euclid(STEP as i64) < step;
    let devices = devices(pid);
    // On older kernels a write through /dev/tty shows only there, for all
    // terminals of the host together.
    let elsewhere = || std::fs::metadata("/dev/tty").is_ok_and(|found| is_old(found.mtime()));
    !devices.is_empty()
        && devices.iter().all(|found| is_old(found.mtime()))
        && (notes_all_writes(&rustix::system::uname().release().to_string_lossy()) || elsewhere())
}

/// Whether this Linux notes a write at every device node of the terminal.
#[cfg(target_os = "linux")]
fn notes_all_writes(release: &str) -> bool {
    let mut numbers = release.split(|c: char| !c.is_ascii_digit());
    let mut number = || numbers.next().and_then(|text| text.parse::<u32>().ok());
    // The change came with 6.5.
    number()
        .zip(number())
        .is_some_and(|version| version >= (6, 5))
}

/// When the terminal of the process `pid` was made: nothing was shown in it
/// before. `None` when nobody can tell. It may name an earlier moment, by a tick
/// of the kernel's clock.
#[cfg(target_os = "linux")]
pub(crate) fn made(pid: u32) -> Option<Moment> {
    let ms = |seconds: i64, nanoseconds: i64| {
        let ms = seconds
            .checked_mul(1000)?
            .checked_add(nanoseconds / 1_000_000)?;
        u64::try_from(ms).ok().map(Moment)
    };
    // All three are set when the device is made. A write or a read touches one
    // of them after some seconds, a change of its rights another.
    let made = |found: &Metadata| {
        [
            ms(found.ctime(), found.ctime_nsec())?,
            ms(found.mtime(), found.mtime_nsec())?,
            ms(found.atime(), found.atime_nsec())?,
        ]
        .into_iter()
        .min()
    };
    devices(pid).iter().filter_map(made).min()
}

/// Whether the process `pid` and all that it started have written nothing so
/// far, to whatever file: then they have shown nothing either. False also when
/// nobody can tell. A process whose parent has gone is not seen.
#[cfg(target_os = "linux")]
pub(crate) fn is_silent(pid: u32) -> bool {
    /// More of them at the start of a program are not worth the look.
    const MOST: usize = 16;
    let text = |path: String| -> Option<String> {
        let bytes = super::discover::read(&PathBuf::from(path), 1 << 16);
        String::from_utf8(bytes.ok().flatten()?).ok()
    };
    let mut found = vec![pid];
    let mut at = 0;
    while let Some(pid) = found.get(at) {
        let Some(children) = text(format!("/proc/{pid}/task/{pid}/children")) else {
            return false;
        };
        found.extend(
            children
                .split(' ')
                .filter_map(|one| one.parse::<u32>().ok()),
        );
        if found.len() > MOST {
            return false;
        }
        at += 1;
    }
    // What a child has written goes to its parent when it ends: that one is
    // asked after it.
    found.iter().rev().all(|pid| {
        let counts = text(format!("/proc/{pid}/io"));
        counts.is_some_and(|counts| counts.lines().any(|line| line == "wchar: 0"))
    })
}

/// The pseudoterminals that the process `pid` reads from and writes to.
#[cfg(target_os = "linux")]
fn devices(pid: u32) -> Vec<Metadata> {
    const PTS: std::ops::RangeInclusive<u32> = 136..=143;
    (0..3)
        .filter_map(|file| std::fs::metadata(format!("/proc/{pid}/fd/{file}")).ok())
        .filter(|found| PTS.contains(&rustix::fs::major(found.rdev())))
        .collect()
}

#[cfg(target_os = "linux")]
const STEP: u64 = 8;

#[cfg(not(target_os = "linux"))]
pub(crate) fn is_still(_: u32, _: Moment, _: Moment) -> bool {
    false
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn made(_: u32) -> Option<Moment> {
    None
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn is_silent(_: u32) -> bool {
    false
}

/// Where the core `pid` reads its settings, by its own environment; it may have
/// been started from a shell that has another one than this recorder.
pub(crate) fn core_config(pid: u32) -> Option<PathBuf> {
    // At most the arguments and the environment a process may be started with.
    let found = super::discover::read(&PathBuf::from(format!("/proc/{pid}/environ")), 8 << 20);
    let environment = found.ok().flatten()?;
    let folder = |name: &[u8]| {
        environment
            .split(|byte| *byte == 0)
            .find_map(|one| one.strip_prefix(name)?.strip_prefix(b"="))
            .and_then(|value| std::str::from_utf8(value).ok())
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let folder = folder(b"XDG_CONFIG_HOME").or_else(|| Some(folder(b"HOME")?.join(".config")))?;
    Some(folder.join("herdr-core/config.toml"))
}

#[cfg(test)]
#[path = "tty_tests.rs"]
mod tests;
