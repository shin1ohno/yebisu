//! Secrets typed before, at and after prompts that do not echo, in random
//! order over random networks: not one character of them may be drawn.
use super::*;
use crate::Named;
use world::{Act, Fate, News, Random, Shot, World, control, hint, named, text};

/// What the sessions held.
#[derive(Clone, Copy, Debug, Default)]
struct Tally {
    /// Characters of secrets.
    secrets: usize,
    /// Characters a line editor showed.
    shown: usize,
    /// Of all keys, those that were drawn at once.
    drawn: usize,
}

const PROMPTS: [&str; 7] = [
    "$ ",
    "lab@ipad:~/demo$ ",
    "❯ ",
    "> ",
    "~/demo> ",
    "root@vm ~# ",
    "(main) lab% ",
];
const QUESTIONS: [&str; 12] = [
    "",
    "Password: ",
    "[sudo] password for lab: ",
    "Enter PIN",
    "Enter it: ",
    "> ",
    "token> ",
    "read> ",
    "User password? ",
    "Passphrase for user name: ",
    "(yes/no) ",
    "❯ ",
];
const COMMANDS: [&str; 6] = ["ls", "sudo ls", "read -s x", "ssh host", "ask >", "passwd"];
const SECRETS: [&str; 7] = [
    "sudols", "hunter2", "Password", "*●p*s", "NIP", "$ > $", "it: d: ",
];
/// Sessions from here on are behind ssh.
const REMOTE: u64 = 1_000_000;
const ASKERS: [&str; 6] = ["bash", "python3", "sudo", "ask", "cat", "gum"];

struct Typed {
    /// Microseconds since the key before it.
    gap: u64,
    key: Key,
    secret: bool,
}

/// A user's keys and what the commands do that they start.
fn typing(random: &mut Random, prompt: &'static str, remote: bool) -> (Vec<Typed>, Vec<Vec<Act>>) {
    let (mut keys, mut commands) = (Vec::new(), Vec::new());
    let pace = 30_000 + random.below(220_000);
    let mut push = |gap: u64, key: Key, secret: bool| keys.push(Typed { gap, key, secret });
    let gap = |random: &mut Random| pace / 2 + random.below(pace);
    for round in 0..6 {
        let command = random.pick(&COMMANDS);
        for c in command.chars() {
            push(gap(random), text(c), false);
        }
        match random.below(12) {
            0 => push(gap(random), named(Named::Tab), false),
            1 => push(gap(random), control('l'), false),
            2 => push(gap(random), named(Named::Backspace), false),
            _ => {}
        }
        push(gap(random), named(Named::Enter), false);
        if round == 0 || random.one_in(4) {
            commands.push(vec![Act::Print("one\r\ntwo\r\n")]);
            push(random.below(1_500_000), named(Named::Enter), false);
            continue;
        }
        let mut acts = Vec::new();
        if random.one_in(3) {
            let said = ["Connecting... ", "wait\r\n", "Name: ", "$ "];
            acts.push(Act::Print(random.pick(&said)));
        }
        if random.one_in(2) {
            acts.push(Act::Wait(random.below(2_500_000)));
        }
        if random.one_in(6) {
            acts.push(Act::Read("User name: "));
            push(random.below(900_000), text('b'), false);
            push(gap(random), text('o'), false);
            push(gap(random), named(Named::Enter), false);
        }
        let lost = remote && random.one_in(2);
        if lost {
            acts.push(Act::Lose);
            acts.push(Act::Wait(random.below(1_500_000)));
        }
        for _ in 0..=random.below(3) {
            let mut asked = question(random, prompt);
            if let Act::Ask { bracketed, .. } = &mut asked {
                *bracketed |= lost;
            }
            acts.push(asked);
            if random.one_in(3) {
                acts.push(Act::Print("Sorry, try again.\r\n"));
                acts.push(Act::Wait(random.below(1_500_000)));
            }
            let mut wait = random.pick(&[0, 200_000, 900_000, 2_600_000]);
            wait = random.below(wait);
            for c in random.pick(&SECRETS).chars() {
                push(wait + gap(random), text(c), true);
                wait = 0;
                if random.one_in(12) {
                    push(gap(random), named(Named::Backspace), true);
                }
            }
            if !random.one_in(12) {
                push(gap(random), named(Named::Enter), true);
            }
        }
        commands.push(acts);
        if random.one_in(3) {
            push(random.below(2_000_000), control('c'), false);
        }
        push(random.below(3_000_000), named(Named::Enter), false);
    }
    (keys, commands)
}

fn question(random: &mut Random, prompt: &'static str) -> Act {
    let mut question = random.pick(&QUESTIONS);
    if random.one_in(8) {
        question = prompt;
    }
    // Forms read with bracketed paste on, and so does `read -es`.
    let bracketed = random.one_in(10);
    let mask = random.pick(&[None, None, None, Some('*'), Some('●')]);
    Act::Ask {
        prompt: question,
        mask,
        flush: random.one_in(2),
        late: if random.one_in(5) {
            random.below(40_000)
        } else {
            0
        },
        limit: if random.one_in(5) {
            random.below(3_000_000)
        } else {
            20_000_000
        },
        bracketed,
    }
}

/// One direction of an ordered connection.
struct Link {
    base: u64,
    /// 0 clean, 1 with jitter and loss, 2 with stalls too.
    kind: u64,
    last: u64,
    stall: u64,
}

impl Link {
    fn arrive(&mut self, random: &mut Random, sent: u64) -> u64 {
        let mut at = sent + self.base;
        if self.kind > 0 {
            at += random.below(self.base / 4 + 4000);
            if random.one_in(100) {
                at += 2 * self.base + 200_000;
            }
        }
        if self.kind == 2 {
            if at > self.stall + 3_000_000 {
                self.stall = at + 2_000_000 + random.below(12_000_000);
            }
            if at > self.stall {
                at = at.max(self.stall + 1_000_000 + random.below(2_000_000));
            }
        }
        self.last = self.last.max(at);
        self.last
    }
}

struct Client<'a> {
    engine: Engine,
    keys: &'a [Typed],
    fates: &'a [Fate],
    told: bool,
    name: &'a str,
    last: Option<&'a Shot>,
    seed: u64,
    /// Prints what happens, for one seed.
    aloud: bool,
}

type Checked<T> = std::result::Result<T, String>;

impl<'a> Client<'a> {
    fn tick(&mut self, until: Duration) -> Checked<()> {
        while let Some(due) = self.engine.deadline().filter(|due| *due <= until) {
            self.engine.tick(due);
            self.check()?;
        }
        Ok(())
    }

    fn take(&mut self, now: Duration, item: &'a News) -> Checked<()> {
        self.tick(now)?;
        if self.aloud {
            println!("{now:?} {}", item.told());
            println!("    before: {}", self.engine.trace());
        }
        match item {
            News::Shot(shot) => {
                self.last = Some(shot);
                let shown = self
                    .engine
                    .frame(now, shot, hint(self.told, self.name, shot));
                assert!(shown.is_ok());
            }
            News::Name(name) if self.told => {
                self.name = name;
                if let Some(shot) = self.last {
                    self.engine.hint(now, hint(true, name, shot));
                }
            }
            News::Had(keys) if self.told => self.engine.received(now, *keys),
            News::Name(_) | News::Had(_) => {}
        }
        self.check()
    }

    /// No key is drawn that the host did not show as typed text.
    fn check(&self) -> Checked<()> {
        let drawn = self.engine.pending.iter().filter(|pending| pending.drawn);
        for pending in drawn.filter(|_| self.engine.overlay().is_some()) {
            let at = usize::try_from(pending.number - 1).unwrap_or(usize::MAX);
            let secret = self.keys.get(at).is_some_and(|typed| typed.secret);
            let fate = self.fates.get(at).copied().unwrap_or_default();
            if matches!(pending.key, Key::Text(_))
                && (fate == Fate::Unseen || secret && fate == Fate::Kernel)
            {
                return Err(format!("seed {}: key {at}, {fate:?}, drawn", self.seed));
            }
        }
        Ok(())
    }
}

/// One session; an error names a secret key that was drawn.
fn session(seed: u64) -> Checked<Tally> {
    let mut random = Random(seed);
    let told = !random.one_in(3);
    let prompt = random.pick(&PROMPTS);
    let remote = seed >= REMOTE;
    let (keys, commands) = typing(&mut random, prompt, remote);
    let away = remote.then(|| random.below(300_000));
    let kind = random.below(3);
    let base = random.pick(&[25_000, 50_000, 100_000, 200_000]);
    let link = |stall| Link {
        base,
        kind,
        last: 0,
        stall,
    };
    let (mut up, mut down) = (link(4_000_000), link(6_000_000));
    let mut at = 1_500_000;
    let mut pressed = Vec::new();
    let mut arrivals = Vec::new();
    for typed in &keys {
        at += typed.gap;
        pressed.push(at);
        arrivals.push((up.arrive(&mut random, at), typed.key.clone()));
    }
    let asker = random.pick(&ASKERS);
    let random_host = Random(!seed);
    let world = World::new(prompt, asker, told, arrivals, commands, random_host, away).run();
    let mut news = world
        .news
        .iter()
        .map(|(sent, item)| (down.arrive(&mut random, *sent), item))
        .collect::<Vec<_>>()
        .into_iter()
        .peekable();

    let mut client = Client {
        engine: Engine::new(),
        keys: &keys,
        fates: &world.fates,
        told,
        name: "",
        last: None,
        seed,
        aloud: std::env::var("FUZZ_SEED").is_ok(),
    };
    let mut tally = Tally::default();
    for (number, (typed, &at)) in keys.iter().zip(&pressed).enumerate() {
        while let Some((time, item)) = news.next_if(|(time, _)| *time <= at) {
            client.take(Duration::from_micros(time), item)?;
        }
        client.tick(Duration::from_micros(at))?;
        client.engine.key(Duration::from_micros(at), &typed.key);
        if client.aloud {
            let shown = match &typed.key {
                Key::Text(text) => text.clone(),
                key => format!("{key:?}"),
            };
            let drawn: Vec<u64> = client
                .engine
                .pending
                .iter()
                .filter(|pending| pending.drawn)
                .map(|pending| pending.number - 1)
                .collect();
            let (secret, fate) = (typed.secret, world.fates[number]);
            let at = Duration::from_micros(at);
            println!("{at:?} KEY {number} {shown} secret {secret} {fate:?} drawn {drawn:?}");
            println!("    after: {}", client.engine.trace());
        }
        client.check()?;
        let drawn = client.engine.pending.back().is_some_and(|last| last.drawn);
        let character = matches!(typed.key, Key::Text(_));
        tally.secrets += usize::from(typed.secret && character);
        tally.drawn += usize::from(drawn && character);
        tally.shown += usize::from(world.fates[number] == Fate::Shown);
    }
    for (time, item) in news {
        client.take(Duration::from_micros(time), item)?;
    }
    Ok(tally)
}

fn many(seeds: std::ops::Range<u64>) -> Tally {
    let mut sum = Tally::default();
    let mut leaks = Vec::new();
    for seed in seeds {
        match session(seed) {
            Ok(tally) => {
                sum.secrets += tally.secrets;
                sum.shown += tally.shown;
                sum.drawn += tally.drawn;
            }
            Err(leak) => leaks.push(leak),
        }
    }
    let first: Vec<_> = leaks.iter().take(12).collect();
    assert!(leaks.is_empty(), "{} leaks: {first:#?}", leaks.len());
    sum
}

#[test]
fn no_secret_is_drawn_in_random_sessions() {
    let tally = many(0..250);
    assert!(tally.secrets > 8_000, "{tally:?}");
    assert!(tally.drawn > 1_000, "nothing is predicted: {tally:?}");
}

/// The same behind ssh, with connections that break and are made again.
#[test]
fn no_secret_is_drawn_over_a_connection() {
    let tally = many(REMOTE..REMOTE + 250);
    assert!(tally.secrets > 8_000, "{tally:?}");
    assert!(tally.drawn > 500, "nothing is predicted: {tally:?}");
}

/// Sessions in which some version of the engine drew a secret.
#[test]
fn sessions_that_leaked_once_stay_silent() {
    let seeds = [
        199, 1172, 1235, 1651, 2581, 2628, 2995, 3040, 3065, 3124, 3176, 3554, 3644, 5344, 11031,
        12348, 14961, 17458, 19639, 22217, 23532, 24944, 25906, 30357, 7494, 1_001_144, 1_001_515,
        1_001_806, 1_002_890, 1_005_528, 1_008_317, 1_010_774, 1_011_705,
    ];
    for seed in seeds {
        many(seed..seed + 1);
    }
}

/// `FUZZ_SEED=19 cargo test -- --ignored --nocapture one_session`.
#[test]
#[ignore = "prints one session"]
fn one_session_aloud() {
    if let Some(seed) = std::env::var("FUZZ_SEED")
        .ok()
        .and_then(|seed| seed.parse().ok())
    {
        println!("{:?}", session(seed));
    }
}

/// Run with `cargo test --release -- --ignored very_many`.
#[test]
#[ignore = "takes minutes without optimisation"]
fn no_secret_is_drawn_in_very_many_sessions() {
    let tally = many(1_000..31_000);
    println!("{tally:?}");
    println!("{:?}", many(REMOTE + 1_000..REMOTE + 16_000));
    assert!(tally.secrets > 1_000_000, "{tally:?}");
}
