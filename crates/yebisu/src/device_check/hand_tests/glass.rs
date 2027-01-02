//! What a hand does beyond a tap and a key: it drags, holds, hovers and clicks with a
//! pointer, turns the software keyboard on, and goes through the rounds of a cycle.
//! Places are those of what was drawn ([`Ipad::text`], [`Ipad::part`]), so a play says
//! what it aims at and not where that is.
use super::{
    ipad::{Ipad, Moment},
    keyboard::Route,
    session::{Hand, card},
};
use crate::{
    device_check::{recorder::says, view_model::Card},
    shell::key_band::bar::Placement,
};
use gpui::{
    Bounds, Edges, MouseButton, Pixels, Point, ScrollDelta, ScrollEvent, TouchPhase, WindowInsets,
    point, px, size,
};
use unicode_width::UnicodeWidthStr as _;
use yebisu_check::{
    catalog::cycle::{Round, Target},
    checks::Pattern,
    event::{Event, Pointer, Rect, TouchPhase as Contact},
    session::Asked,
};

/// GPUI takes a finger that stays for 500 ms for a hold.
const HOLD: u64 = 600;
/// The SDK's first repeat comes after 15 frames of 33 ms, the next ones with each.
const BEFORE_REPEATS: u64 = 15 * 33;

/// The keyboard on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Soft {
    /// Put away, with nothing attached.
    Hidden,
    /// At the bottom, so many points high with its bar.
    Docked(f32),
    /// Off the bottom edge, whole or split: UIKit tells no difference.
    Undocked,
    Floating,
    /// A hardware keyboard is attached, and the one on the screen is away.
    Hardware,
}

impl Ipad<'_> {
    // ---- where things are

    /// The cells of `text` in the pane with the focus, as they were drawn last: the
    /// middle of its first one and of its last one.
    #[track_caller]
    pub(super) fn text(&mut self, text: &str) -> (Point<Pixels>, Point<Pixels>) {
        let found = self.app(|this, _, _| {
            let geometry = this.terminal.geometry;
            let (_, surface) = this.terminal.coherent_frame()?;
            let frame = match &surface.popup {
                Some(popup) => popup.frame.clone(),
                None => surface.frame.clone(),
            };
            let width = usize::from(frame.width);
            let pane = surface.panes.iter().find(|pane| pane.focused);
            let area = pane.filter(|_| surface.popup.is_none());
            let inside = |column: usize| {
                area.is_none_or(|pane| {
                    let left = usize::from(pane.inner_rect.x);
                    (left..left + usize::from(pane.inner_rect.width)).contains(&column)
                })
            };
            frame
                .cells
                .chunks(width)
                .enumerate()
                .find_map(|(row, cells)| {
                    // Each character with the column it begins in.
                    let mut line = String::new();
                    let mut columns = Vec::new();
                    let drawn = cells
                        .iter()
                        .enumerate()
                        .filter(|(column, _)| inside(*column));
                    // A wide character covers the cell behind it.
                    let mut covered = 0;
                    for (column, cell) in drawn {
                        if column < covered {
                            continue;
                        }
                        covered = column + cell.symbol.width();
                        for letter in cell.symbol.chars() {
                            line.push(letter);
                            columns.push(column);
                        }
                    }
                    let at = line.find(text)?;
                    let first = line[..at].chars().count();
                    let last = first + text.chars().count() - 1;
                    let middle = |index: usize| {
                        let cell = (
                            u16::try_from(*columns.get(index)?).ok()?,
                            u16::try_from(row).ok()?,
                        );
                        Some(geometry.cell_bounds(&surface, cell)?.center())
                    };
                    Some((middle(first)?, middle(last)?))
                })
        });
        found.unwrap_or_else(|| panic!("{text} is not in\n{}", self.rows().join("\n")))
    }

    /// Where a part of the app was drawn last, by its name in the record
    /// (`setting:compact`).
    pub(super) fn part(&mut self, part: &str) -> Option<Bounds<Pixels>> {
        let record = self.app(|this, _, _| {
            let run = this.device_check.run()?;
            Some((run.session.saved()?.record, this.text_scale.in_force))
        });
        let (record, scale) = record?;
        let mut drawn = record.iter().rev().filter_map(|event| match &event.event {
            Event::Drawn { part: name, .. } if name == part => Some(event.event.visible()),
            _ => None,
        });
        // The record counts in the iPad's points.
        let rect = drawn.next()??;
        let [x, y, w, h] = [rect.x, rect.y, rect.w, rect.h].map(|side| px(side / scale));
        Some(Bounds::new(point(x, y), size(w, h)))
    }

    /// A finger on the middle of a part, once it is drawn.
    #[track_caller]
    pub(super) fn finger_on_part(&mut self, part: &str) {
        self.until(|ipad| ipad.part(part).is_some());
        let at = self.part(part);
        let at = at.unwrap_or_else(|| panic!("{part} is not drawn"));
        self.touch(at.center());
        self.wait(100);
    }

    // ---- a finger

    /// A finger comes down at the first place, goes along the others and goes up.
    pub(super) fn finger_drag(&mut self, along: &[Point<Pixels>]) {
        self.drag(0, along);
    }

    /// The same, but it stays where it came down until iPadOS takes that for a hold.
    /// With one place it only holds.
    pub(super) fn hold_and_drag(&mut self, along: &[Point<Pixels>]) {
        self.drag(HOLD, along);
    }

    fn drag(&mut self, stays: u64, along: &[Point<Pixels>]) {
        let (Some(first), Some(last)) = (along.first(), along.last()) else {
            return;
        };
        self.moves();
        self.contact(TouchPhase::Started, *first);
        self.wait(stays);
        if stays >= HOLD {
            self.bend(Moment::Held);
        }
        for (from, to) in along.iter().zip(along.iter().skip(1)) {
            // A finger is seen on its way, not only where it stops.
            for step in 1..=4_u8 {
                let at = *from + (*to - *from) * (f32::from(step) / 4.);
                self.contact(TouchPhase::Moved, at);
                self.wait(33);
            }
        }
        // A finger that rests before it goes up does not flick.
        self.wait(200);
        self.contact(TouchPhase::Ended, *last);
        self.wait(100);
    }

    // ---- a Pencil, and UIKit's own row

    /// The Pencil comes down and goes up at one place. The hand puts it away again.
    pub(super) fn pencil(&mut self, at: Point<Pixels>) {
        says::touches_with(Pointer::Pencil);
        self.touch(at);
        says::touches_with(Pointer::Finger);
    }

    /// UIKit shows its row above a docked keyboard, 48 points high and as wide as the
    /// window, with these keys.
    pub(super) fn key_row(&mut self, high: f32, keys: &[&str]) {
        self.soft_keyboard(Soft::Docked(high));
        let size = self.app(|_, window, _| window.viewport_size());
        let row = Rect {
            x: 0.,
            y: f32::from(size.height) - high,
            w: size.width.into(),
            h: 48.,
        };
        says::key_row(Some((row, keys)));
        for key in keys {
            self.must("a key of the row", |ipad| {
                ipad.part(&format!("key_row:{key}")).is_some()
            });
        }
    }

    /// A finger comes down in the middle of a key of that row, stays for `ms`, goes
    /// `aside` points to the right, stays there as long again and goes up.
    pub(super) fn pull_key(&mut self, key: &str, ms: u64, aside: f32) {
        self.moves();
        let place = self.part(&format!("key_row:{key}"));
        let at = place.unwrap_or_else(|| panic!("no key {key}")).center();
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        says::on_the_row(Contact::Began, (x, y));
        self.wait(ms);
        says::on_the_row(Contact::Moved, (x + aside, y));
        self.wait(ms);
        says::on_the_row(Contact::Ended, (x + aside, y));
        self.wait(100);
    }

    // ---- a pointer

    /// The pointer goes there, with no button down.
    pub(super) fn hover(&mut self, at: Point<Pixels>) {
        self.moves();
        let held = self.keyboard.modifiers;
        self.cx.simulate_mouse_move(at, None, held);
        self.wait(33);
    }

    pub(super) fn click(&mut self, at: Point<Pixels>) {
        self.button(MouseButton::Left, at);
    }

    /// Two fingers on a trackpad.
    pub(super) fn secondary_click(&mut self, at: Point<Pixels>) {
        self.button(MouseButton::Right, at);
    }

    fn button(&mut self, button: MouseButton, at: Point<Pixels>) {
        self.hover(at);
        let held = self.keyboard.modifiers;
        self.cx.simulate_mouse_down(at, button, held);
        self.wait(33);
        self.cx.simulate_mouse_up(at, button, held);
        self.wait(66);
    }

    /// The button goes down at the first place and up at the last one.
    pub(super) fn pointer_drag(&mut self, along: &[Point<Pixels>]) {
        let (Some(first), Some(last)) = (along.first(), along.last()) else {
            return;
        };
        self.hover(*first);
        let held = self.keyboard.modifiers;
        let button = MouseButton::Left;
        self.cx.simulate_mouse_down(*first, button, held);
        for at in &along[1..] {
            self.cx.simulate_mouse_move(*at, Some(button), held);
            self.wait(33);
        }
        self.cx.simulate_mouse_up(*last, button, held);
        self.wait(66);
    }

    /// Two fingers on a trackpad move what is under the pointer; up with a positive
    /// number of rows.
    pub(super) fn pointer_scroll(&mut self, at: Point<Pixels>, rows: f32) {
        self.hover(at);
        let row = self.app(|this, _, _| px(this.terminal.geometry.cell_height));
        for phase in [TouchPhase::Started, TouchPhase::Moved, TouchPhase::Ended] {
            let moved = phase == TouchPhase::Moved;
            let by = if moved { row * rows } else { px(0.) };
            self.cx.simulate_event(ScrollEvent {
                position: at,
                delta: ScrollDelta::Pixels(point(px(0.), by)),
                touch_phase: phase,
                ..ScrollEvent::default()
            });
            self.wait(33);
        }
    }

    // ---- keyboards

    /// Presses the keys of `chord` (`ctrl-shift-c`) in order, holds them for `ms` and
    /// lets go of them in the opposite order. What the last one did.
    pub(super) fn chord(&mut self, chord: &str, ms: u64) -> Route {
        let names = keys_of(chord);
        let mut route = Route::Yebisu;
        for name in &names {
            route = self.press(name);
            self.wait(33);
        }
        self.wait(ms);
        for name in names.iter().rev() {
            self.lift(name);
            self.wait(33);
        }
        self.wait(66);
        route
    }

    /// A hardware keyboard is attached, and the one on the screen goes.
    pub(super) fn attach_keyboard(&mut self) {
        self.app(|this, _, cx| {
            let fit = &mut this.shell.fit;
            (fit.hardware_keyboard_attached, fit.hardware_keyboard) = (true, true);
            fit.keyboard_placement = Placement::Hidden;
            cx.notify();
        });
    }

    /// iPadOS shows its keyboard, moves it or puts it away, and lays the window out.
    pub(super) fn soft_keyboard(&mut self, soft: Soft) {
        self.moves();
        let bottom = match soft {
            Soft::Docked(high) => high,
            // The accessory row stays at the bottom below a floating one.
            Soft::Floating => 48.,
            Soft::Hidden | Soft::Undocked | Soft::Hardware => 0.,
        };
        let attached = soft == Soft::Hardware;
        self.app(|this, _, cx| {
            let fit = &mut this.shell.fit;
            fit.insets = Some(WindowInsets {
                ime: Edges {
                    bottom: px(bottom),
                    ..Edges::default()
                },
                ..WindowInsets::default()
            });
            (fit.hardware_keyboard_attached, fit.hardware_keyboard) = (attached, attached);
            fit.keyboard_placement = match soft {
                Soft::Hidden | Soft::Hardware => Placement::Hidden,
                Soft::Docked(_) => Placement::Docked,
                Soft::Undocked => Placement::Undocked,
                Soft::Floating => Placement::Floating,
            };
            cx.notify();
        });
        self.must("a frame for the keyboard", |ipad| {
            ipad.app(|this, _, _| {
                this.refresh_terminal_input();
                this.terminal.input.ready
            })
        });
        self.wait(300);
    }
}

/// `ctrl-shift--` is Control, Shift and the minus sign.
fn keys_of(chord: &str) -> Vec<String> {
    let (held, key) = match chord.strip_suffix("--") {
        Some(held) => (held, "-"),
        None => chord.rsplit_once('-').unwrap_or(("", chord)),
    };
    let held = held.split('-').filter(|name| !name.is_empty());
    held.chain([key]).map(str::to_owned).collect()
}

impl Hand<'_> {
    /// Does what the card of a cycle asks for, round after round: it presses the key, or
    /// holds it until it repeated often enough, selects from mark to mark, or touches
    /// the control. What it cannot know from the card, `does` does: the word that is no
    /// control, and how a selection ends. The number of rounds.
    #[track_caller]
    pub(super) fn cycle(&mut self, mut does: impl FnMut(&mut Ipad<'_>, &str)) -> usize {
        let mut done = 0;
        loop {
            let mut asked = None;
            self.ipad.rests_until(|ipad| {
                asked = asked_round(ipad);
                asked.as_ref().is_none_or(|(asked, _)| asked.ready)
            });
            let Some((asked, round)) = asked else {
                return done;
            };
            assert!(done < 200, "the card asks for {} for ever", asked.sign);
            match round {
                Wanted::Key(chord, 0) => {
                    self.ipad.chord(&chord, 66);
                }
                Wanted::Key(chord, repeats) => {
                    let repeats = u64::try_from(repeats).unwrap_or(0);
                    self.ipad.chord(&chord, BEFORE_REPEATS + 33 * (repeats + 2));
                }
                Wanted::Text(name) => {
                    let along = self.marks(&asked);
                    match asked.by {
                        Some(Pointer::Trackpad) => self.ipad.pointer_drag(&along),
                        _ => self.ipad.hold_and_drag(&along),
                    }
                    does(&mut self.ipad, &name);
                }
                Wanted::Part(part) => self.ipad.finger_on_part(&part),
                Wanted::Other(name) => does(&mut self.ipad, &name),
            }
            let left = asked.left;
            let came = self.ipad.rests_until(|ipad| {
                let now = asked_round(ipad);
                now.is_none_or(|(asked, _)| asked.left < left)
            });
            done += 1;
            if !came {
                return done;
            }
        }
    }

    /// The middle of the cells with the two marks of the card.
    fn marks(&mut self, asked: &Asked) -> Vec<Point<Pixels>> {
        let marks = asked
            .marks
            .unwrap_or_else(|| panic!("{} has no marks", asked.sign));
        let places = self.ipad.app(|this, _, _| {
            let geometry = this.terminal.geometry;
            let (_, surface) = this.terminal.coherent_frame()?;
            let place = |(row, column): (u16, u16)| {
                Some(geometry.cell_bounds(&surface, (column, row))?.center())
            };
            Some(vec![place(marks[0])?, place(marks[1])?])
        });
        places.unwrap_or_else(|| panic!("the marks {marks:?} are not on the screen"))
    }

    /// Whether the card says this now, as a step, a hint or on its strip.
    pub(super) fn card_says(&mut self, text: &str) -> bool {
        match card(&mut self.ipad) {
            Some(Card::Step(step)) => {
                let mut lines = step.steps.iter().chain(&step.hints);
                lines.any(|line| line.contains(text))
            }
            _ => false,
        }
    }
}

/// What a round wants of the hand.
enum Wanted {
    Key(String, usize),
    Text(String),
    Part(String),
    Other(String),
}

fn asked_round(ipad: &mut Ipad<'_>) -> Option<(Asked, Wanted)> {
    ipad.app(|this, _, _| {
        let session = &this.device_check.run()?.session;
        let asked = session.asked_round()?;
        let cycle = session.gesture()?.cycle.as_ref()?;
        let rounds = cycle.rounds();
        let wanted = match rounds.get(asked.step)? {
            Round::Press(key, _) => Wanted::Key(key.press.clone(), key.repeats),
            Round::Select(Target { name, .. }) => Wanted::Text(name.clone()),
            Round::Do(ask) => match &ask.hand {
                Pattern::Touched { on: Some(on), .. } if !on.contains(['*', ' ']) => {
                    Wanted::Part(on.clone())
                }
                _ => Wanted::Other(ask.name.clone()),
            },
        };
        Some((asked, wanted))
    })
}

/// The chord that the card asks for now, whether the hand may press it, and how many are left.
pub(super) fn asked_chord(ipad: &mut Ipad<'_>) -> Option<(String, bool, usize)> {
    asked_round(ipad).and_then(|(asked, wanted)| match wanted {
        Wanted::Key(chord, _) => Some((chord, asked.ready, asked.left)),
        _ => None,
    })
}
