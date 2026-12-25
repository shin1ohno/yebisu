//! Believable fleets: five hosts, their spaces, 50 agents and a few shells,
//! drawn from a seed. A task takes such a fleet and changes a few agents.
use super::{
    super::{
        fleet::{AgentSpec, FleetSpec, HostSpec, SpaceSpec, Step},
        world::address,
    },
    projects::{HOSTS, PROJECTS, Project},
    questions::Case,
    seed::Rng,
    talk::{self, japanese},
};

pub(crate) const AGENTS: usize = 50;
const SHELLS: usize = 5;
/// Agents at work print about one line in this many seconds.
const PACE: (f64, f64) = (2.0, 6.0);
/// The longest any task runs, with room.
const LONG: f64 = 1500.0;

/// One terminal of the fleet and where it is.
pub(crate) struct Seat {
    pub(crate) host: usize,
    pub(crate) space: usize,
    pub(crate) tab: usize,
    /// Its address on its host.
    pub(crate) address: String,
    pub(crate) app: &'static str,
    pub(crate) title: String,
    project: &'static Project,
    pub(crate) folder: String,
    pub(crate) plan: Vec<Step>,
    /// Lines the terminal shows after its earlier work, before the plan.
    pub(crate) last: Vec<String>,
}

impl Seat {
    pub(crate) fn is_agent(&self) -> bool {
        !self.app.is_empty()
    }

    pub(crate) fn host_name(&self) -> &'static str {
        HOSTS[self.host]
    }

    /// Host and address, as the run's log names it.
    pub(crate) fn place(&self) -> (String, String) {
        (self.host_name().into(), self.address.clone())
    }

    pub(crate) fn ja(&self) -> bool {
        japanese(&self.title)
    }

    /// What this agent prints during `secs` of work.
    fn works(&self, rng: &mut Rng, secs: f64) -> Step {
        let count = secs / rng.between(PACE.0, PACE.1);
        let lines = talk::work(
            rng,
            self.app,
            self.ja(),
            self.project,
            count.min(300.0) as usize,
        );
        Step::Work { secs, lines }
    }
}

/// A fleet while a task is being made.
pub(crate) struct Fleet {
    pub(crate) seats: Vec<Seat>,
    /// Name and folder of each space, by host.
    pub(crate) spaces: Vec<Vec<&'static Project>>,
    rtt: Vec<u64>,
    pub(crate) down: Vec<Vec<(f64, f64)>>,
    pub(crate) rng: Rng,
}

/// How many agents are in each phase before a task changes some.
pub(crate) struct Mix {
    pub(crate) done: usize,
    pub(crate) failed: usize,
    pub(crate) idle: usize,
    /// Agents at work finish now and then while the task runs.
    pub(crate) finishing: bool,
}

impl Fleet {
    pub(crate) fn new(seed: u64, mix: &Mix) -> Self {
        let mut rng = Rng::new(seed, "fleet");
        let spaces = share_projects(&mut rng);
        let seats = seat(&mut rng, &spaces);
        // A LAN, a VPN, a cloud region and one far away, in any order.
        let mut rtt = vec![6, 18, 35, 60, 140];
        rng.shuffle(&mut rtt);
        let down = vec![Vec::new(); HOSTS.len()];
        let mut fleet = Self {
            seats,
            spaces,
            rtt,
            down,
            rng,
        };
        fleet.plan(mix);
        fleet
    }

    /// Gives every agent something to do. The one on the screen at the start
    /// works: its output is what the owner reads.
    fn plan(&mut self, mix: &Mix) {
        let mut agents = self.agents();
        agents.retain(|at| *at != 0);
        self.rng.shuffle(&mut agents);
        for (order, at) in agents.into_iter().enumerate() {
            let seat = &self.seats[at];
            let (ja, project) = (seat.ja(), seat.project);
            let plan = if order < mix.done {
                vec![Step::Done {
                    msg: talk::finished(&mut self.rng, ja, project),
                }]
            } else if order < mix.done + mix.failed {
                vec![Step::Fail {
                    msg: talk::failed(&mut self.rng, ja),
                }]
            } else if order < mix.done + mix.failed + mix.idle {
                vec![Step::Idle]
            } else if mix.finishing {
                let secs = self.rng.between(40.0, LONG);
                let work = seat.works(&mut self.rng, secs);
                vec![
                    work,
                    Step::Done {
                        msg: talk::finished(&mut self.rng, ja, project),
                    },
                ]
            } else {
                vec![seat.works(&mut self.rng, LONG)]
            };
            self.seats[at].plan = plan;
        }
        self.seats[0].plan = vec![self.seats[0].works(&mut self.rng, LONG)];
    }

    /// The seats of agents, in the fleet's order.
    pub(crate) fn agents(&self) -> Vec<usize> {
        let all = 0..self.seats.len();
        all.filter(|at| self.seats[*at].is_agent()).collect()
    }

    /// Whether no other agent has the title of `at`.
    pub(crate) fn is_unique(&self, at: usize) -> bool {
        let title = &self.seats[at].title;
        self.seats
            .iter()
            .filter(|seat| seat.title == *title)
            .count()
            == 1
    }

    /// Whether the terminal is on some screen from the start: the app shows
    /// the first tab of each host.
    pub(crate) fn is_first(&self, at: usize) -> bool {
        self.seats[at].space == 0 && self.seats[at].tab == 0
    }

    /// Lets agent `at` ask `case` from second `from` on (0: it waits already),
    /// and work again after the answer.
    pub(crate) fn asks(&mut self, at: usize, case: &Case, from: f64) {
        let mut plan = Vec::new();
        if from > 0.0 {
            plan.push(self.seats[at].works(&mut self.rng, from));
        }
        plan.push(Step::Ask(case.question.clone()));
        plan.push(self.seats[at].works(&mut self.rng, LONG));
        self.seats[at].plan = plan;
    }

    /// The fleet as `host.rs` runs it.
    pub(crate) fn spec(mut self) -> FleetSpec {
        let mut hosts: Vec<HostSpec> = HOSTS
            .iter()
            .enumerate()
            .map(|(host, name)| HostSpec {
                name: (*name).into(),
                rtt_ms: self.rtt[host],
                spaces: self.spaces[host]
                    .iter()
                    .map(|project| SpaceSpec {
                        name: project.name.into(),
                        folder: folder(project),
                        tabs: Vec::new(),
                    })
                    .collect(),
                down: std::mem::take(&mut self.down[host]),
            })
            .collect();
        for seat in self.seats {
            let mut past = Vec::new();
            if seat.is_agent() {
                past = talk::opening(&seat.title);
                let count = 30 + self.rng.below(60);
                let ja = japanese(&seat.title);
                past.extend(talk::work(&mut self.rng, seat.app, ja, seat.project, count));
            }
            past.extend(seat.last);
            // Seen last on the desktop, on the iPad, or never sized.
            let size = *self.rng.pick(&[(158, 46), (124, 46), (80, 24)]);
            let spec = AgentSpec {
                app: seat.app.into(),
                title: seat.title,
                past,
                plan: seat.plan,
                size: Some(size),
            };
            let tabs = &mut hosts[seat.host].spaces[seat.space].tabs;
            tabs.resize_with(tabs.len().max(seat.tab + 1), Vec::new);
            tabs[seat.tab].push(spec);
        }
        FleetSpec { hosts }
    }
}

fn folder(project: &Project) -> String {
    format!("/home/owner/src/{}", project.name)
}

/// Two to four projects for each host. One or two projects are on a second
/// host as well, as a repository often is.
fn share_projects(rng: &mut Rng) -> Vec<Vec<&'static Project>> {
    let mut left: Vec<&'static Project> = PROJECTS.iter().collect();
    rng.shuffle(&mut left);
    let mut spaces: Vec<Vec<&'static Project>> = Vec::new();
    for host in 0..HOSTS.len() {
        // At least two for every host that is still to come.
        let spare = left.len().saturating_sub(2 * (HOSTS.len() - 1 - host));
        let count = (2 + rng.below(3)).min(spare).max(2);
        spaces.push((0..count).filter_map(|_| left.pop()).collect());
    }
    for _ in 0..1 + rng.below(2) {
        let (from, to) = (rng.below(HOSTS.len()), rng.below(HOSTS.len()));
        let project = *rng.pick(&spaces[from]);
        if spaces[to].len() < 4 && !spaces[to].iter().any(|p| p.name == project.name) {
            spaces[to].push(project);
        }
    }
    spaces
}

/// Seats 50 agents and the shells. Titles come from the project of the space
/// and are used once, but "Update dependencies", which runs in several.
fn seat(rng: &mut Rng, spaces: &[Vec<&'static Project>]) -> Vec<Seat> {
    let places: Vec<(usize, usize)> = spaces
        .iter()
        .enumerate()
        .flat_map(|(host, spaces)| (0..spaces.len()).map(move |space| (host, space)))
        .collect();
    let mut counts = vec![2_usize; places.len()];
    // Titles of a project that is on two hosts are shared between them.
    let mut decks: Vec<(&str, Vec<&'static str>)> = PROJECTS
        .iter()
        .map(|project| {
            let mut titles = project.titles.to_vec();
            rng.shuffle(&mut titles);
            (project.name, titles)
        })
        .collect();
    let users = |name: &str| {
        let same = |(host, space): &&(usize, usize)| spaces[*host][*space].name == name;
        places.iter().filter(same).count()
    };
    while counts.iter().sum::<usize>() < AGENTS {
        let at = rng.below(places.len());
        let (host, space) = places[at];
        if counts[at] < 8 / users(spaces[host][space].name) {
            counts[at] += 1;
        }
    }
    let mut seats = Vec::new();
    for (&(host, space), &count) in places.iter().zip(&counts) {
        let project = spaces[host][space];
        let mut tab = 0;
        let mut beside = false;
        for index in 0..count {
            let title = decks
                .iter_mut()
                .find(|(name, _)| *name == project.name)
                .and_then(|(_, titles)| titles.pop())
                .unwrap_or(project.titles[0]);
            // Some tabs hold two agents side by side, never three.
            beside = index > 0 && !beside && rng.chance(0.25);
            if index > 0 && !beside {
                tab += 1;
            }
            let app = match rng.below(100) {
                0..60 => "claude",
                60..88 => "codex",
                _ => "gemini",
            };
            seats.push(Seat {
                host,
                space,
                tab,
                address: String::new(),
                app,
                title: title.into(),
                project,
                folder: folder(project),
                plan: Vec::new(),
                last: Vec::new(),
            });
        }
    }
    for _ in 0..SHELLS {
        let (host, space) = *rng.pick(&places);
        let project = spaces[host][space];
        let tabs = seats
            .iter()
            .filter(|s| (s.host, s.space) == (host, space))
            .map(|s| s.tab);
        let tab = tabs.max().map_or(0, |last| last + 1);
        let seat = Seat {
            host,
            space,
            tab,
            address: String::new(),
            app: "",
            title: String::new(),
            project,
            folder: folder(project),
            plan: Vec::new(),
            last: vec![
                "On branch develop".into(),
                "nothing to commit, working tree clean".into(),
            ],
        };
        let after = seats
            .iter()
            .rposition(|s| (s.host, s.space) == (host, space));
        seats.insert(after.map_or(seats.len(), |at| at + 1), seat);
    }
    // The address is the place in the host's own order.
    for host in 0..spaces.len() {
        let on_host = seats.iter_mut().filter(|seat| seat.host == host);
        for (serial, seat) in on_host.enumerate() {
            seat.address = address(serial + 1);
        }
    }
    seats
}
