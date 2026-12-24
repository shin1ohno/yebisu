//! The app on a simulated iPad: launch, pictures and what a person can see.
use super::{
    WORLD,
    fleet::FleetSpec,
    fonts,
    hands::Hands,
    host::World,
    sight::{self, ReadingAtlas, ReadingRenderer, ReadingText, SeenMark, SeenText},
};
use crate::{
    app::Smoke,
    hosts::SavedHosts,
    launch_restore::{Entry, LaunchRestore, Record},
    setup::Reply,
    shell::{HerdrKind, herdr2_frame::HERDR2_SESSION},
};
use gpui::{AppContext as _, Bounds, HeadlessAppContext, Pixels, Point, px, size};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, PoisonError},
    time::Duration,
};

/// An iPad window as UIKit reports it, in points.
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
pub(crate) struct Device {
    pub(crate) name: String,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) safe_top: f32,
    pub(crate) safe_bottom: f32,
    /// Height of the docked software keyboard with its row of keys.
    pub(crate) keyboard: f32,
    pub(crate) hardware_keyboard: bool,
    /// 264 ppi at two pixels a point is 5.197; an iPad mini has 6.417.
    pub(crate) points_per_mm: f32,
}

impl Default for Device {
    fn default() -> Self {
        Self {
            name: "13-inch landscape".into(),
            width: 1376.0,
            height: 1032.0,
            safe_top: 24.0,
            safe_bottom: 20.0,
            keyboard: 403.0,
            hardware_keyboard: false,
            points_per_mm: 5.197,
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

/// A drawn control: what a touch at its visible part reaches.
#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct Control {
    /// The app's debug selector, else the element's own id (a tab's body, a
    /// host's title); a practised user knows what it does.
    pub(crate) name: String,
    /// The visible part, points.
    #[serde(serialize_with = "as_rect")]
    pub(crate) at: Bounds<Pixels>,
}

fn as_rect<S: serde::Serializer>(b: &Bounds<Pixels>, s: S) -> Result<S::Ok, S::Error> {
    let of = [b.origin.x, b.origin.y, b.size.width, b.size.height].map(f32::from);
    serde::Serialize::serialize(&of, s)
}

/// One look at the screen.
#[derive(Clone, Debug, Default)]
pub(crate) struct Look {
    pub(crate) texts: Vec<SeenText>,
    pub(crate) controls: Vec<Control>,
    /// Status dots and other small coloured marks without words.
    pub(crate) marks: Vec<SeenMark>,
}

/// What a person can call a control by: its selector, else its last id.
fn name_of(target: &gpui::DrawnTarget) -> Option<String> {
    let id = || target.element.as_ref()?.last().map(ToString::to_string);
    target.selector.clone().or_else(id)
}

pub(crate) struct Screen {
    pub(crate) hands: Hands,
    pub(crate) device: Device,
    pub(crate) world: World,
    text: Arc<ReadingText>,
    atlas: Arc<ReadingAtlas>,
}

impl Screen {
    /// Launches the app with the fleet's hosts saved and open, as a launch in
    /// the morning restores them.
    pub(crate) fn boot(fleet: &FleetSpec, device: Device) -> crate::Result<Self> {
        let world = World::new(fleet);
        *WORLD.lock().unwrap_or_else(PoisonError::into_inner) = Some(world.clone());
        let text = ReadingText::new(Arc::new(
            gpui_wgpu::CosmicTextSystem::new_without_system_fonts(fonts::SYSTEM),
        ));
        let atlas: Rc<RefCell<Option<Arc<ReadingAtlas>>>> = Rc::default();
        let slot = atlas.clone();
        let mut cx = HeadlessAppContext::with_platform(text.clone(), Arc::new(()), move || {
            let renderer = ReadingRenderer::new(Box::new(gpui_wgpu::WgpuHeadlessRenderer::new()?));
            *slot.borrow_mut() = Some(renderer.atlas.clone());
            Ok(Some(Box::new(renderer)))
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
        let window = outside(|| cx.open_window(bounds, |_, cx| cx.new(Smoke::new)))
            .map_err(|e| failed("window", e))?;
        let view = cx
            .update(|cx| window.entity(cx))
            .map_err(|e| failed("root view", e))?;
        let atlas = atlas.borrow().clone();
        let atlas = atlas.ok_or_else(|| failed("window", "no renderer"))?;
        let hands =
            Hands::new(cx, window.into(), view, &device).map_err(|e| failed("activate", e))?;
        let mut screen = Self {
            hands,
            device,
            world,
            text,
            atlas,
        };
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
        let view = self.hands.app.clone();
        let window = self.hands.window;
        self.hands
            .cx
            .update_window(window, |_, window, cx| {
                view.update(cx, |this, cx| {
                    let result = work(this, window, cx);
                    cx.notify();
                    result
                })
            })
            .map_err(|e| failed("app", e))
    }

    /// What the last frame shows. Reading costs simulated time only in the
    /// person who looks, not here.
    pub(crate) fn look(&mut self) -> crate::Result<Look> {
        let (atlas, text) = (self.atlas.clone(), self.text.clone());
        let window = self.hands.window;
        // The software keyboard is UIKit's and lies over the app.
        let bottom = px(self.device.height - self.hands.keyboard.inset());
        let look = self.hands.cx.update_window(window, |_, window, _| {
            let glyphs = sight::glyphs(window.drawn_scene(), window.scale_factor(), &atlas, &text);
            let mut controls = Vec::new();
            for hitbox in window.drawn_hitboxes() {
                let Some(target) = window.drawn_target(hitbox.id) else {
                    continue;
                };
                let Some(name) = name_of(target) else {
                    continue;
                };
                let mut at = hitbox.bounds.intersect(&hitbox.content_mask.bounds);
                at.size.height = at.size.height.min(bottom - at.origin.y);
                // Covered controls are not there for a finger.
                let open = !at.is_empty() && window.drawn_hits_at(at.center()).contains(&hitbox.id);
                if (target.click || target.press) && open {
                    controls.push(Control { name, at });
                }
            }
            let mut texts = sight::runs(glyphs, 0.5);
            texts.retain(|text| text.bounds.center().y < bottom);
            let mut marks = sight::marks(window.drawn_scene(), window.scale_factor());
            marks.retain(|mark| mark.at.center().y < bottom);
            Look {
                texts,
                controls,
                marks,
            }
        });
        look.map_err(|e| failed("look", e))
    }

    /// The control a touch at `at` would press, by the app's own hit test.
    pub(crate) fn control_at(&mut self, at: Point<Pixels>) -> Option<String> {
        let window = self.hands.window;
        let found = self.hands.cx.update_window(window, |_, window, _| {
            window.drawn_hits_at(at).iter().find_map(|id| {
                let target = window.drawn_target(*id)?;
                (target.click || target.press)
                    .then(|| name_of(target))
                    .flatten()
            })
        });
        found.ok().flatten()
    }

    /// The frame as the iPad would show it, in device pixels.
    pub(crate) fn picture(&mut self) -> crate::Result<image::RgbaImage> {
        let window = self.hands.window;
        let cx = &mut self.hands.cx;
        outside(|| cx.capture_screenshot(window)).map_err(|e| failed("picture", e))
    }
}
