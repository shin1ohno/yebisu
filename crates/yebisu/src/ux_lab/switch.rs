//! Settings › Sidebar › Screen against hosts: the running app draws the new
//! screen and the one as before, on the connections it has, and nothing of
//! the one is left in the other.
use super::{
    agent::Agent,
    cards::{agent, asking, names, press, reached, says, work},
    facts::run,
    fleet::{FleetSpec, Question, Step},
    root,
    screen::{Device, Screen},
    take_sounds,
};
use crate::{
    settings::{SettingsHost, screen_design::ScreenDesign},
    shell::design::{Design, choose, current, new_screen::NEW_SCREEN, switch},
};
use gpui::{Bounds, Pixels};
use std::time::Duration;

const FORCE: &str = "git push --force origin main";
const TESTS: &str = "cargo test --workspace";

/// The design file as the nights read it.
fn proposed() -> serde_json::Value {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/ux-lab/designs");
    let file = std::fs::read_to_string(format!("{folder}/{NEW_SCREEN}"));
    let file = file.unwrap_or_else(|e| panic!("{NEW_SCREEN}: {e}"));
    let file: serde_json::Value = serde_json::from_str(&file).unwrap_or_else(|e| panic!("{e}"));
    file["design"].clone()
}

#[test]
#[ignore = "UX lab"]
fn the_new_screen_is_its_design_file() {
    let file = proposed();
    let design: Design = serde_json::from_value(file.clone()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(Design::new_screen(), design);
    // Field for field, also those the file leaves at their default.
    let fields = |design| serde_json::to_value(design).unwrap_or_else(|e| panic!("{e}"));
    let (new, before) = (fields(Design::new_screen()), fields(Design::default()));
    let all = new.as_object().unwrap_or_else(|| panic!("no fields"));
    for (name, value) in all {
        match file.get(name) {
            None => assert_eq!(*value, before[name], "{name}"),
            Some(told) => assert_eq!(value.as_f64(), told.as_f64(), "{name}"),
        }
    }
}

/// On "studio" an idle agent, which is shown, and one that asks; on "mini",
/// whose link is not on the screen, another one that asks.
fn fleet() -> FleetSpec {
    let mut fleet = asking(vec![vec![run(TESTS, None)]]);
    let mut other = asking(vec![vec![run(FORCE, None)]]).hosts.remove(0);
    other.name = "mini".into();
    if let Step::Work { secs, .. } = &mut other.spaces[0].tabs[1][0].plan[0] {
        *secs = 1.4;
    }
    fleet.hosts.push(other);
    fleet
}

/// The app as it is in the owner's hands: Settings decides what is drawn.
pub(super) fn launch(fleet: &FleetSpec, device: Device) -> Screen {
    choose(None);
    switch::set(ScreenDesign::AsBefore);
    let mut screen = Screen::boot(fleet, device).unwrap_or_else(|e| panic!("{e}"));
    let root = root().unwrap_or_else(|| panic!("no folder"));
    let settings = SettingsHost::open(root).unwrap_or_else(|e| panic!("{e}"));
    let opened = screen.app(|this, _, _| this.settings = Some(settings));
    opened.unwrap_or_else(|e| panic!("{e}"));
    screen
}

fn keys(name: &str) -> Device {
    Device {
        hardware_keyboard: true,
        ..Device::named(name).unwrap_or_else(|| panic!("no {name}"))
    }
}

/// Chooses a screen as the owner does.
pub(super) fn settings(screen: &mut Screen, segment: &str) {
    press(screen, "shell-footer-settings", 0.6);
    press(screen, "settings-page-sidebar", 0.4);
    press(screen, segment, 0.4);
    press(screen, "settings-close", 1.5);
}

fn place(screen: &mut Screen, name: &str) -> Bounds<Pixels> {
    let look = screen.look().unwrap_or_else(|e| panic!("{e}"));
    let found = look.controls.into_iter().find(|c| c.name == name);
    found.unwrap_or_else(|| panic!("no {name}")).at
}

/// The size its host gives the terminal on the screen.
fn size(screen: &Screen) -> Option<(u16, u16)> {
    screen.world.agent("studio", "t1", Agent::size)
}

/// Whether the app attaches to a terminal in the next seconds, though nobody
/// opens one.
fn reads(screen: &mut Screen) -> bool {
    // What is being read at the moment may end.
    screen.hands.wait(Duration::from_secs(1));
    let before = screen.world.attached();
    screen.hands.wait(Duration::from_secs(8));
    screen.world.attached() > before
}

fn picture(screen: &mut Screen, name: &str) -> image::RgbaImage {
    let picture = screen.picture().unwrap_or_else(|e| panic!("{e}"));
    if let Ok(folder) = std::env::var("YEBISU_UX_OUT") {
        let saved = picture.save(format!("{folder}/{name}.png"));
        saved.unwrap_or_else(|e| panic!("{e}"));
    }
    picture
}

/// Controls that only the new screen has.
fn new_controls(screen: &mut Screen) -> Vec<String> {
    let mut found = names(screen, "attention");
    found.extend(names(screen, "agent-back"));
    found.extend(names(screen, "pane-title"));
    found
}

#[test]
#[ignore = "UX lab"]
fn the_screen_changes_in_the_running_app_and_back() {
    for device in ["pro13", "mini", "mini-portrait"] {
        let mut screen = launch(&fleet(), keys(device));
        screen.hands.wait(Duration::from_secs(4));
        // A draft stands in the terminal on the screen.
        assert!(screen.hands.insert("echo draft"), "{device}");
        screen.hands.wait(Duration::from_secs(1));
        let draft = screen.world.unsent();
        assert_eq!(draft.len(), 1, "{device}: {draft:?}");

        assert_eq!(current(), Design::default());
        assert!(new_controls(&mut screen).is_empty(), "{device}");
        assert!(!reads(&mut screen), "{device}: the screen as before");
        let before = (place(&mut screen, "terminal-input"), size(&screen));
        let pixels = picture(&mut screen, &format!("{device}-before"));
        take_sounds();

        settings(&mut screen, "settings-screen-new");
        assert_eq!(current(), Design::new_screen());
        // The one that waits longest, in the dock; both waited already.
        let card = vec!["attention-card-studio-t2".to_owned()];
        assert_eq!(names(&mut screen, "attention-card"), card, "{device}");
        assert!(says(&mut screen, TESTS) && says(&mut screen, "2 waiting"));
        assert!(take_sounds().is_empty(), "{device}: nobody began to wait");
        assert!(reads(&mut screen), "{device}: the new screen");
        let docked = (place(&mut screen, "terminal-input"), size(&screen));
        assert!(docked.0.size.height < before.0.size.height, "{device}");
        assert!(docked.1 < before.1, "{device}: {docked:?}");
        picture(&mut screen, &format!("{device}-new"));

        // Back with both questions open: the picture of before.
        settings(&mut screen, "settings-screen-as-before");
        assert_eq!(current(), Design::default());
        assert!(new_controls(&mut screen).is_empty(), "{device}");
        assert!(!reads(&mut screen), "{device}: as before again");
        assert_eq!(
            (place(&mut screen, "terminal-input"), size(&screen)),
            before,
            "{device}"
        );
        let after = picture(&mut screen, &format!("{device}-after"));
        let differ = pixels.pixels().zip(after.pixels());
        let differ = differ.filter(|(a, b)| a != b).count();
        assert_eq!(differ, 0, "{device}: pixels of another colour");

        // And once more: the answers reach their agents, on both hosts.
        settings(&mut screen, "settings-screen-new");
        press(&mut screen, "attention-answer-studio-t2-1", 1.5);
        assert_eq!(reached(&screen), ["t2 1"], "{device}");
        let card = vec!["attention-card-mini-t2".to_owned()];
        assert_eq!(names(&mut screen, "attention-card"), card, "{device}");
        assert!(says(&mut screen, FORCE), "{device}");
        press(&mut screen, "attention-answer-mini-t2-1", 1.5);
        assert_eq!(reached(&screen), ["t2 1", "t2 1"], "{device}");
        assert!(names(&mut screen, "attention-card").is_empty(), "{device}");

        settings(&mut screen, "settings-screen-as-before");
        assert!(new_controls(&mut screen).is_empty(), "{device}");
        assert_eq!(size(&screen), before.1, "{device}");
        assert_eq!(screen.world.unsent(), draft, "{device}: the draft stays");
    }
}

/// An answer that is on its way when the screen changes arrives once.
#[test]
#[ignore = "UX lab"]
fn an_answer_on_its_way_arrives_in_the_other_screen() {
    for after in [0, 20, 60, 120, 400] {
        let mut screen = launch(&fleet(), keys("pro13"));
        screen.hands.wait(Duration::from_secs(4));
        draw(&mut screen, ScreenDesign::New);
        screen.hands.wait(Duration::from_secs(2));
        press(&mut screen, "attention-answer-studio-t2-1", 0.);
        screen.hands.wait(Duration::from_millis(after));
        draw(&mut screen, ScreenDesign::AsBefore);
        screen.hands.wait(Duration::from_secs(3));
        assert_eq!(reached(&screen), ["t2 1"], "{after} ms after the tap");
        assert!(new_controls(&mut screen).is_empty(), "{after}");
        draw(&mut screen, ScreenDesign::New);
        screen.hands.wait(Duration::from_secs(2));
        let card = vec!["attention-card-mini-t2".to_owned()];
        assert_eq!(names(&mut screen, "attention-card"), card, "{after}");
    }
}

/// Changes the screen without the way through Settings.
pub(super) fn draw(screen: &mut Screen, to: ScreenDesign) {
    let drawn = screen.app(|this, _, cx| {
        let mut values = this.settings_values();
        values.screen_design = to;
        this.apply_settings(values, cx);
    });
    drawn.unwrap_or_else(|e| panic!("{e}"));
}

/// The screen may change while hosts are being dialed, as it does at every
/// launch: the settings file is read beside the first connections.
#[test]
#[ignore = "UX lab"]
fn a_connection_that_is_being_made_follows_the_screen() {
    for at in [0, 20, 60, 100, 140, 180, 220, 260, 300, 500] {
        let mut screen = launch(&fleet(), keys("pro13"));
        screen.hands.wait(Duration::from_millis(at));
        draw(&mut screen, ScreenDesign::New);
        screen.hands.wait(Duration::from_secs(5));
        assert!(says(&mut screen, "2 waiting"), "{at} ms after launch");
        press(&mut screen, "attention-answer-studio-t2-1", 1.5);
        press(&mut screen, "attention-answer-mini-t2-1", 1.5);
        assert_eq!(reached(&screen), ["t2 1", "t2 1"], "{at}");

        let mut screen = launch(&fleet(), keys("pro13"));
        draw(&mut screen, ScreenDesign::New);
        screen.hands.wait(Duration::from_millis(at));
        draw(&mut screen, ScreenDesign::AsBefore);
        screen.hands.wait(Duration::from_secs(4));
        assert!(!reads(&mut screen), "{at} ms: nobody wants the questions");
        assert!(new_controls(&mut screen).is_empty(), "{at}");
    }
}

/// A host that is away while the screen changes has its agents' questions
/// read once it is back.
#[test]
#[ignore = "UX lab"]
fn a_host_that_comes_back_follows_the_screen() {
    let mut fleet = fleet();
    fleet.hosts[1].down = vec![(4., 12.)];
    let mut screen = launch(&fleet, keys("pro13"));
    screen.hands.wait(Duration::from_secs(6));
    settings(&mut screen, "settings-screen-new");
    assert!(says(&mut screen, "1 waiting"));
    screen.hands.wait(Duration::from_secs(25));
    assert!(says(&mut screen, "2 waiting"));
    press(&mut screen, "attention-answer-studio-t2-1", 1.5);
    press(&mut screen, "attention-answer-mini-t2-1", 1.5);
    assert_eq!(reached(&screen), ["t2 1", "t2 1"]);
}

/// The agent on the screen asks for a tap: with the new screen the software
/// keyboard is out of the way, also after Settings closes.
#[test]
#[ignore = "UX lab"]
fn the_software_keyboard_follows_the_screen() {
    let mut fleet = fleet();
    let ask: Question = run(TESTS, None);
    let plan = vec![work(1.), Step::Ask(ask), work(900.)];
    fleet.hosts[0].spaces[0].tabs = vec![vec![agent("task", plan)]];
    let device = Device::named("pro13").unwrap_or_default();
    let mut screen = launch(&fleet, device);
    screen.hands.wait(Duration::from_secs(5));
    assert!(screen.hands.keyboard.is_up(), "as before");
    let before = size(&screen);
    settings(&mut screen, "settings-screen-new");
    assert!(!screen.hands.keyboard.is_up());
    assert!(says(&mut screen, "2 waiting"));
    settings(&mut screen, "settings-screen-as-before");
    assert!(screen.hands.keyboard.is_up(), "as before again");
    assert_eq!(size(&screen), before);
    settings(&mut screen, "settings-screen-new");
    press(&mut screen, "attention-answer-studio-t1-1", 1.5);
    assert_eq!(reached(&screen), ["t1 1"]);
}

/// Agents that begin to wait after the change call, and as soon as their host
/// tells of it; the change itself calls nobody.
#[test]
#[ignore = "UX lab"]
fn who_begins_to_wait_after_the_change_calls_at_once() {
    // At different moments between two lists of a host, a second apart.
    let late = [14.0, 17.3, 20.6, 23.9];
    let unseen = 30.;
    let mut fleet = fleet();
    for at in late.into_iter().chain([unseen]) {
        let plan = vec![work(at), Step::Ask(run(TESTS, None)), work(900.)];
        let tab = vec![agent(&format!("late {at}"), plan)];
        fleet.hosts[1].spaces[0].tabs.push(tab);
    }
    let mut screen = launch(&fleet, keys("pro13"));
    screen.hands.wait(Duration::from_secs(4));
    settings(&mut screen, "settings-screen-new");
    screen.hands.wait(Duration::from_secs(4));
    assert!(take_sounds().is_empty(), "nobody began to wait");
    for (n, at) in late.into_iter().enumerate() {
        while take_sounds().is_empty() {
            assert!(screen.world.now() < at + 3., "{at}: no sound");
            screen.hands.frame();
        }
        let after = screen.world.now() - at;
        assert!((0. ..0.35).contains(&after), "{at}: {after} s later");
        screen.hands.wait(Duration::from_millis(300));
        assert!(says(&mut screen, &format!("{} waiting", n + 3)));
    }
    // Whoever began to wait with the screen as before is no news either.
    settings(&mut screen, "settings-screen-as-before");
    assert!(screen.world.now() < unseen);
    screen.hands.wait(Duration::from_secs(6));
    settings(&mut screen, "settings-screen-new");
    assert!(take_sounds().is_empty());
    assert!(says(&mut screen, "7 waiting"));
}

/// What the lab chose before the app started is drawn, whatever Settings say.
#[test]
#[ignore = "UX lab"]
fn settings_do_not_change_what_the_lab_chose() {
    for chosen in [Design::default(), Design::new_screen()] {
        let mut screen = launch(&fleet(), keys("pro13"));
        screen.hands.wait(Duration::from_secs(4));
        choose(chosen.clone());
        for to in [ScreenDesign::New, ScreenDesign::AsBefore, ScreenDesign::New] {
            draw(&mut screen, to);
            assert_eq!(current(), chosen);
        }
        press(&mut screen, "shell-footer-settings", 0.6);
        press(&mut screen, "settings-page-sidebar", 0.4);
        assert!(!names(&mut screen, "settings-sidebar-Roomy").is_empty());
        assert!(names(&mut screen, "settings-screen").is_empty());
    }
}
