//! Which folders the host is asked about: each distinct one once, and the
//! same set never again on one connection.
use super::*;
use crate::core::herdr_doc::SpaceView;

const PERIOD: Duration = Duration::from_secs(5);

fn view<'a>(spaces: impl IntoIterator<Item = (&'a str, String)>) -> View {
    View {
        spaces: spaces
            .into_iter()
            .map(|(name, folder)| SpaceView {
                name: name.into(),
                folder,
                ..SpaceView::default()
            })
            .collect(),
    }
}

/// The measured panel: 39 spaces over 5 folders ran git once per space.
#[test]
fn issue_549_spaces_in_one_folder_ask_git_once() {
    let spaces = |order: &mut dyn Iterator<Item = usize>| {
        let mut spaces = order
            .map(|n| ("", format!("/src/{}", ["e", "b", "d", "a", "c"][n % 5])))
            .collect::<Vec<_>>();
        spaces.push(("Named", "/src/named".into()));
        // A space without a folder has nothing to ask about.
        spaces.push(("", String::new()));
        view(spaces)
    };
    let mut asked = Asked::default();
    let start = Instant::now();
    assert_eq!(
        asked.next(&spaces(&mut (0..39)), start, PERIOD),
        Some(
            ["/src/a", "/src/b", "/src/c", "/src/d", "/src/e"]
                .map(String::from)
                .to_vec()
        )
    );
    assert_eq!(
        asked.next(&spaces(&mut (0..39).rev()), start + PERIOD, PERIOD),
        None,
        "another order is the same set"
    );
}

#[test]
fn issue_1561_a_folder_outside_git_is_not_asked_every_minute() {
    let mut asked = Asked::default();
    let start = Instant::now();
    let plain = || view([("", "/tmp/plain".to_owned())]);
    assert_eq!(
        asked.next(&plain(), start, PERIOD),
        Some(vec!["/tmp/plain".to_owned()])
    );
    for later in [60, 3_600] {
        let now = start + Duration::from_secs(later);
        assert_eq!(asked.next(&plain(), now, PERIOD), None, "after {later} s");
    }
    let more = view([("", "/tmp/plain".to_owned()), ("", "/tmp/other".to_owned())]);
    assert_eq!(
        asked.next(&more, start + Duration::from_secs(3_601), PERIOD),
        Some(vec!["/tmp/other".to_owned(), "/tmp/plain".to_owned()])
    );
    // A question just asked holds the next change back for one period.
    let named = view([("", "/tmp/third".to_owned())]);
    let soon = start + Duration::from_secs(3_602);
    assert_eq!(asked.next(&named, soon, PERIOD), None);
    assert!(asked.next(&named, soon + PERIOD, PERIOD).is_some());
}
