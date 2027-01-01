//! The program's side of `control.sock`.

use super::{Checked, MAX_REQUEST, Reply, Request, SOCKET, Verdict};
use crate::{
    Error, Result,
    auth::Stage,
    descriptors::is_short,
    link::CODE_LIFETIME,
    paths,
    paths::StateDir,
    serve::{Outpost, Program},
};
use std::{fs, io, os::unix::fs::PermissionsExt as _, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader},
    net::{
        UnixListener, UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
    sync::{Mutex, watch},
    task::JoinSet,
    time::timeout,
};

mod satellite;

/// Commands at once. A person starts one or two.
const COMMANDS: usize = 16;
/// A command says at once what it wants, and reads its replies.
const PROMPTLY: Duration = Duration::from_secs(5);
/// After an error of `accept`, such as too many open files.
const PAUSE: Duration = Duration::from_millis(100);
const FAILURES: u32 = 50;

/// The bound socket.
pub(crate) struct Socket(UnixListener);

/// What a command can reach here.
#[derive(Clone)]
pub(crate) enum Side {
    Hub(Arc<Program>),
    Satellite(Arc<Outpost>),
}

struct Shared {
    side: Side,
    /// What only one command can have at a time.
    pairing: Mutex<()>,
    linking: Mutex<()>,
    testing: Mutex<()>,
}

impl Socket {
    /// Binds the socket. The caller holds the lock of the record, so a socket
    /// that is already there was left behind by a run that is over.
    pub(crate) async fn bind(state: &StateDir) -> Result<Self> {
        let path = state.path().join(SOCKET);
        match tokio::fs::remove_file(&path).await {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(paths::failed("remove", &path)(error));
            }
            _ => {}
        }
        let listener = UnixListener::bind(&path).map_err(paths::failed("listen on", &path))?;
        // The directory is private, so nobody saw it with a wider mode.
        tokio::fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
            .await
            .map_err(paths::failed("protect", &path))?;
        Ok(Self(listener))
    }

    /// Serves commands until it is dropped.
    pub(crate) async fn serve(self, side: Side) -> Result<()> {
        let shared = Arc::new(Shared {
            side,
            pairing: Mutex::default(),
            linking: Mutex::default(),
            testing: Mutex::default(),
        });
        let mut commands = JoinSet::new();
        let mut failures = 0;
        loop {
            while commands.len() >= COMMANDS {
                commands.join_next().await;
            }
            while commands.try_join_next().is_some() {}
            match self.0.accept().await {
                Ok((stream, _)) => {
                    failures = 0;
                    commands.spawn(serve(shared.clone(), stream));
                }
                Err(error) if is_short(&error) => tokio::time::sleep(PAUSE).await,
                Err(_) if failures < FAILURES => {
                    failures += 1;
                    tokio::time::sleep(PAUSE).await;
                }
                Err(_) => return Err(Error::Stopped("the control socket")),
            }
        }
    }
}

/// One command's connection.
struct Talk {
    input: BufReader<OwnedReadHalf>,
    output: OwnedWriteHalf,
}

impl Talk {
    async fn say(&mut self, reply: &Reply) -> Result<()> {
        let mut line = serde_json::to_vec(reply).map_err(|_| Error::Stopped("the command"))?;
        line.push(b'\n');
        match timeout(PROMPTLY, self.output.write_all(&line)).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(_)) | Err(_) => Err(Error::Stopped("the command")),
        }
    }

    /// The next line; an error when the command has left.
    async fn line(&mut self) -> Result<Vec<u8>> {
        let mut line = Vec::new();
        let most = u64::try_from(MAX_REQUEST).unwrap_or(u64::MAX);
        let mut input = (&mut self.input).take(most);
        match input.read_until(b'\n', &mut line).await {
            Ok(_) if line.last() == Some(&b'\n') => Ok(line),
            Ok(_) | Err(_) => Err(Error::Stopped("the command")),
        }
    }

    /// Resolves when the command has left. It says nothing while it waits.
    async fn left(&mut self) {
        while self.line().await.is_ok() {}
    }
}

async fn serve(shared: Arc<Shared>, stream: UnixStream) {
    let (input, output) = stream.into_split();
    let mut talk = Talk {
        input: BufReader::new(input),
        output,
    };
    let Ok(Ok(line)) = timeout(PROMPTLY, talk.line()).await else {
        return;
    };
    let done = match serde_json::from_slice(&line) {
        Ok(request) => match &shared.side {
            Side::Hub(program) => answer(&shared, program, &mut talk, request).await,
            Side::Satellite(outpost) => {
                satellite::answer(&shared, outpost, &mut talk, request).await
            }
        },
        // Another version of this program is still running.
        Err(_) => Err(Error::Unsupported(
            "the running yebisu-bell does not know this command; restart it",
        )),
    };
    if let Err(error) = done {
        let error = error.to_string();
        // Whoever has left does not need it.
        let _ = talk.say(&Reply::Failed { error }).await;
    }
}

async fn answer(
    shared: &Shared,
    program: &Program,
    talk: &mut Talk,
    request: Request,
) -> Result<()> {
    match request {
        Request::Status => talk.say(&Reply::Status(Box::new(program.status()))).await,
        Request::Devices => {
            let (devices, unfinished) = (program.listed(), program.devices.unfinished());
            let reply = Reply::Devices {
                devices,
                unfinished,
            };
            talk.say(&reply).await
        }
        Request::Revoke { device } => {
            let revoked = program.revoke(&device).await?;
            talk.say(&Reply::Revoked(revoked)).await
        }
        Request::Pair { address } => {
            let _only = shared
                .pairing
                .try_lock()
                .map_err(|_| Error::Refused("another pairing is open"))?;
            let paired = pair(program, talk, address.as_deref()).await;
            if paired.is_err() {
                // Also when the command was interrupted: nobody would see who
                // uses the code.
                program.server.deny();
            }
            paired
        }
        Request::AskTest => {
            let _only = shared
                .testing
                .try_lock()
                .map_err(|_| Error::Refused("another test question is open"))?;
            let asked = program.ask_test().await?;
            let question = asked.question;
            talk.say(&Reply::Asked { question }).await?;
            let told = tokio::select! {
                told = program.test_over(asked) => told?,
                () = talk.left() => return Ok(()),
            };
            talk.say(&Reply::TestOver(told)).await
        }
        Request::ApnsCheck => {
            let sender = program.sender.as_ref().ok_or(Error::Unsupported(
                "the running yebisu-bell has no usable push key; see `yebisu-bell status`",
            ))?;
            let reply = sender.check(program.clock.wall_ms() / 1_000).await?;
            talk.say(&Reply::Apns(Checked::new(sender, reply))).await
        }
        Request::LinkNew => {
            let _only = shared
                .linking
                .try_lock()
                .map_err(|_| Error::Refused("another join code is open"))?;
            let linked = link_new(program, talk).await;
            program.book.close();
            linked
        }
        Request::Links => {
            let links = program.linked();
            talk.say(&Reply::Links { links }).await
        }
        Request::Unlink { host } => {
            program.unlink(host).await?;
            talk.say(&Reply::Unlinked {}).await
        }
        Request::Join { .. } | Request::Leave | Request::Accept { .. } => {
            Err(Error::Refused("this host is a hub, not a satellite"))
        }
    }
}

/// From the join code on the screen to a linked host.
async fn link_new(program: &Program, talk: &mut Talk) -> Result<()> {
    let code = program.join_code()?;
    let mut joined = program.book.joined();
    let lifetime_ms = crate::origin::task::millis(CODE_LIFETIME);
    talk.say(&Reply::JoinCode {
        code,
        lifetime_ms,
        only_local: program.is_only_local(),
    })
    .await?;
    let used = async {
        let used = joined.wait_for(Option::is_some).await;
        used.map_err(|_| Error::Stopped("the join code"))
            .map(|used| used.clone())
    };
    let used = tokio::select! {
        used = timeout(CODE_LIFETIME, used) => {
            used.map_err(|_| Error::Refused("nobody used the code in time; start again"))??
        }
        () = talk.left() => return Err(Error::Stopped("the command")),
    };
    let used = used.ok_or(Error::Stopped("the join code"))?;
    let (host, name) = (used.host, used.name);
    talk.say(&Reply::Linked { host, name }).await
}

/// From the code on the screen to a paired device.
async fn pair(program: &Program, talk: &mut Talk, address: Option<&str>) -> Result<()> {
    let code = program.server.start_pairing(address)?;
    // After the start, so an earlier pairing's end is not taken for this one's.
    let mut stage = program.server.pairing();
    talk.say(&Reply::Code {
        link: code.link,
        qr: code.qr,
        address: code.address,
        lifetime_ms: code.lifetime_ms,
    })
    .await?;
    let claimed = tokio::select! {
        claimed = next(&mut stage, |stage| *stage != Stage::Open) => claimed?,
        () = talk.left() => return Err(Error::Stopped("the command")),
    };
    let Stage::Claimed { name, kind, .. } = claimed else {
        return Err(ended(&claimed));
    };
    let kind = kind.name().to_owned();
    talk.say(&Reply::Claimed { name, kind }).await?;
    let line = tokio::select! {
        line = talk.line() => line?,
        over = next(&mut stage, |stage| !matches!(stage, Stage::Claimed { .. })) => {
            return Err(ended(&over?));
        }
    };
    // Anything that is not digits is a no.
    let verdict = serde_json::from_slice(&line).unwrap_or(Verdict::No);
    let Verdict::Digits(digits) = verdict else {
        return Err(ended(&Stage::Denied));
    };
    let device = program.server.approve(&digits).await?;
    talk.say(&Reply::Paired { device }).await
}

async fn next(
    stage: &mut watch::Receiver<Stage>,
    wanted: impl FnMut(&Stage) -> bool,
) -> Result<Stage> {
    let stage = stage.wait_for(wanted).await;
    stage
        .map(|stage| stage.clone())
        .map_err(|_| Error::Stopped("the pairing"))
}

fn ended(stage: &Stage) -> Error {
    Error::Refused(match stage {
        Stage::Denied => "the pairing was denied",
        Stage::Expired => "nobody finished the pairing in time; start again",
        Stage::Closed | Stage::Open | Stage::Claimed { .. } | Stage::Approved(_) => {
            "the pairing was closed"
        }
    })
}
