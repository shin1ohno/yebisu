//! The recorder is not felt: no terminal changes its size because of it.

use crate::{
    host::{Client, Host, Plan, Print, binary, until},
    oracle::judge,
    recorder::Inside,
    tape::Tape,
};
use std::{thread, time::Duration};
use yebisu_recall::model::Event;

/// Settles what a wrong attach would have moved by now.
fn moment() {
    thread::sleep(Duration::from_millis(400));
}

fn watched(host: &Host, client: &mut Client) -> Print {
    let plan = Plan {
        count: 20_000,
        linger: 60,
        winch: true,
        ..Plan::default()
    };
    let print = host.print(client, &plan);
    until("the program", 10, || !print.sizes().is_empty());
    print
}

#[test]
fn a_terminal_adopted_after_a_restart_keeps_its_size() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let mut client = Client::new(&host);
    let print = watched(&host, &mut client);
    let mut person = Client::new(&host);
    person.sit(&print.address, 100, 30);
    until("the person's size", 5, || print.sizes().len() == 2);
    host.hc(&["server", "restart"]);
    // Nobody types in it now, and an observer would make it 200x120.
    let recorder = Inside::start(&host);
    print.go();
    moment();
    let mut client = Client::new(&host);
    assert_eq!(client.size(&print.address), (100, 30));
    assert_eq!(print.sizes(), ["200x120", "100x30"]);

    // A person comes back: the guest leaves its seat to an observer.
    let mut person = Client::new(&host);
    person.sit(&print.address, 120, 40);
    until("the person's size", 5, || print.sizes().len() == 3);
    moment();
    assert_eq!(client.size(&print.address), (120, 40));
    // Now that no guest is left the terminal returns to its headless size, as
    // it does without a recorder.
    drop(person);
    until("the headless size", 5, || {
        client.size(&print.address) == (200, 120)
    });
    moment();
    assert_eq!(print.sizes(), ["200x120", "100x30", "120x40", "200x120"]);
    until("the lines", 30, || print.printed() >= 20_000 * 64);
    moment();
    let tapes = recorder.stop();
    let tape = Tape::of(&tapes, &print.address);
    let verdict = judge(&tape, &print);
    println!("guest replaced by an observer: {verdict} {:?}", tape.gaps());
    // Only the time before the recorder is open; the change of seats is not
    // even a covered gap.
    assert_eq!(
        (verdict.undeclared, verdict.repeated, verdict.wrong),
        (0, 0, 0)
    );
    assert_eq!((verdict.lost, verdict.holes, verdict.covered), (0, 1, 0));
}

#[test]
fn a_recorder_that_joins_a_person_changes_nothing() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let mut client = Client::new(&host);
    // A terminal made within the first two seconds of a core counts as one the
    // core may have adopted.
    thread::sleep(Duration::from_millis(2100));
    let print = watched(&host, &mut client);
    let mut person = Client::new(&host);
    person.sit(&print.address, 100, 30);
    until("the person's size", 5, || print.sizes().len() == 2);
    let recorder = Inside::start(&host);
    moment();
    assert_eq!(client.size(&print.address), (100, 30));
    drop(person);
    until("the headless size", 5, || {
        client.size(&print.address) == (200, 120)
    });
    drop(recorder.stop());
    moment();
    assert_eq!(print.sizes(), ["200x120", "100x30", "200x120"]);
}

#[test]
fn sizes_are_recorded_where_they_change() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let recorder = Inside::start(&host);
    let mut client = Client::new(&host);
    let print = watched(&host, &mut client);
    let mut person = Client::new(&host);
    person.sit(&print.address, 100, 30);
    until("the person's size", 5, || print.sizes().len() == 2);
    moment();
    let tape = Tape::of(&recorder.stop(), &print.address);
    let sizes: Vec<_> = tape
        .entries
        .iter()
        .filter_map(|entry| match entry.event {
            Event::Size { cols, rows } => Some((cols, rows)),
            _ => None,
        })
        .collect();
    assert_eq!(sizes, [(200, 120), (100, 30)]);
}
