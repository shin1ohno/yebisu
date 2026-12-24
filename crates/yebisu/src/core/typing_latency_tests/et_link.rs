//! The probe's ET carrier: the app's dial, client and stream against
//! `yebisu-et`'s fake etserver on localhost, whose terminal is a real
//! `hc connect`. A key is on the wire when the server's socket has it, and an
//! echo when the server starts to write it.
#[path = "../../../../yebisu-et/tests/support/fake_server.rs"]
mod fake_server;

use super::{Connect, Proxy, Seen, Tap, clone, hc, probe};
use crate::{
    core::{
        Backend,
        fake_core::{FakeCore, SOON},
        space_fleet::Fleet,
    },
    et::{
        client::CLIENT,
        destination::{Destination, HostEt, Limit},
        registry,
        seam::{Duplex, Plan, Start, Started},
        test_support::FakeRevisions,
        transport::{Dialed, Env, Host, dial},
    },
};
pub(super) use fake_server::Served;
use fake_server::{CLIENT_ID, Control, FakeServer, PASSKEY};
use sheprd_core_client::{frame::Kind, wire::Attach};
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4},
    os::unix::net::UnixStream,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::Ordering,
        mpsc::{Receiver, channel},
    },
    time::{Duration, Instant},
};

const TARGET: &str = "typing-latency-et@invalid.test";
/// How often the probe looks at the server for what a socket would tell it.
const LOOK: Duration = Duration::from_micros(50);

/// The app's client, dialing the fake server whatever the plan resolved.
struct To(SocketAddrV4);

impl Start for To {
    fn start(&self, plan: Plan) -> crate::Result<Started> {
        CLIENT.start(Plan {
            address: self.0,
            ..plan
        })
    }
}

/// The bootstrap channel: etterminal's one line.
struct Etterminal(io::Cursor<Vec<u8>>);

impl Read for Etterminal {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.0.read(bytes)
    }
}

impl Write for Etterminal {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Proxy {
    /// Over ET, through everything a dial over ET goes through.
    pub(super) fn et(fleet: &Fleet) -> (Self, Connect) {
        let (child, far) = hc(fleet);
        let ends = vec![clone(&far)];
        let (served, up, down, connect) = serve(far);
        let proxy = Self {
            child,
            up,
            down,
            ends,
            _etserver: Some(served),
        };
        (proxy, connect)
    }
}

/// A fake etserver whose terminal is `far`, what crosses it either way, and
/// the dial of a session on it.
fn serve(far: UnixStream) -> (Served, Receiver<Seen>, Receiver<Seen>, Connect) {
    let mut fake = FakeServer::new().unwrap_or_else(|e| panic!("etserver: {e}"));
    fake.echo = false;
    let served = fake_server::serve(fake).unwrap_or_else(|e| panic!("etserver: {e}"));
    let SocketAddr::V4(address) = served.address else {
        panic!("not an IPv4 address");
    };
    let ((sent, up), (received, down)) = (channel(), channel());
    pump_up(Ends::of(&served), clone(&far), Tap::new(sent));
    pump_down(Ends::of(&served), far, Tap::new(received));
    (served, up, down, Box::new(move || connect(address)))
}

/// What a pump needs of the server, which ends without it.
struct Ends {
    server: Arc<Mutex<FakeServer>>,
    control: Arc<Control>,
}

impl Ends {
    fn of(served: &Served) -> Self {
        Self {
            server: Arc::clone(&served.server),
            control: Arc::clone(&served.control),
        }
    }

    fn server(&self) -> MutexGuard<'_, FakeServer> {
        self.server.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What the client sent, to its terminal's program, until KILL_SESSION.
fn pump_up(ends: Ends, mut far: UnixStream, mut tap: Tap) {
    probe("probe-up", move || {
        while !ends.control.stop.load(Ordering::SeqCst) {
            let (input, killed) = {
                let mut fake = ends.server();
                (std::mem::take(&mut fake.input), fake.killed)
            };
            let at = ends.control.arrived.lock().ok().and_then(|at| *at);
            if !input.is_empty() {
                if far.write_all(&input).is_err() {
                    return;
                }
                tap.pass(at.unwrap_or_else(Instant::now), &input);
            } else if killed {
                let _ = far.shutdown(Shutdown::Both);
                return;
            } else {
                std::thread::sleep(LOOK);
            }
        }
    });
}

/// What the program printed, to the client.
fn pump_down(ends: Ends, mut far: UnixStream, mut tap: Tap) {
    probe("probe-down", move || {
        let mut buffer = vec![0; 64 << 10];
        while let Ok(count) = far.read(&mut buffer) {
            let given = Instant::now();
            if count == 0 || ends.server().send_stdout(&buffer[..count]).is_err() {
                return;
            }
            // The fake writes once its own read timed out, 5 ms at most.
            let wrote = || ends.control.wrote.lock().ok().and_then(|at| *at);
            while wrote().is_none_or(|at| at < given) && given.elapsed() < Duration::from_secs(1) {
                std::thread::sleep(LOOK);
            }
            tap.pass(wrote().unwrap_or(given), &buffer[..count]);
        }
    });
}

fn connect(address: SocketAddrV4) -> crate::Result<Backend> {
    let destination = Destination::parse("etserver.example.ts.net")
        .map_err(|error| crate::Error::Ssh(format!("{error:?}")))?;
    let host = Host {
        target: TARGET,
        et: Some(HostEt::at(destination, Limit::default())),
        epoch: registry::epoch(TARGET),
        jumps: false,
        history_qa: false,
    };
    let env = Env {
        client: Some(&To(address)),
        resolve: &|_| Ok(vec![SocketAddr::from((Ipv4Addr::new(100, 64, 0, 9), 2022))]),
        revisions: Some((1, 1)),
        current: FakeRevisions::new((1, 1)).reader(),
    };
    let line = [&b"IDPASSKEY:"[..], CLIENT_ID, b"/", PASSKEY, b"\n"].concat();
    let bootstrap =
        Box::new(move |_: &str| Ok(Box::new(Etterminal(io::Cursor::new(line))) as Box<dyn Duplex>));
    let dialed = dial(&host, "hc connect", env, bootstrap, || {
        Err::<(), _>(crate::Error::Ssh("the probe dials ET only".into()))
    })?;
    match dialed {
        Dialed::Et(stream) => Backend::over_et(stream),
        Dialed::Ssh(()) => Err(crate::Error::Ssh("the dial chose SSH".into())),
    }
}

/// Every call, key and size reaches the core over ET without waiting for the
/// second a read of its stream lasts that nobody ended, and so does the end.
#[test]
fn nothing_over_et_waits_for_the_end_of_a_read() {
    const ROUNDS: usize = 40;
    let (far, core) = FakeCore::pair();
    let (_served, _up, _down, connect) = serve(far);
    let backend = connect().unwrap_or_else(|e| panic!("dial: {e}"));
    let attach = Attach {
        cols: 80,
        rows: 24,
        terminal: "t1",
        ..Attach::default()
    };
    let attachment = backend.open(&attach).unwrap_or_else(|e| panic!("{e}"));
    let started = Instant::now();
    for round in 0..ROUNDS {
        assert!(backend.list(false).is_ok());
        assert!(attachment.write(b"k").is_ok());
        assert_eq!(core.stream(Kind::Data).1.payload, b"k");
        core.send(core.channel(), Kind::Data, b"output");
        let read = attachment.read(SOON);
        assert_eq!(read.ok().map(|chunk| chunk.bytes), Some(b"output".to_vec()));
        assert_eq!(core.stream(Kind::Credit).1.payload, 6_u32.to_le_bytes());
        assert!(attachment.resize(80, 24 + round as u16).is_ok());
        let _ = core.stream(Kind::Resize);
    }
    // Four waits a round; one of a whole second in each would take 40 s.
    assert!(started.elapsed() < SOON, "{:?}", started.elapsed());
    drop(attachment);
    let _ = core.stream(Kind::Close);
    drop(backend);
    core.ended();
}
