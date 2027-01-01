//! Moments as a person writes them, in the time of this host.

use std::process::Command;
use yebisu_recall::model::Moment;

const MINUTE: u64 = 60_000;
const DAY: u64 = 1_440 * MINUTE;

/// Milliseconds since the epoch, or `YYYY-MM-DDTHH:MM` in local time.
pub fn moment(text: &str) -> Option<Moment> {
    if !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()) {
        return text.parse().ok().map(Moment);
    }
    let wall = wall(text)?;
    // The zone at that time is known once that time is: twice is enough, but for
    // the hour that a change of the clocks leaves out.
    let mut at = Moment(wall);
    for _ in 0..2 {
        let shift = i64::from(offset(at)) * i64::try_from(MINUTE).ok()?;
        at = Moment(wall.checked_add_signed(-shift)?);
    }
    Some(at)
}

/// The same as if it were UTC, in milliseconds.
fn wall(text: &str) -> Option<u64> {
    let (date, time) = text.split_once(['T', ' '])?;
    let number = |text: &str, digits: usize| {
        let fits = text.len() == digits && text.bytes().all(|byte| byte.is_ascii_digit());
        fits.then(|| text.parse::<u64>().ok()).flatten()
    };
    let mut date = date.split('-');
    let (year, month, day) = (date.next()?, date.next()?, date.next()?);
    let (hour, minute) = time.split_once(':')?;
    let (year, month, day) = (number(year, 4)?, number(month, 2)?, number(day, 2)?);
    let (hour, minute) = (number(hour, 2)?, number(minute, 2)?);
    let is_date = date.next().is_none() && year >= 1970 && (1..=12).contains(&month);
    if !is_date || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    // Days since 0000-03-01 (Howard Hinnant's algorithm).
    let (year, shifted) = match month {
        1 | 2 => (year - 1, month + 9),
        _ => (year, month - 3),
    };
    let days = 365 * year + year / 4 - year / 100 + year / 400;
    let days = days + (153 * shifted + 2) / 5 + day - 1;
    Some((days.checked_sub(719_468)?) * DAY + (hour * 60 + minute) * MINUTE)
}

/// Minutes that local time is east of UTC at a moment. The system's `date` knows
/// the zones; without it the answer is UTC.
pub fn offset(at: Moment) -> i32 {
    let seconds = at.0 / 1000;
    let mut date = Command::new("date");
    if cfg!(target_os = "macos") {
        date.args(["-r", &seconds.to_string(), "+%z"]);
    } else {
        date.args(["-d", &format!("@{seconds}"), "+%z"]);
    }
    let said = date.output().ok().filter(|output| output.status.success());
    let said = said.and_then(|output| String::from_utf8(output.stdout).ok());
    said.and_then(|said| zone(said.trim())).unwrap_or(0)
}

/// `+0900` in minutes.
fn zone(text: &str) -> Option<i32> {
    let (sign, digits) = match text.split_at_checked(1)? {
        ("+", digits) => (1, digits),
        ("-", digits) => (-1, digits),
        _ => return None,
    };
    let number: i32 = digits.parse().ok().filter(|_| digits.len() == 4)?;
    Some(sign * (number / 100 * 60 + number % 100))
}

#[cfg(test)]
#[path = "clock_tests.rs"]
mod tests;
