//! Real PTY fixture bytes, private peer, and pinned fork emulator in one path.
use super::screen::Screen;
use crate::core_mock::Host;
use sheprd_backend::{
    Backend as _, ClientMouseKind, ClientMousePosition, ClientPaneInputEvent, Role, Size,
    Terminal as _, TerminalId,
};
use std::{
    process::Command,
    time::{Duration, Instant},
};

const ROWS: usize = 60_000;
const HISTORY: usize = 50_000;
const CAPTURE: &str = r#"
import fcntl, json, os, select, struct, subprocess, sys, tempfile, termios, time
from pathlib import Path
sys.path.insert(0, str(Path.cwd() / 'scripts/ios'))
from test_history_fixture import SCRIPT, control, wait_phase
cols, height = map(int, sys.argv[1:])
with tempfile.TemporaryDirectory() as root:
    master, slave = os.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', height, cols, 0, 0))
    receipt = Path(root) / 'fixture.json'
    process = subprocess.Popen([sys.executable, '-I', '-B', str(SCRIPT), 'run', '--run-id', 'run-1',
        '--receipt', str(receipt), '--columns', str(cols), '--rows', '60000', '--timeout', '300'],
        stdin=slave, stdout=slave, stderr=subprocess.PIPE, close_fds=True)
    os.close(slave)
    try:
        wait_phase(receipt, 'waiting', process)
        control(receipt, 1, 'init', 't1')
        wait_phase(receipt, 'ready', process)
        control(receipt, 2, 'fill')
        expected = 60000 * (cols - 1) + 59999 * 2
        data = bytearray()
        deadline = time.monotonic() + 180
        while len(data) < expected and time.monotonic() < deadline:
            if select.select([master], [], [], 0.1)[0]:
                data.extend(os.read(master, 65536))
        if len(data) != expected:
            raise RuntimeError(f'PTY byte count {len(data)} != {expected}')
        result = wait_phase(receipt, 'idle', process)
        control(receipt, 3, 'stop')
        if process.wait(timeout=10) != 0:
            raise RuntimeError(process.stderr.read().decode())
        sys.stdout.buffer.write(json.dumps({'emitted': result['emitted'], 'height': result['live_rows']}).encode() + b'\n')
        sys.stdout.buffer.write(data)
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()
        process.stderr.close()
        os.close(master)
"#;

fn valid_fixture(bytes: &[u8], cols: usize, emitted: usize) -> bool {
    if emitted != ROWS || bytes.len() != emitted * (cols - 1) + (emitted - 1) * 2 {
        return false;
    }
    bytes
        .split(|byte| *byte == b'\n')
        .enumerate()
        .all(|(i, line)| {
            let line = if i + 1 < emitted {
                line.strip_suffix(b"\r").unwrap_or_default()
            } else {
                line
            };
            let marker = format!("t1:{i:07}");
            line.len() == cols - 1
                && line.starts_with(marker.as_bytes())
                && line[marker.len()..].iter().all(|byte| *byte == b' ')
        })
}

fn row(screen: &Screen, row: usize, cols: usize) -> String {
    screen
        .frame
        .as_ref()
        .map(|frame| {
            frame
                .cells
                .iter()
                .skip(row * cols)
                .take(10)
                .map(|cell| cell.symbol.as_str())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn exact_pty_bytes_are_retained_by_the_fork_backend() -> crate::Result<()> {
    for (cols, height) in [(120_usize, 24_usize), (200, 40), (120, 65)] {
        eprintln!("PTY backend case columns={cols} height={height}");
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let output = Command::new("python3")
            .args([
                "-I",
                "-B",
                "-c",
                CAPTURE,
                &cols.to_string(),
                &height.to_string(),
            ])
            .current_dir(root)
            .output()
            .map_err(|_| crate::Error::HistoryObservation("PTY capture could not start"))?;
        assert!(
            output.status.success(),
            "PTY capture failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let split = output
            .stdout
            .iter()
            .position(|byte| *byte == b'\n')
            .ok_or(crate::Error::HistoryObservation("missing PTY receipt"))?;
        let receipt: serde_json::Value = serde_json::from_slice(&output.stdout[..split])
            .map_err(|_| crate::Error::HistoryObservation("invalid PTY receipt"))?;
        let bytes = &output.stdout[split + 1..];
        assert_eq!(receipt["height"].as_u64(), Some(height as u64));
        assert_eq!(receipt["emitted"].as_u64(), Some(ROWS as u64));
        assert!(valid_fixture(bytes, cols, ROWS));
        assert!(
            !valid_fixture(&bytes[..bytes.len() - 1], cols, ROWS),
            "truncation must fail the exact-stream check"
        );

        let host = Host::default();
        host.history().enable(100_000);
        let (backend, _) = host.recorded(false)?;
        let mut terminal = backend.attach(
            &TerminalId::new("t1")?,
            Size::new(cols as u16, height as u16)?,
            Role::Active,
        )?;
        let mut screen = Screen::default();
        let deadline = Instant::now() + Duration::from_secs(360);
        // attach() holds the store lock through its mailbox cleanup, so seeing
        // its record proves the peer will not discard the captured live output.
        while host.history().attaches("t1").is_empty() {
            for update in terminal.next(Duration::from_millis(5))? {
                screen.apply(update);
            }
            if Instant::now() >= deadline {
                return Err(crate::Error::HistoryObservation(
                    "PTY initial paint timed out",
                ));
            }
        }
        let mut sent = 0;
        // The private peer does not implement the real core's credit window.
        // Wait for each batch to be rendered before sending more of the exact stream.
        for last in (1_000..=ROWS).step_by(1_000) {
            let end = (last - 1) * (cols + 1) + cols - 1;
            host.history().deliver_fixture("t1", &bytes[sent..end]);
            sent = end;
            let batch_deadline = Instant::now() + Duration::from_secs(30);
            loop {
                for update in terminal.next(Duration::from_millis(5))? {
                    screen.apply(update);
                }
                if row(&screen, height - 1, cols) == format!("t1:{:07}", last - 1) {
                    break;
                }
                if Instant::now() >= deadline || Instant::now() >= batch_deadline {
                    eprintln!(
                        "PTY batch columns={cols} height={height} last={last}: bottom={:?} scroll={:?}",
                        row(&screen, height - 1, cols),
                        screen.scroll
                    );
                    return Err(crate::Error::HistoryObservation(
                        "PTY backend fill timed out",
                    ));
                }
            }
        }
        assert_eq!(sent, bytes.len());
        terminal.input(&ClientPaneInputEvent::Mouse {
            kind: ClientMouseKind::ScrollUp,
            position: ClientMousePosition::Cell { column: 0, row: 0 },
            geometry: None,
            modifiers: 0,
            lines: u16::MAX,
        })?;
        loop {
            for update in terminal.next(Duration::from_millis(5))? {
                screen.apply(update);
            }
            if screen
                .scroll
                .is_some_and(|position| position.offset == HISTORY)
                && row(&screen, 0, cols) == format!("t1:{:07}", ROWS - HISTORY - height)
            {
                break;
            }
            if Instant::now() >= deadline {
                return Err(crate::Error::HistoryObservation(
                    "PTY retained boundary timed out",
                ));
            }
        }
        assert_eq!(
            screen.scroll.map(|position| position.history),
            Some(HISTORY)
        );
        let observed_history = screen
            .scroll
            .ok_or(crate::Error::HistoryObservation("missing retained count"))?
            .history;
        assert_eq!(observed_history + height, ROWS - (ROWS - HISTORY - height));
    }
    Ok(())
}
