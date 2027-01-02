//! The complete app in a browser canvas, on one thread, against the
//! simulated fleet in the same wasm module (docs/ux-lab.md). The page gives
//! the fonts, the design and the fleet, and is told what reached the agents.
//!
//! Only `scripts/ux-lab/web/build.py` sets `cfg(ux_web)`; it also gives this
//! file its browser dependencies and a std whose threads take turns.
use super::{ROOT, WORLD, fleet::FleetSpec, search_view::Desk, world::World};
use crate::{
    app::Smoke,
    hosts::SavedHosts,
    launch_restore::{Entry, LaunchRestore, Record},
    setup::Reply,
    shell::{
        HerdrKind,
        herdr2_frame::HERDR2_SESSION,
        search::results::{self, RowTable},
    },
};
use gpui::{
    App, AppContext as _, Application, Context, Entity, Window, WindowHandle, WindowOptions, point,
    px,
};
use gpui_web::{CanvasFontFallback, WebBackendPreference, WebPlatform};
use std::{
    collections::BTreeMap,
    rc::Rc,
    sync::{Arc, PoisonError},
    time::{Duration, Instant},
};
use wasm_bindgen::prelude::*;

/// How often the app's and the fleet's threads get the browser's thread, and
/// for how long at once, so that a frame of 16 ms is still drawn in time.
const TURN: Duration = Duration::from_millis(4);
const TURN_AT_MOST: Duration = Duration::from_millis(6);
/// How often the page is told what happened.
const NEWS: Duration = Duration::from_millis(32);
/// How often the app is asked whether it lists the whole fleet, and how long
/// the page waits for that at most.
const LISTED: Duration = Duration::from_millis(200);
const CONNECTS: Duration = Duration::from_secs(30);

#[wasm_bindgen]
extern "C" {
    /// The font file number `index`, until there are no more.
    #[wasm_bindgen(js_namespace = lab, js_name = font)]
    fn page_font(index: u32) -> Option<Vec<u8>>;
    /// The design as JSON; nothing is the design of the commit itself.
    #[wasm_bindgen(js_namespace = lab, js_name = design)]
    fn page_design() -> Option<String>;
    #[wasm_bindgen(js_namespace = lab, js_name = fleet)]
    fn page_fleet() -> String;
    /// Whether to draw with WebGL2 although the browser has WebGPU.
    #[wasm_bindgen(js_namespace = lab, js_name = webgl)]
    fn page_webgl() -> bool;
    /// The window is open; the hosts are still being connected.
    #[wasm_bindgen(js_namespace = lab, js_name = ready)]
    fn page_ready(milliseconds: f64);
    /// The app lists every space and agent of the fleet, or a host is down.
    #[wasm_bindgen(js_namespace = lab, js_name = connected)]
    fn page_connected();
    /// New entries of the fleet's log, as a JSON list. The event `shown` is
    /// added here: the app's terminal column shows that agent from now on.
    /// `now` is the fleet's clock, seconds, as in every entry's `at`.
    #[wasm_bindgen(js_namespace = lab, js_name = log)]
    fn page_log(entries: String, now: f64);
    /// Gives the page a way to ask which control a touch at x, y reaches: its
    /// selector, else its id, as the lab's `Screen::control_at` names it.
    #[wasm_bindgen(js_namespace = lab, js_name = controls)]
    fn page_controls(name_at: &Closure<dyn Fn(f32, f32) -> String>);
}

/// Time to finish work after the app leaves the screen: a page has it always.
pub(crate) struct BackgroundTask;

impl BackgroundTask {
    pub(crate) fn begin(_: &str) -> Option<Self> {
        Some(Self)
    }
}

/// Ends the start with a message the page can show.
fn failed(what: &str, error: &dyn std::fmt::Display) -> ! {
    wasm_bindgen::throw_str(&format!("{what}: {error}"))
}

pub(crate) fn run() {
    let began = Instant::now();
    gpui_web::init_logging();
    let backend = if page_webgl() {
        WebBackendPreference::WebGl
    } else {
        WebBackendPreference::Auto
    };
    let platform = Rc::new(WebPlatform::new_with_backend_and_font_fallback(
        false,
        backend,
        CanvasFontFallback::EmojiAndCjk,
    ));
    let design = page_design().map_or(Ok(serde_json::Value::Null), |text| {
        serde_json::from_str(&text)
    });
    if let Err(error) = design.and_then(|design| super::choose(&design)) {
        failed("design", &error);
    }
    let fleet: FleetSpec = match serde_json::from_str(&page_fleet()) {
        Ok(fleet) => fleet,
        Err(error) => failed("fleet", &error),
    };
    // The app keeps its layouts in the memory of the page.
    let layouts = std::env::temp_dir().join("layouts");
    if std::fs::create_dir_all(&layouts).is_ok() {
        *ROOT.lock().unwrap_or_else(PoisonError::into_inner) = Some(layouts);
    }
    let world = World::new(&fleet);
    *WORLD.lock().unwrap_or_else(PoisonError::into_inner) = Some(world.clone());
    Application::with_platform(platform).run(move |cx: &mut App| {
        let fonts = (0..).map_while(page_font).map(Into::into).collect();
        if let Err(error) = cx.text_system().add_fonts(fonts) {
            failed("fonts", &error);
        }
        let (window, app) = open(&fleet, cx).unwrap_or_else(|error| failed("window", &error));
        tell_controls(window, cx);
        let members = members(&fleet);
        page_ready(began.elapsed().as_secs_f64() * 1e3);
        cx.spawn(async move |cx| {
            let (mut told, mut connected) = (Told::default(), false);
            let opened = Instant::now();
            let (mut last, mut asked) = (opened, opened);
            loop {
                cx.background_executor().timer(TURN).await;
                // Each round runs every thread that may go on, once.
                let turn = Instant::now();
                for _ in 0..8 {
                    std::thread::yield_now();
                    if turn.elapsed() > TURN_AT_MOST {
                        break;
                    }
                }
                if last.elapsed() < NEWS {
                    continue;
                }
                last = Instant::now();
                if !connected && asked.elapsed() > LISTED {
                    asked = last;
                    connected = opened.elapsed() > CONNECTS
                        || app.update(cx, |app, _| listed(app)) >= members;
                    if connected {
                        world.begin();
                        page_connected();
                    }
                }
                if let Some((host, terminals)) = app.read_with(cx, |app, _| shown_terminals(app)) {
                    world.shows(&host, terminals);
                }
                let news = told.news(&world);
                if !news.is_empty() {
                    page_log(serde_json::Value::from(news).to_string(), world.now());
                }
            }
        })
        .detach();
    });
}

/// The page asks before the app sees the touch, never from inside the app.
fn tell_controls(window: WindowHandle<Desk>, cx: &App) {
    let cx = cx.to_async();
    let name_at: Closure<dyn Fn(f32, f32) -> String> = Closure::new(move |x, y| {
        let found = window.update(&mut cx.clone(), |_, window, _| {
            window.drawn_name_at(point(px(x), px(y)))
        });
        found.ok().flatten().unwrap_or_default()
    });
    page_controls(&name_at);
    name_at.forget();
}

/// The host and the terminals the terminal column shows (as in `screen.rs`).
fn shown_terminals(app: &Smoke) -> Option<(String, Vec<String>)> {
    let surface = app.terminal.live.surface.as_ref()?;
    let panes = surface.panes.iter().map(|pane| pane.pane_id.clone());
    Some((app.terminal.reconnect.target.clone(), panes.collect()))
}

/// What the page was told: how many events of each host, and how many views.
/// By host, because one host's clock may be read a little before another's.
#[derive(Default)]
struct Told {
    events: BTreeMap<String, usize>,
    views: usize,
}

impl Told {
    fn news(&mut self, world: &World) -> Vec<serde_json::Value> {
        let mut news = Vec::new();
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        for entry in world.log() {
            let count = seen.entry(entry.host.clone()).or_default();
            *count += 1;
            let told = self.events.get(&entry.host).copied().unwrap_or_default();
            if *count > told {
                news.extend(serde_json::to_value(entry).ok());
            }
        }
        self.events = seen;
        let shown = world.shown();
        for view in shown.iter().skip(self.views) {
            news.extend(view.terminals.iter().map(|agent| {
                serde_json::json!({"at": view.at, "host": view.host, "agent": agent,
                    "event": "shown"})
            }));
        }
        self.views = shown.len();
        news
    }
}

/// How many spaces and agents the app lists, found as its search finds them.
fn listed(app: &mut Smoke) -> usize {
    let (found, _) = results::build(app, "", &mut RowTable::default());
    let items = found.sections.iter().map(|section| section.items.len());
    items.sum()
}

/// The spaces and agents of the fleet; a plain shell is no agent.
fn members(fleet: &FleetSpec) -> usize {
    let spaces = || fleet.hosts.iter().flat_map(|host| &host.spaces);
    let agents = spaces().flat_map(|space| space.tabs.iter().flatten());
    spaces().count() + agents.filter(|agent| !agent.app.is_empty()).count()
}

/// Launches the app with the fleet's hosts saved and open, as a launch in the
/// morning restores them (`Screen::boot` does the same without a display).
fn open(fleet: &FleetSpec, cx: &mut App) -> gpui::Result<(WindowHandle<Desk>, Entity<Smoke>)> {
    let hosts: Vec<String> = fleet.hosts.iter().map(|h| h.name.clone()).collect();
    let mut entries = hosts.iter().map(|host| Entry {
        host: host.clone(),
        kind: HerdrKind::Herdr2,
        space: Some(HERDR2_SESSION.into()),
    });
    let record = Record {
        selected: entries.next(),
        others: entries.collect(),
    };
    let saved = SavedHosts {
        selected: hosts.first().cloned().unwrap_or_default(),
        targets: hosts,
        ..Default::default()
    };
    let window = cx.open_window(WindowOptions::default(), |window, cx| {
        cx.new(|cx| Desk::new(window, cx))
    })?;
    let app = window.read_with(cx, |desk, _| desk.app.clone())?;
    let start = |this: &mut Smoke, window: &mut Window, cx: &mut Context<Smoke>| {
        window.activate_window();
        this.follow_lifecycle(cx);
        let root = std::env::temp_dir().join("yebisu");
        let settings = std::fs::create_dir_all(&root)
            .map_err(crate::Error::from)
            .and_then(|()| crate::settings::SettingsHost::open(root));
        match settings {
            Ok(settings) => this.settings = Some(settings),
            Err(error) => this.settings_error = Some(error.to_string()),
        }
        this.setup.apply(Ok(Reply::Hosts(saved, String::new())));
        this.setup.loaded = true;
        this.setup.status.clear();
        this.redial.enabled = true;
        this.launch = LaunchRestore::loaded(Some(record));
        let spaces = |_: &str| Ok(std::iter::once(HERDR2_SESSION.to_owned()).collect());
        this.launch.probe = Some(Arc::new(spaces));
        this.launch.running_probe = Some(Arc::new(spaces));
        this.focus.clone().focus(window, cx);
        cx.notify();
    };
    window.update(cx, |_, window, cx| {
        app.update(cx, |this, cx| start(this, window, cx));
    })?;
    Ok((window, app))
}
