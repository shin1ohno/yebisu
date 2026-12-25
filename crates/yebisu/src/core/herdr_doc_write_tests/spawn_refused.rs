//! herdr-app #631: a shell the core cannot start refuses that one command.
//! The connection, the other panes and what is typed go on.
use super::*;

/// What the worker drew last: its tabs with their panes.
fn tabs(worker: &Worker) -> Vec<Vec<String>> {
    let rows = worker.session.sessions(worker.live().input_epoch);
    let row = rows.into_iter().find(|row| row.name == "default");
    let tabs = row.map(|row| row.tabs).unwrap_or_default();
    tabs.into_iter().map(|tab| tab.panes).collect()
}

fn type_to_the_core(worker: &Worker, text: &str) -> bool {
    let live = worker.live();
    let destination = crate::terminal_input::destination(&live, 1);
    let event = sheprd_backend::ClientPaneInputEvent::TextCommit(text.into());
    worker.send(Command::Input(
        destination.unwrap_or_else(|| panic!("destination")),
        event,
    ));
    // The mock echoes what it reads.
    let deadline = Instant::now() + BOUND;
    while Instant::now() < deadline {
        let surface = worker.live().surface;
        let cells = surface.iter().flat_map(|surface| &surface.frame.cells);
        let shown = cells.map(|cell| cell.symbol.as_str()).collect::<String>();
        if shown.contains(text) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

#[test]
fn issue_631_a_shell_that_cannot_start_leaves_the_other_panes() {
    // An iPad-only tab, then a tab of the shared layout.
    for shared in [false, true] {
        let host = if shared {
            seeded("two-spaces")
        } else {
            Host::default()
        };
        let worker = worker(host);
        wait_until("the first tab", || !tabs(&worker).is_empty());
        let before = tabs(&worker);
        worker.host.doc().refuse_runs(Some("cannot start pwsh"));
        for (index, command) in [
            Command::NewTab,
            Command::Split,
            Command::SplitInDirection(true),
            Command::NewDocSpace(1),
        ]
        .into_iter()
        .enumerate()
        {
            // A zoom of one pane changes nothing but clears no status, so
            // each refusal is told apart by its own text.
            let why = format!("cannot start pwsh {index}");
            worker.host.doc().refuse_runs(Some(&why));
            worker.send(command);
            wait_until(&why, || {
                worker.live().status.contains(&why) || worker.session.finished()
            });
            assert!(!worker.session.finished(), "{shared} {index}: it ended");
            assert!(worker.live().connected, "{shared} {index}");
            assert_eq!(tabs(&worker), before, "{shared} {index}");
        }
        assert!(worker.host.doc().sets().is_empty(), "{shared}");
        assert!(type_to_the_core(&worker, "stillhere"), "{shared}");
        // Once the core starts shells again, so do the commands.
        worker.host.doc().refuse_runs(None);
        worker.send(Command::NewTab);
        wait_until("the new tab", || tabs(&worker).len() == before.len() + 1);
    }
}

/// The shell starts and ends before it is drawn: the split goes, not the
/// connection.
#[test]
fn issue_631_a_split_whose_shell_ends_at_once_leaves_the_other_pane() {
    let host = Host::default();
    host.set_live(&["t1"]);
    // The worker's own tab gets t2, the split t3.
    host.doc().end_before_attach("t3");
    let worker = worker(host);
    wait_until("the first tab", || !tabs(&worker).is_empty());
    let before = tabs(&worker);
    worker.send(Command::Split);
    wait_until("the split ended", || {
        worker.live().status.contains("ended at once") || worker.session.finished()
    });
    assert!(worker.live().connected && !worker.session.finished());
    assert_eq!(tabs(&worker), before);
    assert!(type_to_the_core(&worker, "stillhere"));
}

/// With no terminal at all, the host opens and says why; once the core can
/// start a shell, New tab works on the same connection.
#[test]
fn issue_631_a_host_whose_first_shell_cannot_start_still_opens() {
    let host = Host::default();
    host.set_live(&[]);
    host.doc().refuse_runs(Some("cannot start pwsh"));
    let worker = worker(host);
    wait_until("the reason", || {
        worker.live().status.contains("cannot start pwsh")
    });
    // The same words are the status of a connection that ended.
    assert!(worker.live().connected, "the host is open");
    assert!(tabs(&worker).is_empty());
    assert!(!worker.session.finished());
    worker.host.doc().refuse_runs(None);
    worker.send(Command::NewTab);
    wait_until("a tab", || tabs(&worker).len() == 1);
    assert!(type_to_the_core(&worker, "stillhere"));
}
