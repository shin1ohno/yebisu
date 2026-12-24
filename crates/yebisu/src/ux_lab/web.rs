//! The complete app in a browser canvas, on one thread, against the
//! simulated fleet in the same wasm module (docs/ux-lab.md). The page gives
//! the fonts, the design and the fleet, and is told what reached the agents.
//!
//! Only `scripts/ux-lab/web/build.py` sets `cfg(ux_web)`; it also gives this
//! file its browser dependencies and a std whose threads take turns.
use super::{WORLD, fleet::FleetSpec, host::World, search_view::Desk};
use crate::{
    app::Smoke,
    hosts::SavedHosts,
    launch_restore::{Entry, LaunchRestore, Record},
    setup::Reply,
    shell::{HerdrKind, herdr2_frame::HERDR2_SESSION},
};
use gpui::{App, AppContext as _, Application, Context, Entity, Window, WindowOptions};
use gpui_web::{CanvasFontFallback, WebBackendPreference, WebPlatform};
use std::{
    rc::Rc,
    sync::{Arc, PoisonError},
    time::{Duration, Instant},
};
use wasm_bindgen::prelude::*;

/// How often the app's and the fleet's threads get the browser's thread, and
/// for how long at once, so that a frame of 16 ms is still drawn in time.
const TURN: Duration = Duration::from_millis(4);
const TURN_AT_MOST: Duration = Duration::from_millis(6);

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
    /// Every host has told its agents' states: the fleet is on the screen.
    #[wasm_bindgen(js_namespace = lab, js_name = connected)]
    fn page_connected();
    /// New entries of the fleet's log, as a JSON list.
    #[wasm_bindgen(js_namespace = lab, js_name = log)]
    fn page_log(entries: String);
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
    let world = World::new(&fleet);
    *WORLD.lock().unwrap_or_else(PoisonError::into_inner) = Some(world.clone());
    Application::with_platform(platform).run(move |cx: &mut App| {
        let fonts = (0..).map_while(page_font).map(Into::into).collect();
        if let Err(error) = cx.text_system().add_fonts(fonts) {
            failed("fonts", &error);
        }
        let app = open(&fleet, cx).unwrap_or_else(|error| failed("window", &error));
        let hosts = fleet.hosts.len();
        page_ready(began.elapsed().as_secs_f64() * 1e3);
        cx.spawn(async move |cx| {
            let (mut told, mut connected) = (0, false);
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
                if !connected && app.read_with(cx, |app, _| listed(app) == hosts) {
                    connected = true;
                    page_connected();
                }
                let log = world.log();
                if let Some(news) = log.get(told..).filter(|news| !news.is_empty()) {
                    page_log(serde_json::to_string(news).unwrap_or_default());
                    told = log.len();
                }
            }
        })
        .detach();
    });
}

/// How many hosts are connected and have told their agents' states.
fn listed(app: &Smoke) -> usize {
    std::iter::once(&app.terminal)
        .chain(app.board.hidden_core.values())
        .filter(|view| {
            let core = view.core.as_ref();
            core.is_some_and(|core| core.statuses().is_some())
        })
        .count()
}

/// Launches the app with the fleet's hosts saved and open, as a launch in the
/// morning restores them (`Screen::boot` does the same without a display).
fn open(fleet: &FleetSpec, cx: &mut App) -> gpui::Result<Entity<Smoke>> {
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
    Ok(app)
}
