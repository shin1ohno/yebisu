//! Three satellites, a network that breaks and stands still at random, programs
//! that are killed, and two devices that press different things. Whatever
//! happens, no agent gets anything but what was pressed for its question, and no
//! device is told anything untrue.
//!
//! `LINK_SEEDS=5..25 cargo test --test link_random` runs other schedules.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;
mod http_support;
mod link_support;
mod program_support;

use http_support::Phone;
use link_support::{
    Asking, Fleet, Site, answer_at_terminal, finishing, paired, press,
    way::{Mode, Way},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io,
    time::{Duration, Instant},
};
use tokio::sync::RwLock;
use yebisu_bell_core::{
    answer::Answer,
    card::Card,
    report::{Options, Record, Role, compare},
};

/// Questions of each satellite.
const QUESTIONS: usize = 5;

/// xorshift64*: the same numbers for the same seed, on every machine.
struct Dice(u64);

impl Dice {
    fn below(&mut self, most: u64) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) % most
    }

    async fn pause(&mut self, most_ms: u64) {
        tokio::time::sleep(Duration::from_millis(self.below(most_ms))).await;
    }
}

/// One request that may fail like a real network.
async fn post(phone: &Phone, body: &Value) -> io::Result<Value> {
    let mut connection = phone.client.connect().await?;
    let body = body.to_string();
    let head = format!(
        "POST /v1/answer HTTP/1.1\r\nHost: hub\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    connection.write(format!("{head}{body}").as_bytes()).await?;
    let reply = connection.reply().await?;
    match reply.status {
        200 => Ok(reply.json()),
        _ => Err(io::Error::other(reply.error())),
    }
}

/// Presses, and repeats the same press until something was decided, as the
/// devices do. `None` when nobody could say it in all that time.
async fn insist(phone: &Phone, answer: &Answer) -> Option<Value> {
    let body = serde_json::to_value(answer).unwrap();
    let began = Instant::now();
    loop {
        match post(phone, &body).await {
            Ok(reply) => return Some(json!([reply["result"], reply["detail"]])),
            Err(_) if began.elapsed() > Duration::from_secs(30) => return None,
            Err(_) => {}
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

struct Pressed {
    card: Card,
    answer: Answer,
    effect: &'static str,
    told: Option<Value>,
}

/// The open cards; none while the hub is away.
async fn cards(phone: &Phone) -> Vec<Card> {
    let Ok(mut connection) = phone.client.connect().await else {
        return Vec::new();
    };
    let head = format!(
        "GET /v1/state HTTP/1.1\r\nHost: hub\r\nAuthorization: Bearer {}\r\n\r\n",
        phone.token
    );
    if connection.write(head.as_bytes()).await.is_err() {
        return Vec::new();
    }
    match connection.reply().await {
        Ok(reply) if reply.status == 200 => {
            serde_json::from_value(reply.json()["cards"].clone()).unwrap()
        }
        _ => Vec::new(),
    }
}

/// Breaks one way again and again.
async fn storm(way: &Way, mut dice: Dice) {
    loop {
        dice.pause(2_000).await;
        match dice.below(10) {
            0..=5 => {
                way.cut_after(usize::try_from(dice.below(10)).unwrap());
                dice.pause(700).await;
            }
            6..=7 => {
                way.set(Mode::Cut);
                dice.pause(1_500).await;
            }
            8 => {
                way.set(Mode::Frozen);
                dice.pause(2_000).await;
            }
            _ => {
                way.set(Mode::Frozen);
                dice.pause(20_000).await;
            }
        }
        way.set(Mode::Open);
    }
}

/// Kills and restarts programs.
async fn crashes(
    hub: &mut Site,
    satellites: &mut [Site],
    phones: &RwLock<[Phone; 2]>,
    mut dice: Dice,
) {
    loop {
        dice.pause(8_000).await;
        let signal = if dice.below(2) == 0 { "KILL" } else { "TERM" };
        let at = usize::try_from(dice.below(5)).unwrap();
        let is_hub = at >= satellites.len();
        let site = satellites.get_mut(at).unwrap_or(&mut *hub);
        site.stop(signal);
        dice.pause(1_000).await;
        site.start();
        if is_hub {
            for phone in phones.write().await.iter_mut() {
                phone.sign_in().await;
            }
        }
    }
}

fn committed(site: &Site) -> HashMap<String, Vec<Value>> {
    let mut found: HashMap<String, Vec<Value>> = HashMap::new();
    for line in site.host.record() {
        if line["event"] == "committed" {
            let question = line["question"].as_str().unwrap().to_owned();
            found
                .entry(question)
                .or_default()
                .push(line["request"].clone());
        }
    }
    found
}

async fn run(seed: u64) {
    let mut fleet = Fleet::new(&["mini", "studio", "laptop"]).await;
    let second = paired(&fleet.hub, 2).await;
    for site in &fleet.satellites {
        http_support::eventually("the second device", || {
            site.host
                .command(["devices", "accept", "iPhone 2"])
                .output()
                .unwrap()
                .status
                .success()
        })
        .await;
    }
    let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    // The fleet keeps a phone of its own for the end.
    let first = clone_of(&fleet.phone);
    let phones = RwLock::new([first, second]);
    let states: Vec<_> = fleet
        .satellites
        .iter()
        .map(|site| site.host.state())
        .collect();
    let mut asked = Vec::new();
    let mut pressed: Vec<Pressed> = Vec::new();
    let mut agents = Vec::new();
    let mut seeds = std::iter::repeat_with(|| dice.below(u64::MAX >> 34) | 1).take(4);
    let [one, two, three, four] = std::array::from_fn(|_| Dice(seeds.next().unwrap()));
    drop(seeds);
    let names: Vec<Value> = fleet
        .satellites
        .iter()
        .map(|site| json!(site.id()))
        .collect();
    let play = async {
        for round in 0..QUESTIONS {
            for (at, state) in states.iter().enumerate() {
                let command = format!("echo {round}-{at}-end");
                let asking = Asking::new(state, &command);
                let hook = asking.hook.pid();
                let agent = tokio::spawn(finishing(asking));
                asked.push((command, names[at].clone(), hook));
                agents.push(agent);
            }
            let from = asked.len() - states.len();
            let began = Instant::now();
            let mut open = asked[from..].to_vec();
            // A question that no device sees in time stays at its terminal.
            while !open.is_empty() && began.elapsed() < Duration::from_secs(25) {
                let phones = phones.read().await;
                let cards = cards(&phones[0]).await;
                let mut later = Vec::new();
                for (command, host, hook) in open {
                    let mut mine = cards.iter().filter(|card| json!(card.host) == host);
                    let Some(card) = mine.find(|card| card.body.contains(&command)) else {
                        later.push((command, host, hook));
                        continue;
                    };
                    let number = u8::try_from(pressed.len() + 1).unwrap();
                    let allow = press(&phones[0], card, "allow", number);
                    let deny = press(&phones[1], card, "deny", number + 100);
                    dice.pause(900).await;
                    let delay = Duration::from_millis(dice.below(60));
                    let (one, two) = tokio::join!(insist(&phones[0], &allow), async {
                        tokio::time::sleep(delay).await;
                        insist(&phones[1], &deny).await
                    });
                    for (answer, effect, told) in [(allow, "allow", one), (deny, "deny", two)] {
                        let card = card.clone();
                        pressed.push(Pressed {
                            card,
                            answer,
                            effect,
                            told,
                        });
                    }
                }
                open = later;
                drop(phones);
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    };
    let Fleet {
        hub,
        satellites,
        ways,
        ..
    } = &mut fleet;
    tokio::select! {
        () = play => {}
        () = storm(&ways[0], one) => {}
        () = storm(&ways[1], two) => {}
        () = storm(&ways[2], three) => {}
        () = crashes(hub, satellites, &phones, four) => {}
    }
    for way in &fleet.ways {
        way.set(Mode::Open);
    }
    for site in fleet.satellites.iter_mut().chain([&mut fleet.hub]) {
        if site.running.is_none() {
            site.start();
        }
    }
    fleet.phone.sign_in().await;
    fleet.connected().await;

    // What is still open is answered at the terminals.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mut taken = HashMap::new();
    for ((command, _, hook), agent) in asked.iter().zip(agents) {
        if !agent.is_finished() {
            answer_at_terminal(*hook);
        }
        taken.insert(command.clone(), agent.await.unwrap());
    }
    fleet
        .until("every question to end", |state| state["cards"] == json!([]))
        .await;

    let handed: Vec<_> = fleet.satellites.iter().map(committed).collect();
    let mut counts: HashMap<String, usize> = HashMap::new();
    for press in &pressed {
        let at = names
            .iter()
            .position(|host| *host == json!(press.card.host))
            .unwrap();
        let question = json!(press.card.question);
        let mine = handed[at].get(question.as_str().unwrap());
        let requests = mine.map_or(&[][..], Vec::as_slice);
        assert!(requests.len() <= 1, "two answers to one question");
        let was_mine = requests.contains(&json!(press.answer.request));
        // However often it is asked, a press has one result.
        let phones = phones.read().await;
        let phone = &phones[usize::from(press.effect == "deny")];
        let end = insist(phone, &press.answer)
            .await
            .expect("everything works again");
        if let Some(told) = &press.told {
            assert_eq!(*told, end);
        }
        *counts.entry(end.to_string()).or_default() += 1;
        let agent = taken
            .iter()
            .find(|(command, _)| press.card.body.contains(*command));
        let got = agent.unwrap().1.is();
        let word = format!("{end} seed {seed} {}", press.card.question);
        match end[0].as_str().unwrap() {
            "applied" => assert!(was_mine && got == Some(press.effect), "{word} {got:?}"),
            // Nobody says that nothing happened when something did.
            "closed" | "host_unreachable" => assert!(!was_mine, "{word} {got:?}"),
            "unknown" => {}
            other => panic!("{other}"),
        }
        if was_mine {
            assert!(got.is_none_or(|got| got == press.effect), "{word} {got:?}");
        }
    }
    // The hub's record has every question once, and all records agree.
    let asked = |site: &Site| {
        let mut waits = site.host.record();
        waits.retain(|line| line["event"] == "wait");
        waits
            .iter()
            .map(|line| line["question"].to_string())
            .collect::<Vec<_>>()
    };
    let all: Vec<_> = fleet.satellites.iter().flat_map(asked).collect();
    http_support::eventually("every line at the hub", || {
        asked(&fleet.hub).len() == all.len()
    })
    .await;
    let mut there = asked(&fleet.hub);
    there.sort();
    there.dedup();
    assert_eq!(there.len(), all.len(), "each question once");
    let read = |role, site: &Site| {
        let mut record = Record::new(role, "");
        for line in site.host.record() {
            record.read_line(line.to_string().as_bytes());
        }
        record
    };
    let mut records = vec![read(Role::Hub, &fleet.hub)];
    records.extend(
        fleet
            .satellites
            .iter()
            .map(|site| read(Role::Satellite, site)),
    );
    let audit = compare(&records, &Options::default()).audit;
    assert_eq!((audit.wrong, &audit.found), (0, &Vec::new()), "seed {seed}");
    eprintln!("seed {seed}: {} questions, {counts:?}", all.len());
}

fn clone_of(phone: &Phone) -> Phone {
    let mut same = Phone::new(phone.seed, phone.client.clone());
    (same.device, same.hub, same.token) = (phone.device, phone.hub, phone.token.clone());
    same
}

#[tokio::test(flavor = "multi_thread")]
async fn no_schedule_brings_an_answer_to_the_wrong_question() {
    let seeds = std::env::var("LINK_SEEDS").unwrap_or_else(|_| "1..2".to_owned());
    let (from, to) = seeds.split_once("..").unwrap();
    for seed in from.parse().unwrap()..to.parse().unwrap() {
        run(seed).await;
    }
}
