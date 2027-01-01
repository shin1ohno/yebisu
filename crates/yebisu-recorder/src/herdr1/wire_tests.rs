use super::*;
use std::{os::unix::net::UnixListener, thread};

/// A server that takes one connection and answers in its own way.
fn serve(
    answer: impl FnOnce(UnixStream) + Send + 'static,
) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    let path = dir.path().join("s");
    let listener = UnixListener::bind(&path).unwrap_or_else(|e| panic!("{e}"));
    thread::spawn(move || {
        if let Ok((stream, _)) = listener.accept() {
            answer(stream);
        }
    });
    (dir, path)
}

const SOON: Duration = Duration::from_millis(200);

#[test]
fn a_question_gets_its_line() {
    let (_dir, path) = serve(|mut stream| {
        let mut question = [0; 8];
        let _ = stream.read(&mut question);
        assert_eq!(&question[..5], b"ask?\n");
        // In two parts, and with more than a line behind it.
        let _ = stream.write_all(b"ans");
        thread::sleep(Duration::from_millis(20));
        let _ = stream.write_all(b"wer\nrest");
    });
    let answer = ask(&path, b"ask?\n", Duration::from_secs(5)).and_then(|asked| asked.answer(100));
    assert_eq!(answer.unwrap_or_else(|e| panic!("{e}")), b"answer");
}

#[test]
fn a_silent_server_is_slow_and_a_dripping_one_too() {
    let (_dir, path) = serve(|stream| {
        thread::sleep(Duration::from_secs(1));
        drop(stream);
    });
    let started = Instant::now();
    let answer = ask(&path, b"?\n", SOON).and_then(|asked| asked.answer(100));
    assert!(matches!(answer, Err(Error::Slow)));
    // A byte now and then does not move the end.
    let (_dir, path) = serve(|mut stream| {
        while stream.write_all(b"x").is_ok() {
            thread::sleep(Duration::from_millis(50));
        }
    });
    let answer = ask(&path, b"?\n", SOON).and_then(|asked| asked.answer(100));
    assert!(matches!(answer, Err(Error::Slow)));
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn an_answer_is_bounded_and_a_broken_one_fails() {
    let (_dir, path) = serve(|mut stream| {
        let _ = stream.write_all(&vec![b'x'; 1 << 20]);
    });
    let answer = ask(&path, b"?\n", Duration::from_secs(5)).and_then(|asked| asked.answer(1000));
    assert!(matches!(answer, Err(Error::TooLong(1000))));
    let (_dir, path) = serve(|mut stream| {
        let _ = stream.read(&mut [0; 8]);
        let _ = stream.write_all(b"half");
    });
    let answer = ask(&path, b"?\n", Duration::from_secs(5)).and_then(|asked| asked.answer(1000));
    assert!(matches!(answer, Err(Error::Link(_))));
}

#[test]
fn nobody_there_is_an_absence() {
    let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    let path = dir.path().join("s");
    let absent = ask(&path, b"?\n", SOON).map(|_| ());
    assert!(absent.is_err_and(|error| error.is_absence()));
    drop(UnixListener::bind(&path).unwrap_or_else(|e| panic!("{e}")));
    let refused = ask(&path, b"?\n", SOON).map(|_| ());
    assert!(refused.is_err_and(|error| error.is_absence()));
}

#[test]
fn a_server_that_takes_no_connections_does_not_hold_us() {
    let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    let path = dir.path().join("s");
    let _listener = UnixListener::bind(&path).unwrap_or_else(|e| panic!("{e}"));
    let started = Instant::now();
    let mut waiting = Vec::new();
    let full = (0..10_000).find_map(|_| match ask(&path, b"?\n", SOON) {
        Ok(asked) => {
            waiting.push(asked);
            None
        }
        Err(error) => Some(error),
    });
    let error = full.unwrap_or_else(|| panic!("the queue never filled"));
    // macOS refuses such a connection as it does without a server.
    let refused = cfg!(target_os = "macos");
    assert!(matches!(&error, Error::Link(_)) && error.is_absence() == refused);
    assert!(started.elapsed() < Duration::from_secs(10));
}
