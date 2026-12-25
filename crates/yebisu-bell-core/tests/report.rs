//! The one-by-one comparison (docs/bell-report.md), rule by rule on records
//! written by hand, and against a slow, separate checker on random ones.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "report/audit.rs"]
mod audit;
#[path = "report/book.rs"]
mod book;
#[path = "report/devices.rs"]
mod devices;
#[path = "report/hostile.rs"]
mod hostile;
#[path = "report/hosts.rs"]
mod hosts;
#[path = "report/notices.rs"]
mod notices;
#[path = "report/output.rs"]
mod output;
#[path = "report/random.rs"]
mod random;
#[path = "report/records.rs"]
mod records;
#[path = "report/settled.rs"]
mod settled;
#[path = "report/slow.rs"]
mod slow;
#[path = "report/started.rs"]
mod started;
#[path = "report/totals.rs"]
mod totals;
