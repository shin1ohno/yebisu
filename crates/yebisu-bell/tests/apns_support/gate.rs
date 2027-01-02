//! Apple's rule for new connections: "when using an authentication token, APNs
//! allows only one stream until you post a request with a valid authentication
//! token". hyper's server has one fixed limit, so this stands in front of it,
//! names the limit one at first and raises it with the first answer.

use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{
        TcpListener, TcpStream,
        tcp::{OwnedReadHalf, OwnedWriteHalf},
    },
};

const PREFACE: usize = 24;
const HEADERS: u8 = 1;
const SETTINGS: u8 = 4;
const ACK: u8 = 1;
const MAX_CONCURRENT_STREAMS: u16 = 3;
/// What the limit is raised to.
pub const MANY: u32 = 100;

pub struct Gate {
    pub address: SocketAddr,
    too_many: Arc<AtomicUsize>,
}

impl Gate {
    pub async fn before(apple: SocketAddr) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let too_many = Arc::new(AtomicUsize::new(0));
        let counted = too_many.clone();
        tokio::spawn(async move {
            while let Ok((near, _)) = listener.accept().await {
                let far = TcpStream::connect(apple).await.unwrap();
                let open = Arc::new(AtomicBool::new(false));
                let (near_in, near_out) = near.into_split();
                let (far_in, far_out) = far.into_split();
                tokio::spawn(requests(near_in, far_out, open.clone(), counted.clone()));
                tokio::spawn(answers(far_in, near_out, open));
            }
        });
        Self { address, too_many }
    }

    /// Streams opened above the limit, which Apple would refuse.
    pub fn too_many(&self) -> usize {
        self.too_many.load(Ordering::SeqCst)
    }
}

struct Frame {
    head: [u8; 9],
    payload: Vec<u8>,
}

impl Frame {
    async fn read(from: &mut OwnedReadHalf) -> Option<Self> {
        let mut head = [0; 9];
        from.read_exact(&mut head).await.ok()?;
        let length = u32::from_be_bytes([0, head[0], head[1], head[2]]);
        let mut payload = vec![0; usize::try_from(length).unwrap()];
        from.read_exact(&mut payload).await.ok()?;
        Some(Self { head, payload })
    }

    fn limit(streams: u32) -> Self {
        let mut payload = MAX_CONCURRENT_STREAMS.to_be_bytes().to_vec();
        payload.extend(streams.to_be_bytes());
        Self {
            head: [0, 0, 6, SETTINGS, 0, 0, 0, 0, 0],
            payload,
        }
    }

    /// These settings, but with room for one stream.
    fn with_one_stream(&self) -> Self {
        let name = MAX_CONCURRENT_STREAMS.to_be_bytes();
        let others = self.payload.chunks(6).filter(|entry| entry[..2] != name);
        let payload = [others.collect::<Vec<_>>().concat(), Self::limit(1).payload].concat();
        let mut head = self.head;
        head[2] = u8::try_from(payload.len()).unwrap();
        Self { head, payload }
    }

    fn is(&self, kind: u8) -> bool {
        self.head[3] == kind
    }

    fn is_ack(&self) -> bool {
        self.is(SETTINGS) && self.head[4] & ACK != 0
    }

    async fn write(&self, to: &mut OwnedWriteHalf) -> Option<()> {
        let bytes = [self.head.as_slice(), &self.payload].concat();
        to.write_all(&bytes).await.ok()
    }
}

async fn requests(
    mut from: OwnedReadHalf,
    mut to: OwnedWriteHalf,
    open: Arc<AtomicBool>,
    too_many: Arc<AtomicUsize>,
) -> Option<()> {
    let mut preface = [0; PREFACE];
    from.read_exact(&mut preface).await.ok()?;
    to.write_all(&preface).await.ok()?;
    let (mut streams, mut acks) = (0, 0);
    loop {
        let frame = Frame::read(&mut from).await?;
        if frame.is(HEADERS) {
            streams += 1;
            if streams > 1 && !open.load(Ordering::SeqCst) {
                too_many.fetch_add(1, Ordering::SeqCst);
            }
        }
        if frame.is_ack() {
            acks += 1;
            // The server behind has sent its settings only once.
            if acks > 1 {
                continue;
            }
        }
        frame.write(&mut to).await?;
    }
}

async fn answers(
    mut from: OwnedReadHalf,
    mut to: OwnedWriteHalf,
    open: Arc<AtomicBool>,
) -> Option<()> {
    loop {
        let mut frame = Frame::read(&mut from).await?;
        let first_answer = frame.is(HEADERS) && !open.load(Ordering::SeqCst);
        if frame.is(SETTINGS) && !frame.is_ack() {
            frame = frame.with_one_stream();
        }
        if first_answer {
            open.store(true, Ordering::SeqCst);
        }
        frame.write(&mut to).await?;
        if first_answer {
            Frame::limit(MANY).write(&mut to).await?;
        }
    }
}
