use super::{super::fake, *};

fn parts_of(night: &Night) -> Vec<Part> {
    parts(night, &Names::of(night, fake::ZONE), fake::ZONE)
}

fn lines(part: &Part) -> Vec<String> {
    let line = |one: &Line| match &one.whose {
        Some(whose) => format!("{whose}: {}", one.said),
        None => one.said.clone(),
    };
    part.lines.iter().map(line).collect()
}

#[test]
fn git_and_the_records_are_a_part_each() {
    let all = parts_of(&fake::night());
    let kinds: Vec<Kind> = all.iter().map(|one| one.kind).collect();
    assert_eq!(kinds, [Kind::Git, Kind::Records]);
    assert_eq!(
        lines(&all[0]),
        [
            "app (api-tests, billing): 2 commits on rounding, merged into main, pushed; 1 commit \
             on main, not pushed; 1 commit on main, pushed; 1 of them by nobody that was \
             recorded; tagged v2.1.0; 1 file changed and not committed: Cargo.lock",
            "No commit and nothing changed: notes",
            "Not asked about /home/dev/scratch: the folder is gone",
            "Not asked about 2 folders that you excluded",
        ]
    );
    assert_eq!(all[1].lines.len(), 2);
}

/// Two hosts can have a folder of one name each.
#[test]
fn with_several_hosts_each_line_says_whose_it_is() {
    let mut night = fake::night();
    night.hosts[1].report = night.hosts[0].report.clone();
    let all = parts_of(&night);
    let git = lines(&all[0]);
    assert_eq!(git.len(), 8);
    assert!(git[0].starts_with("app (api-tests, billing) on mac-mini: "));
    assert!(git[4].starts_with("app (api-tests, billing) on dev-box: "));
    assert_eq!(
        git[7],
        "dev-box: Not asked about 2 folders that you excluded"
    );
}

/// A report of an older recorder has neither.
#[test]
fn without_lists_there_is_no_part() {
    let mut night = fake::night();
    let report = yebisu_recall::report::FullReport {
        report: fake::report(),
        ..Default::default()
    };
    night.joined = std::sync::Arc::new(report);
    assert_eq!(parts_of(&night), []);
}
