//! What the results file says of the build, the device and the session as a
//! whole. The file is read back from the disk, so a field that was never written
//! is missing here.
use super::{Files, Finding, Found, bad, open, rows};
use crate::{
    event::Event,
    result::{Environment, Kept},
};

type Look = fn(&Files<'_>, &Kept) -> Found;

const FIELDS: &[(&str, Look)] = &[
    // keep-sorted start
    ("fork", fork),
    ("launch", launch),
    ("version", version),
    // keep-sorted end
];

pub(super) fn reads(of: &str) -> bool {
    FIELDS.iter().any(|(name, _)| *name == of)
}

pub(super) fn judge(files: &Files<'_>, of: &str) -> Finding {
    let Some((_, look)) = FIELDS.iter().find(|(name, _)| *name == of) else {
        return Finding::Bad(format!("nobody knows {of}"));
    };
    Finding::of(match files.results {
        Some(results) => look(files, results),
        None => open("there are no results yet"),
    })
}

fn fork(_: &Files<'_>, results: &Kept) -> Found {
    let fork = &results.build.fork;
    if rows::is_sha(fork) {
        Ok(fork.clone())
    } else {
        bad(format!("the commit of the fork is {fork:?}"))
    }
}

/// `1.2.3 (45)`: what the system shows, and the number of the bundle. A test has
/// no bundle and so no number.
fn version(_: &Files<'_>, results: &Kept) -> Found {
    let said = &results.build.version;
    let parts = said
        .strip_suffix(')')
        .and_then(|said| said.split_once(" ("));
    match parts {
        Some((version, number)) if !version.is_empty() && !number.is_empty() => Ok(said.clone()),
        _ => bad(format!(
            "the version is {said:?}, without the bundle's number"
        )),
    }
}

/// The session began with a launch: a process with a number, at a time.
fn launch(files: &Files<'_>, results: &Kept) -> Found {
    let first = files.events.iter().find_map(|event| match event.event {
        Event::Launch { pid } => Some(pid),
        _ => None,
    });
    match first {
        Some(pid) if pid != 0 && rows::is_date(&results.started) => {
            Ok(format!("process {pid}, session of {}", results.started))
        }
        Some(_) => bad("the launch has no process number or the session no date"),
        None => bad("the record has no launch"),
    }
}

/// How the models of Macs with an Apple chip begin; the later ones are all `Mac`.
const MACS: [&str; 5] = ["Mac", "Macmini", "MacBookPro", "MacBookAir", "iMac"];

/// The identifier of a model fits the environment: `iPad16,6` on an iPad,
/// `Mac15,3` or `Macmini9,1` on a Mac.
pub(super) fn model(results: &Kept) -> Found {
    let build = &results.build;
    let (named, begins): (_, &[&str]) = match build.environment {
        Environment::Device => ("iPad", &["iPad"]),
        Environment::Mac => ("Mac", &MACS),
        _ => return bad("the results are from no device"),
    };
    let first = build.model.find(|c: char| c.is_ascii_digit());
    let (name, number) = build.model.split_at(first.unwrap_or(0));
    let number = begins.contains(&name).then_some(number);
    let numbered = number
        .and_then(|number| number.split_once(','))
        .is_some_and(|(a, b)| {
            let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
            digits(a) && digits(b)
        });
    if numbered {
        Ok(build.model.clone())
    } else {
        bad(format!("{:?} is no model of {named}", build.model))
    }
}

/// The version of iPadOS or macOS.
pub(super) fn system(results: &Kept) -> Found {
    let build = &results.build;
    let name = match build.environment {
        Environment::Device => "iPadOS",
        Environment::Mac => "macOS",
        _ => return bad("the results are from no device"),
    };
    let number = build.os.split('.').next().unwrap_or_default();
    if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return bad(format!("the version of {name} is {:?}", build.os));
    }
    Ok(format!("{name} {}", build.os))
}
