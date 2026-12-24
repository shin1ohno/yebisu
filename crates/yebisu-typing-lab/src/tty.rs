//! A terminal's own ECHO and ICANON flags, read from the device a process
//! has as its standard input.

use crate::recording::Tty;
use rustix::{
    fs::OFlags,
    termios::{LocalModes, tcgetattr},
};
use std::{fs::OpenOptions, os::unix::fs::OpenOptionsExt};

/// `None` when the process is gone or reads no terminal. The device is
/// opened for this one question and never held.
pub fn flags(pid: i32) -> Option<Tty> {
    let device = std::fs::read_link(format!("/proc/{pid}/fd/0")).ok()?;
    if !device.starts_with("/dev/pts") {
        return None;
    }
    let quiet = OFlags::NOCTTY | OFlags::NONBLOCK;
    let terminal = OpenOptions::new()
        .read(true)
        .custom_flags(i32::try_from(quiet.bits()).ok()?)
        .open(device)
        .ok()?;
    let modes = tcgetattr(&terminal).ok()?.local_modes;
    Some(Tty {
        echo: modes.contains(LocalModes::ECHO),
        canon: modes.contains(LocalModes::ICANON),
    })
}
