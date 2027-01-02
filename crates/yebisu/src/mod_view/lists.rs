//! Where the person scrolled each list, and how high its rows are. A list's
//! ID stays the same over publications, so both last with it.
use super::scene::{List, Scene, ScrollRequest};
use gpui::{ScrollHandle, point, px};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};

#[derive(Clone, Debug, Default)]
pub(crate) struct Lists(Rc<RefCell<BTreeMap<String, Rc<ListView>>>>);

/// One list as this screen shows it.
#[derive(Debug, Default)]
pub(crate) struct ListView {
    pub(super) handle: ScrollHandle,
    /// Heights found by drawing the rows, where the manifest has none.
    measured: RefCell<Vec<Option<f32>>>,
    /// The scroll request that was last carried out.
    answered: RefCell<Option<String>>,
    /// Its row is not known to be in place: rows still find their height.
    answering: Cell<bool>,
    /// The width the rows were measured at.
    width: Cell<f32>,
    /// The first row on the screen in the last frame.
    pub(super) first: Cell<usize>,
    /// The frames in a row that found rows of another height.
    unsettled: Cell<u8>,
}

/// After so many the list asks for no other frame. One drawn in two places
/// of different widths would never come to rest.
const UNSETTLED: u8 = 60;

impl Lists {
    /// The state of `list`, which starts where the runner has it.
    pub(super) fn view(&self, list: &List) -> Rc<ListView> {
        let mut lists = self.0.borrow_mut();
        if let Some(view) = lists.get(&list.id) {
            return view.clone();
        }
        let view = Rc::new(ListView::default());
        let (x, y) = list.start;
        view.handle.set_offset(point(px(-x), px(-y)));
        lists.insert(list.id.clone(), view.clone());
        view
    }

    /// Forgets the lists `scene` does not have.
    pub(super) fn keep(&self, scene: &Scene) {
        let shown = |id: &String| {
            let mut lists = scene.nodes.iter().filter_map(|node| node.list.as_ref());
            lists.any(|list| list.id == *id)
        };
        self.0.borrow_mut().retain(|id, _| shown(id));
    }

    /// The same places, which then change on their own.
    pub(super) fn fork(&self) -> Self {
        let copy = |view: &Rc<ListView>| {
            let handle = ScrollHandle::new();
            handle.set_offset(view.handle.offset());
            Rc::new(ListView {
                handle,
                measured: view.measured.clone(),
                answered: view.answered.clone(),
                answering: view.answering.clone(),
                width: view.width.clone(),
                first: view.first.clone(),
                unsettled: Cell::default(),
            })
        };
        let lists = self.0.borrow();
        let lists = lists.iter().map(|(id, view)| (id.clone(), copy(view)));
        Self(Rc::new(RefCell::new(lists.collect())))
    }
}

impl ListView {
    /// The height row `row` is drawn at, or is likely to be.
    pub(super) fn height(&self, list: &List, row: usize) -> f32 {
        list.row_height(row).unwrap_or_else(|| {
            let measured = self.measured.borrow().get(row).copied().flatten();
            measured.unwrap_or_else(|| list.estimate(row))
        })
    }

    /// Whether the height of row `row` is more than a guess.
    pub(super) fn knows(&self, list: &List, row: usize) -> bool {
        let measured = || self.measured.borrow().get(row).copied().flatten();
        list.row_height(row).or_else(measured).is_some()
    }

    /// The top of row `row` below the first row's, with `gap` between rows.
    pub(super) fn top(&self, list: &List, row: usize, gap: f32) -> f32 {
        let above: f64 = (0..row)
            .map(|i| f64::from(self.height(list, i) + gap))
            .sum();
        above as f32
    }

    /// The height of all rows, drawn or not.
    pub(super) fn content(&self, list: &List, gap: f32) -> f32 {
        let rows = list.rows();
        (self.top(list, rows, gap) - if rows > 0 { gap } else { 0. }).max(0.)
    }

    /// Notes that row `row` is `height` high when drawn `width` wide.
    /// Returns how much more that is than it was taken for.
    pub(super) fn measure(&self, list: &List, row: usize, width: f32, height: f32) -> f32 {
        if (self.width.replace(width) - width).abs() >= 0.5 {
            self.measured.borrow_mut().clear();
        }
        let more = height - self.height(list, row);
        let mut measured = self.measured.borrow_mut();
        if measured.len() <= row {
            measured.resize(row + 1, None);
        }
        if let Some(slot) = measured.get_mut(row) {
            *slot = Some(height);
        }
        if more.abs() < 0.5 { 0. } else { more }
    }

    /// Whether rows that `changed` their height ask for another frame.
    pub(super) fn unsettled(&self, changed: bool) -> bool {
        let frames = if changed {
            self.unsettled.get().saturating_add(1)
        } else {
            0
        };
        self.unsettled.set(frames);
        let again = changed && frames <= UNSETTLED;
        if self.answering.replace(again && self.answering.get()) && again {
            // The end of the list was taken for nearer than it is.
            self.answered.take();
        }
        again
    }

    /// Carries out the runner's request, once: the row's top goes to the
    /// top of the list. The end of the list is the limit; GPUI holds to it.
    pub(super) fn answer(&self, list: &List, padding: f32, gap: f32) {
        let Some(ScrollRequest { id, row }) = &list.request else {
            return;
        };
        if self.answered.borrow().as_ref() == Some(id) {
            return;
        }
        *self.answered.borrow_mut() = Some(id.clone());
        self.answering.set(true);
        let row = (*row).min(list.rows().saturating_sub(1));
        let top = padding + self.top(list, row, gap);
        self.handle
            .set_offset(point(self.handle.offset().x, px(-top)));
    }
}
