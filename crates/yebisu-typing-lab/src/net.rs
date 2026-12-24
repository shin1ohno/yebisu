//! The simulated network: ordered streams (TCP) with delay, jitter, loss and
//! stalls. All times are microseconds. Every random number comes from the
//! profile's seed, so a run repeats exactly.

use crate::{Error, Result};

/// The names `--net all` stands for.
pub const ALL: [&str; 12] = [
    "rtt50",
    "rtt100",
    "rtt200",
    "rtt400",
    "rtt50-lossy",
    "rtt100-lossy",
    "rtt200-lossy",
    "rtt400-lossy",
    "rtt50-stall",
    "rtt100-stall",
    "rtt200-stall",
    "rtt400-stall",
];

/// Linux's shortest retransmission timeout, added to the round trip.
const RETRANSMIT: u64 = 200_000;

/// SplitMix64: small, seeded, the same on every host.
#[derive(Clone, Debug)]
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Another stream for `purpose`, independent of this one.
    pub fn stream(seed: u64, purpose: &str) -> Self {
        // FNV-1a, so that a name gives the same numbers on every host.
        let hash = purpose
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            });
        Self(seed ^ hash)
    }

    pub fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    /// In [0, 1).
    pub fn unit(&mut self) -> f64 {
        (self.bits() >> 11) as f64 / (1_u64 << 53) as f64
    }

    /// Normal with mean 0 and deviation 1 (Box-Muller).
    pub fn normal(&mut self) -> f64 {
        let radius = (-2.0 * (1.0 - self.unit()).ln()).sqrt();
        radius * (std::f64::consts::TAU * self.unit()).cos()
    }

    /// Uniform in [low, high].
    pub fn between(&mut self, low: u64, high: u64) -> u64 {
        low + (self.unit() * (high.saturating_sub(low) + 1) as f64) as u64
    }

    /// Exponential with this mean, cut at five times the mean.
    fn tail(&mut self, mean: u64) -> u64 {
        let mean = mean as f64;
        (-(1.0 - self.unit()).ln() * mean).min(5.0 * mean) as u64
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stalls {
    /// Time from the end of one stall to the next.
    pub apart: (u64, u64),
    pub length: (u64, u64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub name: String,
    /// The round trip of an undisturbed packet.
    pub rtt: u64,
    /// Mean extra delay of a packet.
    pub jitter: u64,
    /// The share of packets that are lost and sent again.
    pub loss: f64,
    pub stalls: Option<Stalls>,
    pub seed: u64,
}

impl Profile {
    /// `rtt<ms>`, `rtt<ms>-lossy` or `rtt<ms>-stall`, each with an optional
    /// `@<seed>`.
    pub fn parse(name: &str) -> Result<Self> {
        let unknown = || {
            Error::Usage(format!(
                "unknown network {name:?}: rtt<ms>[-lossy|-stall][@seed]"
            ))
        };
        let (body, seed) = name.split_once('@').unwrap_or((name, "1"));
        let seed = seed.parse().map_err(|_| unknown())?;
        let body = body.strip_prefix("rtt").ok_or_else(unknown)?;
        let (rtt, kind) = body.split_once('-').unwrap_or((body, ""));
        let rtt = rtt.parse::<u32>().map_err(|_| unknown())?;
        let rtt = u64::from(rtt) * 1000;
        let clean = Self {
            name: name.to_owned(),
            rtt,
            jitter: 0,
            loss: 0.0,
            stalls: None,
            seed,
        };
        Ok(match kind {
            "" => clean,
            "lossy" => Self {
                jitter: 2_000 + rtt / 20,
                loss: 0.01,
                ..clean
            },
            "stall" => Self {
                jitter: 1_000 + rtt / 40,
                stalls: Some(Stalls {
                    apart: (8_000_000, 20_000_000),
                    length: (1_000_000, 3_000_000),
                }),
                ..clean
            },
            _ => return Err(unknown()),
        })
    }

    pub fn list(names: &str) -> Result<Vec<Self>> {
        if names == "all" {
            return ALL.into_iter().map(Self::parse).collect();
        }
        names.split(',').map(Self::parse).collect()
    }

    pub fn one_way(&self) -> u64 {
        self.rtt / 2
    }
}

/// One direction of a connection.
#[derive(Clone, Debug)]
pub struct Link {
    profile: Profile,
    random: Random,
    base: u64,
    /// When the packet before this one arrived.
    last: u64,
    /// The stall now or next.
    stall: Option<(u64, u64)>,
}

impl Link {
    /// The server's output. `session` keeps two recordings from getting the
    /// same luck.
    pub fn down(profile: &Profile, session: &str) -> Self {
        Self::new(profile, &format!("down/{session}"), profile.one_way())
    }

    /// Only what a bad network adds to the delay of the user's keys: the
    /// recorder holds keys back by it, so that the program sees the bursts.
    pub fn uplink_extra(profile: &Profile, session: &str) -> Self {
        Self::new(profile, &format!("up/{session}"), 0)
    }

    fn new(profile: &Profile, purpose: &str, base: u64) -> Self {
        let mut link = Self {
            profile: profile.clone(),
            random: Random::stream(profile.seed, purpose),
            base,
            last: 0,
            stall: None,
        };
        link.stall = link.next_stall(0);
        link
    }

    fn next_stall(&mut self, after: u64) -> Option<(u64, u64)> {
        let Stalls { apart, length } = self.profile.stalls?;
        let start = after + self.random.between(apart.0, apart.1);
        Some((start, start + self.random.between(length.0, length.1)))
    }

    /// When a packet sent at `sent` arrives. A late packet holds back all
    /// later ones; packets must be given in the order they are sent.
    pub fn deliver(&mut self, sent: u64) -> u64 {
        let mut arrival = sent + self.base;
        if self.profile.jitter > 0 {
            arrival += self.random.tail(self.profile.jitter);
        }
        if self.profile.loss > 0.0 {
            while self.random.unit() < self.profile.loss {
                arrival += self.profile.rtt + RETRANSMIT;
            }
        }
        while let Some((start, end)) = self.stall {
            if arrival < start {
                break;
            }
            if arrival < end {
                arrival = end;
                break;
            }
            self.stall = self.next_stall(end);
        }
        self.last = self.last.max(arrival);
        self.last
    }
}

/// An added delay: a fixed part and independent uniform waits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Delay {
    pub fixed: u64,
    pub waits: [u64; 2],
}

impl Delay {
    fn fixed(fixed: u64) -> Self {
        Self {
            fixed,
            waits: [0, 0],
        }
    }

    pub fn sample(&self, random: &mut Random) -> u64 {
        self.waits
            .iter()
            .filter(|&&wait| wait > 0)
            .fold(self.fixed, |sum, &wait| sum + random.between(0, wait))
    }
}

/// What the app itself adds on each path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub name: String,
    /// From the key press until it is sent (and the engine is told).
    pub key: Delay,
    /// From a frame's arrival until the engine and the view have it.
    pub frame: Delay,
    /// From a change of the view until it is on the display.
    pub draw: u64,
}

/// One frame at 120 Hz.
const REFRESH: u64 = 8_333;

impl App {
    /// `new`, `old`, or `<key ms>,<frame ms>[,<draw ms>]`.
    pub fn parse(name: &str) -> Result<Self> {
        let app = |key, frame, draw| Self {
            name: name.to_owned(),
            key,
            frame,
            draw,
        };
        Ok(match name {
            "new" => app(Delay::default(), Delay::default(), REFRESH),
            // The released app polls: the key waits for the worker's turn and
            // its socket read, the frame for the 33 ms view poll.
            "old" => app(
                Delay {
                    fixed: 0,
                    waits: [8_000, 10_000],
                },
                Delay {
                    fixed: 0,
                    waits: [33_000, 0],
                },
                REFRESH,
            ),
            _ => {
                let parts = name
                    .split(',')
                    .map(|part| {
                        part.trim()
                            .parse::<f64>()
                            .ok()
                            .filter(|ms| (0.0..=10_000.0).contains(ms))
                            .map(|ms| (ms * 1000.0) as u64)
                    })
                    .collect::<Option<Vec<_>>>();
                match parts.as_deref() {
                    Some([key, frame]) => app(Delay::fixed(*key), Delay::fixed(*frame), REFRESH),
                    Some([key, frame, draw]) => {
                        app(Delay::fixed(*key), Delay::fixed(*frame), *draw)
                    }
                    _ => {
                        return Err(Error::Usage(format!(
                            "unknown app {name:?}: new, old or <key ms>,<frame ms>[,<draw ms>]"
                        )));
                    }
                }
            }
        })
    }
}

#[cfg(test)]
#[path = "net_tests.rs"]
mod tests;
