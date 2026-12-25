use super::*;
use crate::clock::Clock;
use std::sync::{Arc, Mutex};
use yebisu_bell_core::id::HostId;

struct Fixed(Mutex<u64>);

impl Clock for Fixed {
    fn wall_ms(&self) -> u64 {
        self.0.lock().map_or(0, |at| *at)
    }

    fn mono_ms(&self) -> u64 {
        1
    }
}

/// A directory of this test alone.
fn folder(name: &str) -> Result<StateDir> {
    let mark = u64::from_be_bytes(crate::random::bytes()?);
    StateDir::open(std::env::temp_dir().join(format!("yebisu-bell-{name}-{mark:016x}")))
}

#[test]
fn names_files_by_month_in_utc() {
    for (at_ms, name) in [
        (0, "1970-01.jsonl"),
        (951_782_399_999, "2000-02.jsonl"),
        (951_868_799_999, "2000-02.jsonl"),
        (951_868_800_000, "2000-03.jsonl"),
        (1_798_104_297_000, "2026-12.jsonl"),
        (1_798_761_599_999, "2026-12.jsonl"),
        (1_798_761_600_000, "2027-01.jsonl"),
        (1_835_395_199_999, "2028-02.jsonl"),
        (1_835_395_200_000, "2028-02.jsonl"),
        (1_835_481_600_000, "2028-03.jsonl"),
        (u64::MAX, "9999-12.jsonl"),
    ] {
        assert_eq!(month(at_ms), name, "{at_ms}");
    }
}

/// The disk took half a line and then an error: the next write must not
/// continue that line, and no number may be missing or used twice.
#[test]
fn cuts_off_the_rest_of_a_failed_write() -> Result<()> {
    let folder = folder("suspect")?;
    let clock = Arc::new(Fixed(Mutex::new(1_798_104_297_000)));
    let epoch = Epoch::from_bytes([1; 16]);
    let (mut writer, _) = Writer::open(folder.clone(), clock, epoch, Room::default())?;
    let start = Event::Start {
        host: HostId::from_bytes([2; 32]),
        version: "1".to_owned(),
    };
    writer.append(&[start, Event::Stop {}])?;
    if let Some(current) = &mut writer.files.current {
        current
            .file
            .write_all(b"{\"seq\":3,\"at_")
            .map_err(paths::failed("write", folder.path()))?;
        current.suspect = true;
    }
    writer.append(&[Event::Stop {}])?;
    let names = reader::names(&folder)?;
    let seqs: Vec<Option<u64>> = reader::Reader::over(&folder, names)
        .map(|item| match item {
            Ok(Item::Line(line)) => Some(line.seq),
            _ => None,
        })
        .collect();
    assert_eq!(seqs, [Some(1), Some(2), Some(3)]);
    std::fs::remove_dir_all(folder.path()).map_err(paths::failed("remove", folder.path()))
}
