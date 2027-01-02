use crate::wire::frame::Frame;

/// Random numbers that depend only on the seed, on every machine and with
/// every version of every library: SHA-256 over the seed and a counter.
pub struct Rng {
    seed: String,
    stream: u64,
    counter: u64,
    ready: Vec<u8>,
}

impl Rng {
    /// Different streams of one seed are independent.
    pub fn new(seed: &str, stream: u64) -> Self {
        Self {
            seed: seed.to_owned(),
            stream,
            counter: 0,
            ready: Vec::new(),
        }
    }

    fn next(&mut self) -> u64 {
        if self.ready.len() < 8 {
            let block = Frame::new("yebisu-bell-trial-rng-v1")
                .text(&self.seed)
                .u64(self.stream)
                .u64(self.counter)
                .sha256();
            self.counter += 1;
            self.ready = block.to_vec();
        }
        let rest = self.ready.split_off(8);
        let bytes = std::mem::replace(&mut self.ready, rest);
        bytes
            .iter()
            .fold(0, |sum, byte| sum << 8 | u64::from(*byte))
    }

    /// 0 up to `end`, without `end`; 0 when `end` is 0. The bias of the plain
    /// remainder is far below anything a schedule could show.
    pub fn below(&mut self, end: usize) -> usize {
        let end = u64::try_from(end).unwrap_or(u64::MAX).max(1);
        usize::try_from(self.next() % end).unwrap_or_default()
    }

    pub fn between(&mut self, from: i64, to: i64) -> i64 {
        let width = usize::try_from(to.saturating_sub(from)).unwrap_or_default();
        from + i64::try_from(self.below(width + 1)).unwrap_or_default()
    }

    pub fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        if items.is_empty() {
            None
        } else {
            items.get(self.below(items.len()))
        }
    }
}
