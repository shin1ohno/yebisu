//! The gallery over a remote window: fingers and keys on one side, a host played
//! by hand on the other. What the rules decide is tested beside them (`model`,
//! `shelf`, `picture`).
use super::*;
use crate::{
    question::CALM,
    remote_scene::{
        SurfaceEvent,
        tests::{
            stage::{Stage, WINDOW, app, network, regions},
            support::{self, Outcome},
        },
    },
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui::{
    Bounds, EntityInputHandler as _, Modifiers, Pixels, ScrollDelta, ScrollEvent, TouchPhase,
    point, size,
};
use image::{DynamicImage, ImageFormat, RgbaImage};
use std::{
    cell::RefCell,
    io::Cursor,
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use yebisu_scene_client::{Fault, Insets};
use yebisu_scene_wire::{
    GalleryAsk, GalleryFacts, GalleryItem, GalleryKind, GalleryStep, GalleryTool, Notes,
};

mod cards;
mod flow;
mod sizes;

/// Everything a finger can press, wherever it is.
const CONTROLS: [&str; 25] = [
    "gallery-again",
    "gallery-back",
    "gallery-close",
    "gallery-close-it",
    "gallery-dial",
    "gallery-install",
    "gallery-kind-All",
    "gallery-kind-Installed",
    "gallery-kind-Layouts",
    "gallery-kind-Mods",
    "gallery-more",
    "gallery-no",
    "gallery-open",
    "gallery-read-again",
    "gallery-remove",
    "gallery-row-0",
    "gallery-search",
    "gallery-source",
    "gallery-start",
    "gallery-stop",
    "gallery-switch",
    "gallery-update",
    "gallery-way-0",
    "gallery-way-1",
    "gallery-yes",
];

pub(super) fn item(at: usize) -> GalleryItem {
    GalleryItem {
        key: format!("layouts:somebody/entry-{at}/"),
        kind: GalleryKind::Layout,
        name: format!("Entry {at}"),
        author: "somebody".into(),
        summary: "Puts the agents beside the terminal and shows what each of them does".into(),
        stars: 12,
        ..GalleryItem::default()
    }
}

fn installed(at: usize) -> GalleryItem {
    GalleryItem {
        installed: true,
        ..item(at)
    }
}

pub(super) fn facts(picture: &str) -> Box<GalleryFacts> {
    Box::new(GalleryFacts {
        hash: "5f".repeat(32),
        source: "https://github.com/somebody/entry/tree/0123456789".into(),
        licence: "MIT".into(),
        runs: vec!["git".into(), "gh".into()],
        hosts: vec!["api.example.net".into()],
        writes_files: true,
        tools: vec![GalleryTool {
            name: "jq".into(),
            command: "brew install jq".into(),
            missing: true,
        }],
        others: vec!["other/mods at 0123".into()],
        notes: vec!["It runs shell scripts.".into()],
        picture: picture.into(),
        steps: vec![GalleryStep {
            title: "Build it".into(),
            command: "cargo install --path .".into(),
            folder: "its own folder".into(),
            ..GalleryStep::default()
        }],
        yours: vec!["Log in with `gh auth login`.".into()],
        left_out: vec!["sudo apt install x: it wants an administrator.".into()],
        ..GalleryFacts::default()
    })
}

fn details(item: GalleryItem, picture: &str) -> GalleryAnswer {
    GalleryAnswer::Details {
        item,
        text: "Puts the agents beside the terminal.".into(),
        needs: vec!["Starts programs of this host: git, gh.".into()],
        facts: facts(picture),
    }
}

fn approval(item: GalleryItem, hash: &str) -> GalleryAnswer {
    let mut facts = facts("");
    facts.hash = hash.into();
    GalleryAnswer::Approval {
        item,
        statement: "The code of somebody runs on this host as you. There is no sandbox.".into(),
        needs: vec!["Starts programs of this host: git, gh.".into()],
        facts,
    }
}

fn done(item: GalleryItem, ways: &[&str]) -> GalleryAnswer {
    GalleryAnswer::Done {
        item,
        ways: ways.iter().map(|way| (*way).to_owned()).collect(),
        notes: Vec::new(),
    }
}

/// The window with the gallery over it.
struct Hall<'a> {
    stage: Stage<'a>,
    /// Nobody answers a dial now.
    is_down: Arc<AtomicBool>,
    said: Rc<RefCell<Vec<SurfaceEvent>>>,
}

impl<'a> Hall<'a> {
    /// The gallery is open and has asked for its first page.
    fn new(cx: &'a mut gpui::TestAppContext) -> Outcome<Self> {
        let around = Around {
            hardware_keyboard: true,
            ..Around::default()
        };
        let is_down = Arc::new(AtomicBool::new(false));
        let (mut dial, hosts) = network();
        let down = is_down.clone();
        let dial = move || match down.load(Ordering::SeqCst) {
            true => Err(Fault::Unreachable),
            false => dial(),
        };
        let stage = Stage::on(cx, around, support::one_ping(), Box::new(dial), hosts)?;
        let said: Rc<RefCell<Vec<SurfaceEvent>>> = Rc::default();
        let (kept, surface) = (said.clone(), stage.surface.clone());
        stage.cx.update(|_, cx| {
            cx.subscribe(&surface, move |_, event: &SurfaceEvent, _| {
                kept.borrow_mut().push(event.clone());
            })
            .detach();
        });
        let mut hall = Self {
            stage,
            is_down,
            said,
        };
        hall.click("remote-gallery")?;
        Ok(hall)
    }

    /// With this many rows, whose first page is here.
    fn with_rows(cx: &'a mut gpui::TestAppContext, rows: usize) -> Outcome<Self> {
        let mut hall = Self::new(cx)?;
        hall.answer_list(rows)?;
        hall.until("the rows", |gallery| {
            gallery.model.shelf.rows() == Some(rows)
        })?;
        hall.settle()?;
        Ok(hall)
    }

    fn gallery(&mut self) -> Outcome<Entity<Gallery>> {
        let gallery = self.stage.read(|surface| surface.gallery().cloned());
        Ok(gallery.ok_or("no gallery")?)
    }

    fn read<T>(&mut self, read: impl FnOnce(&Gallery) -> T) -> Outcome<T> {
        let gallery = self.gallery()?;
        Ok(gallery.read_with(self.stage.cx, |gallery, _| read(gallery)))
    }

    fn act<T>(
        &mut self,
        act: impl FnOnce(&mut Gallery, &mut Window, &mut Context<Gallery>) -> T,
    ) -> Outcome<T> {
        let gallery = self.gallery()?;
        let done = self
            .stage
            .cx
            .update(|window, cx| gallery.update(cx, |this, cx| act(this, window, cx)));
        self.stage.cx.run_until_parked();
        Ok(done)
    }

    fn until(&mut self, what: &str, done: impl Fn(&Gallery) -> bool) -> Outcome {
        let gallery = self.gallery()?;
        let end = Instant::now() + support::PATIENCE;
        loop {
            self.stage.cx.run_until_parked();
            if gallery.read_with(self.stage.cx, |gallery, _| done(gallery)) {
                return Ok(());
            }
            if Instant::now() > end {
                return Err(format!("never: {what}").into());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn bounds(&mut self, name: &'static str) -> Option<Bounds<Pixels>> {
        self.stage.cx.debug_bounds(name)
    }

    fn click(&mut self, name: &'static str) -> Outcome {
        let at = self.bounds(name).ok_or(name)?.center();
        self.stage.cx.simulate_click(at, Modifiers::default());
        self.stage.cx.run_until_parked();
        Ok(())
    }

    /// What the gallery asks for next.
    fn asked(&mut self) -> Outcome<(u32, GalleryAsk)> {
        self.stage.cx.run_until_parked();
        loop {
            match self.stage.said()? {
                ClientControl::Gallery { id, ask } => return Ok((id, ask)),
                // Of a test that changes the window.
                ClientControl::Resize { .. } => {}
                other => return Err(format!("no question: {other:?}").into()),
            }
        }
    }

    fn answer(&mut self, id: u32, answer: GalleryAnswer) -> Outcome {
        self.stage.host.say(&HostControl::Gallery { id, answer })
    }

    /// Answers a list that has to come next with `rows` entries in all, and lets
    /// the gallery hear it: it asks one question at a time.
    fn answer_list(&mut self, rows: usize) -> Outcome<(u32, GalleryAsk)> {
        let (id, ask) = self.asked()?;
        self.answer_page(id, &ask, rows)?;
        self.until("the answer", |gallery| !gallery.model.shelf.is_asked(id))?;
        Ok((id, ask))
    }

    fn answer_page(&mut self, id: u32, ask: &GalleryAsk, rows: usize) -> Outcome {
        let GalleryAsk::List { offset, limit, .. } = ask else {
            return Err(format!("no list: {ask:?}").into());
        };
        let from = *offset as usize;
        let page = from..rows.min(from + usize::from(*limit));
        self.answer(
            id,
            GalleryAnswer::List {
                total: rows as u32,
                offset: *offset,
                items: page.map(item).collect(),
                stopped: false,
                stale: String::new(),
            },
        )
    }

    /// Answers lists and details until nothing more is asked, and leaves deeds.
    fn settle(&mut self) -> Outcome {
        loop {
            self.stage.cx.run_until_parked();
            let mark = ClientControl::Leave { win: 4_000 };
            let uplink = self.read(|gallery| gallery.uplink.clone())?;
            uplink.ok_or("no uplink")?.send(mark.clone())?;
            let mut answered = Vec::new();
            loop {
                match self.stage.said()? {
                    heard if heard == mark => break,
                    ClientControl::Gallery { id, ask } => {
                        self.answer_reading(id, &ask)?;
                        answered.push(id);
                    }
                    ClientControl::Fetch { .. } => {}
                    other => return Err(format!("unexpected: {other:?}").into()),
                }
            }
            if answered.is_empty() {
                return Ok(());
            }
            self.until("the answers", |gallery| {
                let shelf = &gallery.model.shelf;
                !answered.iter().any(|id| shelf.is_asked(*id))
            })?;
        }
    }

    fn answer_reading(&mut self, id: u32, ask: &GalleryAsk) -> Outcome {
        match ask {
            GalleryAsk::List { .. } => {
                let rows = self.read(|gallery| gallery.model.shelf.rows())?;
                self.answer_page(id, ask, rows.unwrap_or(1))
            }
            GalleryAsk::Details { key } => {
                let item = self.read(|gallery| {
                    let entry = gallery.model.entry.as_ref();
                    entry.map(|entry| entry.item.clone())
                })?;
                let item = item.filter(|item| item.key == *key).ok_or("not chosen")?;
                self.answer(id, details(item, ""))
            }
            other => Err(format!("a deed: {other:?}").into()),
        }
    }

    /// The next deed; what is only read on the way is answered.
    fn deed(&mut self) -> Outcome<(u32, GalleryAsk)> {
        loop {
            let (id, ask) = self.asked()?;
            if matches!(ask, GalleryAsk::List { .. } | GalleryAsk::Details { .. }) {
                self.answer_reading(id, &ask)?;
            } else {
                return Ok((id, ask));
            }
        }
    }

    /// Chooses the first row and reads it.
    fn choose_first(&mut self) -> Outcome {
        self.click("gallery-row-0")?;
        self.settle()?;
        self.until("the entry", |gallery| {
            let entry = gallery.model.entry.as_ref();
            entry.is_some_and(|entry| matches!(entry.about, model::About::Known(_)))
        })
    }

    fn wait(&mut self, time: Duration) {
        self.stage.wait(time);
    }

    /// Goes through the card until its end is on the screen.
    fn read_card(&mut self) -> Outcome {
        for _ in 0..200 {
            self.stage.cx.run_until_parked();
            if self.read(|gallery| gallery.fold.is_read())? {
                return Ok(());
            }
            self.click("gallery-more")?;
        }
        Err("the card has no end".into())
    }

    /// What the app would show as a notice.
    fn notices(&self) -> Vec<String> {
        let said = self.said.borrow();
        let notices = said.iter().filter_map(|event| match event {
            SurfaceEvent::Notice(text) => Some(text.clone()),
            _ => None,
        });
        notices.collect()
    }

    fn is_shown(&mut self) -> Outcome<bool> {
        self.read(|gallery| gallery.is_shown)
    }

    fn resize(&mut self, width: f32, height: f32) {
        self.stage.cx.simulate_resize(size(px(width), px(height)));
        self.stage.cx.run_until_parked();
    }
}
