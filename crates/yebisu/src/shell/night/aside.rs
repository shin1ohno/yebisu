//! What stands beside the tasks, in lines: what Git has of the night, and whose own
//! records were read. Each part is one line until it is opened. No GPUI in here.
use super::{
    names::Names,
    words::{self, Zone, beside},
};
use crate::recordings::Night;
use yebisu_recall::report::Repository;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Git,
    Records,
}

/// A part as it is at the end of the report.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Part {
    pub(super) kind: Kind,
    /// What is worth knowing of it without opening it.
    pub(super) brief: String,
    pub(super) lines: Vec<Line>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Line {
    /// A folder and who worked there, when the line is about one.
    pub(super) whose: Option<String>,
    pub(super) said: String,
}

impl Line {
    fn of(said: &str) -> Self {
        Self {
            whose: None,
            said: words::sentence(&words::clean(said)),
        }
    }
}

pub(super) fn parts(night: &Night, names: &Names, zone: Zone) -> Vec<Part> {
    let beside = &night.joined.beside;
    let git = beside::git(beside).map(|brief| Part {
        kind: Kind::Git,
        brief: words::sentence(&brief),
        lines: git(night, names),
    });
    let records = beside::read(&beside.records).map(|brief| {
        let name = |uid| names.whole(uid);
        let lines = beside::records(&beside.records, &name, zone);
        // Names of a whole night are longer than one text of a recording.
        let lines = lines.iter().map(|said| Line {
            whose: None,
            said: words::sentence(&words::clean_to(said, 8 * words::MAX_SHOWN)),
        });
        Part {
            kind: Kind::Records,
            brief: words::sentence(&brief),
            lines: lines.collect(),
        }
    });
    git.into_iter().chain(records).collect()
}

/// Host by host, for two of them can have folders of one name.
fn git(night: &Night, names: &Names) -> Vec<Line> {
    let hosts = night.hosts.iter();
    let hosts = hosts.filter_map(|host| Some((&host.name, host.report.as_deref()?)));
    let several = hosts.clone().count() > 1;
    let mut lines = Vec::new();
    for (host, report) in hosts {
        let on = if several {
            format!(" on {}", words::clean(host))
        } else {
            String::new()
        };
        let beside = &report.beside;
        let (told, quiet): (Vec<&Repository>, Vec<&Repository>) = beside
            .repositories
            .iter()
            .partition(|one| beside::has_news(one));
        lines.extend(told.into_iter().map(|one| {
            let mut who: Vec<String> = Vec::new();
            for uid in &one.terminals {
                let name = names.whole(*uid);
                if !who.contains(&name) {
                    who.push(name);
                }
            }
            Line {
                whose: Some(format!("{}{on}", beside::folder(one, &who))),
                said: words::sentence(&words::clean(&beside::state(one))),
            }
        }));
        let mut others = Vec::new();
        if !quiet.is_empty() {
            others.push(beside::quiet(&quiet));
        }
        others.extend(beside.unread.iter().map(beside::unread));
        if beside.excluded > 0 {
            others.push(beside::excluded(beside.excluded));
        }
        let others = others.iter().map(|said| Line {
            whose: several.then(|| words::clean(host)),
            ..Line::of(said)
        });
        lines.extend(others);
    }
    lines
}

#[cfg(test)]
#[path = "aside_tests.rs"]
mod tests;
