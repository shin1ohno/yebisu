//! The app on a simulated iPad: boot, simulated time, frames and pictures.
use super::{WORLD, fleet::FleetSpec, fonts, host::World};
use crate::{
    app::Smoke,
    hosts::SavedHosts,
    launch_restore::{Entry, LaunchRestore, Record},
    setup::Reply,
    shell::{HerdrKind, herdr2_frame::HERDR2_SESSION, key_band::bar},
};
use gpui::{
    AnyWindowHandle, AppContext as _, Edges, Entity, HeadlessAppContext, TestAppContext,
    VisualTestContext, WindowInsets, px, size,
};
use std::{
    sync::{Arc, PoisonError},
    time::{Duration, Instant},
};

/// One step of simulated time: two frames of a 120 Hz iPad.
const STEP: Duration = Duration::from_millis(16);

/// An iPad window as UIKit reports it, in points.
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub(crate) struct Device {
    pub(crate) name: String,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) safe_top: f32,
    pub(crate) safe_bottom: f32,
    /// Height of the docked software keyboard with its bar.
    pub(crate) keyboard: f32,
    pub(crate) hardware_keyboard: bool,
    pub(crate) points_per_mm: f32,
}

impl Device {
    pub(crate) fn pro13() -> Self {
        Self {
            name: "13-inch landscape".into(),
            width: 1376.0,
            height: 1032.0,
            safe_top: 24.0,
            safe_bottom: 20.0,
            keyboard: 403.0,
            hardware_keyboard: false,
            points_per_mm: 264.0 / 2.0 / 25.4,
        }
    }
}

/// Runs `work` in real time, outside the virtual clock
/// (scripts/ux-lab/virtual_clock.c reads the two marked sleeps): software
/// Vulkan has threads of its own.
fn outside<R>(work: impl FnOnce() -> R) -> R {
    std::thread::sleep(Duration::from_nanos(999_999_001));
    let result = work();
    std::thread::sleep(Duration::from_nanos(999_999_002));
    result
}

fn failed(what: &str, error: impl std::fmt::Display) -> crate::Error {
    std::io::Error::other(format!("{what}: {error}")).into()
}

pub(crate) struct Screen {
    pub(crate) cx: HeadlessAppContext,
    pub(crate) window: AnyWindowHandle,
    pub(crate) view: Entity<Smoke>,
    pub(crate) device: Device,
    pub(crate) world: World,
    pub(crate) keyboard_up: bool,
}

impl Screen {
    /// Launches the app with the fleet's hosts saved and open, as a morning
    /// launch restores them.
    pub(crate) fn boot(fleet: &FleetSpec, device: Device) -> crate::Result<Self> {
        let world = World::new(fleet);
        *WORLD.lock().unwrap_or_else(PoisonError::into_inner) = Some(world.clone());
        let text = Arc::new(gpui_wgpu::CosmicTextSystem::new_without_system_fonts(
            fonts::SYSTEM,
        ));
        let mut cx = HeadlessAppContext::with_platform(text, Arc::new(()), || {
            Ok(Some(Box::new(gpui_wgpu::WgpuHeadlessRenderer::new()?)))
        });
        cx.allow_parking();
        let faces = fonts::load()?;
        cx.update(|cx| cx.text_system().add_fonts(faces))
            .map_err(|e| failed("fonts", e))?;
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
        let bounds = size(px(device.width), px(device.height));
        let window = outside(|| {
            cx.open_window(bounds, |window, cx| {
                window.activate_window();
                cx.new(Smoke::new)
            })
        })
        .map_err(|e| failed("window", e))?;
        let view = cx
            .update(|cx| window.entity(cx))
            .map_err(|e| failed("root view", e))?;
        let mut screen = Self {
            cx,
            window: window.into(),
            view,
            device,
            world,
            keyboard_up: false,
        };
        screen.set_insets();
        screen.app(|this, window, cx| {
            this.follow_lifecycle(cx);
            this.setup.apply(Ok(Reply::Hosts(saved, String::new())));
            this.setup.loaded = true;
            this.setup.status.clear();
            this.redial.enabled = true;
            this.launch = LaunchRestore::loaded(Some(record));
            let spaces = |_: &str| Ok(std::iter::once(HERDR2_SESSION.to_owned()).collect());
            this.launch.probe = Some(Arc::new(spaces));
            this.launch.running_probe = Some(Arc::new(spaces));
            this.focus.clone().focus(window, cx);
        })?;
        Ok(screen)
    }

    /// Works on the root view, as an event handler of the app would.
    pub(crate) fn app<R>(
        &mut self,
        work: impl FnOnce(&mut Smoke, &mut gpui::Window, &mut gpui::Context<Smoke>) -> R,
    ) -> crate::Result<R> {
        let view = self.view.clone();
        let window = self.window;
        self.cx
            .update(|cx| {
                window.update(cx, |_, window, cx| {
                    view.update(cx, |this, cx| {
                        let result = work(this, window, cx);
                        cx.notify();
                        result
                    })
                })
            })
            .map_err(|e| failed("app", e))
    }

    fn set_insets(&mut self) {
        let device = self.device.clone();
        let up = self.keyboard_up;
        let _ = self.app(|this, _, _| {
            let ime = if up { device.keyboard } else { 0.0 };
            this.shell.fit.insets = Some(WindowInsets {
                safe_area: Edges {
                    top: px(device.safe_top),
                    bottom: px(device.safe_bottom),
                    ..Edges::default()
                },
                ime: Edges {
                    bottom: px(ime),
                    ..Edges::default()
                },
                ..WindowInsets::default()
            });
            this.shell.fit.keyboard_placement = if up {
                bar::Placement::Docked
            } else {
                bar::Placement::Hidden
            };
            this.shell.fit.hardware_keyboard_attached = device.hardware_keyboard;
        });
    }

    /// GPUI's own test driver over the same app, for input and bounds.
    pub(crate) fn driver<R>(&mut self, work: impl FnOnce(&mut VisualTestContext) -> R) -> R {
        let mut test = TestAppContext::single();
        test.app = self.cx.app.clone();
        test.background_executor = self.cx.background_executor.clone();
        test.foreground_executor = self.cx.foreground_executor.clone();
        let mut driver = VisualTestContext::from_window(self.window, &test);
        work(&mut driver)
    }

    /// Lets one step of simulated time pass for the app and the fleet.
    pub(crate) fn step(&mut self) {
        std::thread::sleep(STEP);
        let behind = Instant::now().saturating_duration_since(self.cx.background_executor.now());
        self.cx.advance_clock(behind);
        self.cx.run_until_parked();
        let window = self.window;
        self.cx.update(|cx| {
            let _ = window.update(cx, |_, window, cx| window.simulate_next_frame(cx));
        });
        self.cx.run_until_parked();
    }

    pub(crate) fn run_for(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.step();
        }
    }

    /// The frame as the iPad would show it, in device pixels.
    pub(crate) fn picture(&mut self) -> crate::Result<image::RgbaImage> {
        let window = self.window;
        let cx = &mut self.cx;
        outside(|| cx.capture_screenshot(window)).map_err(|e| failed("picture", e))
    }
}
