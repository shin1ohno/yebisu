use super::{
    super::fake::{self, uid},
    *,
};
use std::sync::Arc;
use yebisu_recall::report::FullReport;

const ZONE: Zone = Zone::Fixed(540);

/// The night with other names and hosts for some terminals.
fn night(change: impl Fn(u8, &mut yebisu_recall::report::Lane)) -> Night {
    let mut night = fake::night();
    let mut report = FullReport::clone(&night.joined);
    for number in 1..=4 {
        for lane in report
            .lanes
            .iter_mut()
            .filter(|lane| lane.uid == uid(number))
        {
            change(number, lane);
        }
    }
    night.joined = Arc::new(report);
    // Whose terminal each is only the lanes say.
    for host in &mut night.hosts {
        host.report = None;
    }
    night
}

#[test]
fn a_name_that_is_there_once_is_only_a_name() {
    let night = night(|_, _| ());
    let names = Names::of(&night, ZONE);
    assert!(names.0.values().all(|name| name.more.is_none()));
    assert_eq!(names.whole(uid(200)), uid(200).to_string());
}

#[test]
fn terminals_with_one_name_say_their_host_or_when_they_began() {
    let night = night(|number, lane| {
        lane.terminal = "n1".into();
        lane.host = if number == 4 { "far" } else { "near" }.into();
        if let Some(span) = lane.spans.first_mut() {
            span.1 = yebisu_recall::model::Moment(u64::from(number) * 3_600_000);
        }
    });
    let names = Names::of(&night, ZONE);
    let whole = [1, 2, 3, 4].map(|number| names.whole(uid(number)));
    let expected = [
        "n1 on near from 10:00",
        "n1 on near from 11:00",
        "n1 on near from 12:00",
        "n1 on far",
    ];
    assert_eq!(whole, expected);
}

#[test]
fn on_one_host_only_the_time_tells_them_apart() {
    let night = night(|number, lane| {
        lane.host = "near".into();
        if number < 3 {
            lane.terminal = "n1".into();
        }
    });
    let more = Names::of(&night, ZONE).get(uid(1)).more;
    assert!(more.is_some_and(|more| more.starts_with("from ")));
}
