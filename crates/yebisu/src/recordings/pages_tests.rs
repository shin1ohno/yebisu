use super::*;
use crate::recordings::{
    Host as Saved, Recordings, Run,
    state::Sync,
    test_support::{HOST, Host, Pad, TARGET, lines, record, some, uid, until},
};

const NOW: Moment = Moment(3_600_000_000);

fn texts(page: &Page) -> (String, String, usize) {
    let text = |line: Option<&TextLine>| line.map(|line| line.text.to_string()).unwrap_or_default();
    (
        text(page.lines.first()),
        text(page.lines.last()),
        page.lines.len(),
    )
}

fn turned(pages: &Pages, turn: Turn) -> Arc<Page> {
    let generation = pages.send(turn);
    until("the page is turned", || {
        pages
            .page()
            .is_some_and(|page| page.generation == generation)
    });
    some(pages.page())
}

fn go(recordings: &mut Recordings) {
    let host = Saved {
        target: TARGET.into(),
        name: "host".into(),
    };
    recordings.reconcile(&[host], Some(TARGET), Run::On);
    until("all is here", || {
        let state = recordings.state();
        state
            .hosts
            .first()
            .is_some_and(|one| one.sync == Sync::UpToDate)
    });
}

#[test]
fn a_recording_is_read_page_by_page() {
    let host = Host::new(HOST, NOW);
    let start = Moment(NOW.0 - 3_600_000);
    let made = record(HOST, uid(1), start, 1000, 130, &lines("page", 1000));
    host.add_segments(uid(1), &made);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings);
    let pages = recordings.pages(uid(1));
    until("it opens at the end", || pages.page().is_some());
    let page = some(pages.page());
    assert_eq!(
        texts(&page),
        ("page line 600".into(), "page line 999".into(), PAGE)
    );
    assert!(page.last && !page.first && page.mark.is_none());
    assert_eq!(
        (page.name.as_str(), page.address.as_str()),
        ("terminal 1", "t1")
    );

    let page = turned(&pages, Turn::Before);
    assert_eq!(
        texts(&page),
        ("page line 220".into(), "page line 619".into(), PAGE)
    );
    let page = turned(&pages, Turn::Before);
    assert_eq!(
        texts(&page),
        ("page line 0".into(), "page line 399".into(), PAGE)
    );
    assert!(page.first && !page.last);
    let page = turned(&pages, Turn::After);
    assert_eq!(
        texts(&page),
        ("page line 380".into(), "page line 779".into(), PAGE)
    );
    turned(&pages, Turn::After);
    let page = turned(&pages, Turn::After);
    assert_eq!(
        texts(&page),
        ("page line 600".into(), "page line 999".into(), PAGE)
    );
    assert_eq!(texts(&turned(&pages, Turn::Start)).0, "page line 0");

    let wanted = &page.lines[7];
    let place = Place {
        uid: uid(1),
        at: wanted.at,
        seq: wanted.seq,
    };
    let quote = Some("LINE 607".into());
    let page = turned(&pages, Turn::Around { place, quote });
    let (line, range) = some(page.mark.clone());
    assert_eq!(line, PAGE / 2);
    assert_eq!(&*page.lines[line].text, "page line 607");
    assert_eq!(&page.lines[line].text[range], "line 607");
}

#[test]
fn a_page_of_what_is_not_here_is_empty_and_fills_when_it_comes() {
    let host = Host::new(HOST, NOW);
    let pad = Pad::new(&[(TARGET, &host)]);
    let mut recordings = pad.start();
    go(&mut recordings);
    let pages = recordings.pages(uid(1));
    until("there is a page", || pages.page().is_some());
    let page = some(pages.page());
    assert!(page.lines.is_empty() && page.first && page.last);
    let start = Moment(NOW.0 - 3_600_000);
    host.add_segments(
        uid(1),
        &record(HOST, uid(1), start, 1000, 130, &lines("page", 5)),
    );
    recordings.redial();
    until("the text is here", || {
        pages.page().is_some_and(|page| page.lines.len() == 5)
    });
    recordings.control(TARGET, uid(1), yebisu_recall::sync::Action::Forget);
    until("nothing of it is shown", || {
        pages.page().is_none_or(|page| page.lines.is_empty())
    });
}
