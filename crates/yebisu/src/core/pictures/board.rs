//! Carries out graphics commands on one emulated terminal, between the text
//! before and the text after them.
use super::{
    MAX_CELLS,
    command::{Action, Command, Format, Refusal},
    decode::{self, Job, Queue},
    marks::{self, MARKS, Row},
    scanner::{Event, Scanner},
    scene::{self, Item},
    store::{Anchor, Image, Marks, Placement, Shown, Store},
    upload::{self, Request, Upload},
};
use sheprd_backend::{FrameData, SurfaceUpdate};
use sheprd_terminal::{Emulator, Scroll};
use std::{
    collections::{HashSet, VecDeque},
    sync::Arc,
};

/// Answers waiting at once; a program that asks for more gets none.
const MAX_ANSWERS: usize = 512;
/// The cell size taken until the view has told its own.
const CELL: (u32, u32) = (10, 20);

/// An answer in its place in the order of the commands.
struct Answer {
    /// The decode that decides it.
    waits: Option<u64>,
    command: Command,
    id: u32,
    outcome: Result<(), Refusal>,
}

pub(super) struct Board {
    scanner: Scanner,
    upload: Upload,
    /// The main and the alternate screen's.
    stores: [Store; 2],
    alternate: bool,
    origin: bool,
    /// A synchronized update holds the screen back.
    held: bool,
    cell: (u32, u32),
    next: u64,
    next_mark: u32,
    jobs: Queue,
    answers: VecDeque<Answer>,
    /// While the first paint arrives nothing is answered.
    pub(super) silent: bool,
    rows: Vec<Row>,
    width: u16,
    shown: Arc<[Item]>,
    dirty: bool,
}

impl Default for Board {
    fn default() -> Self {
        Self {
            scanner: Scanner::default(),
            upload: Upload::default(),
            stores: Default::default(),
            alternate: false,
            origin: false,
            held: false,
            cell: CELL,
            next: 0,
            next_mark: 0,
            jobs: Queue::default(),
            answers: VecDeque::new(),
            silent: false,
            rows: Vec::new(),
            width: 0,
            shown: Arc::default(),
            dirty: false,
        }
    }
}

/// The live screen with its marks, wherever the view is in history, and where
/// the cursor is in it.
fn live(emulator: &mut Emulator) -> (FrameData, (u16, u16)) {
    let offset = emulator.scroll_metrics().offset;
    if offset > 0 {
        emulator.scroll(Scroll::Bottom);
    }
    let frame = emulator.frame();
    if offset > 0 {
        emulator.scroll(Scroll::Lines(i32::try_from(offset).unwrap_or(i32::MAX)));
    }
    let cursor = frame
        .cursor
        .as_ref()
        .map_or((0, 0), |cursor| (cursor.x, cursor.y));
    (frame, cursor)
}

/// The column the cursor is really in: on the second cell of a wide character
/// the emulator tells the first. `at` is what it told with `frame`.
fn column(emulator: &mut Emulator, frame: &FrameData, at: (u16, u16)) -> u16 {
    let (x, y) = at;
    let next = usize::from(y) * usize::from(frame.width) + usize::from(x) + 1;
    let wide = x + 1 < frame.width && frame.cells.get(next).is_some_and(|cell| cell.skip);
    if !wide {
        return x;
    }
    // At the edge a wrap most likely waits, and a move would end it.
    if x + 2 < frame.width {
        emulator.feed(b"\x1b[C");
        let (_, (moved, _)) = live(emulator);
        emulator.feed(b"\x1b[D");
        if moved == x {
            return x;
        }
    }
    x + 1
}

/// The marks on `frame`.
fn marked(frame: &FrameData) -> Marks {
    let width = usize::from(frame.width.max(1));
    frame
        .cells
        .iter()
        .enumerate()
        .filter_map(|(at, cell)| {
            let column = i32::try_from(at % width).ok()?;
            let row = i32::try_from(at / width).ok()?;
            Some((marks::of(&cell.symbol)?, (column, row)))
        })
        .collect()
}

/// The cells `length` pixels take, at least one.
fn cells(length: f32, cell: u32) -> u32 {
    ((length / cell as f32 - 0.001).ceil().max(1.)) as u32
}

impl Board {
    pub(super) fn set_cell(&mut self, cell: (u32, u32)) {
        self.cell = (cell.0.max(1), cell.1.max(1));
    }

    fn fresh(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn store(&mut self) -> &mut Store {
        &mut self.stores[usize::from(self.alternate)]
    }

    pub(super) fn alternate(&self) -> bool {
        self.alternate
    }

    /// Runs output through the emulator and carries out what it says of
    /// pictures. `held` tells whether the screen may be shown after it.
    pub(super) fn feed(&mut self, emulator: &mut Emulator, bytes: &[u8]) {
        let mut scanner = std::mem::take(&mut self.scanner);
        scanner.feed(bytes, |event| self.event(emulator, event));
        self.scanner = scanner;
    }

    fn event(&mut self, emulator: &mut Emulator, event: Event<'_>) {
        match event {
            Event::Text(text) => {
                emulator.feed(text);
                // An update begun in a list of modes: the emulator may not
                // hold it, or a picture in it would miss its place.
                if emulator.sync_pending() {
                    emulator.end_sync();
                    self.held = true;
                }
                let alternate = emulator.modes().alt_screen;
                if alternate != self.alternate {
                    self.alternate = alternate;
                    self.dirty = true;
                    if alternate {
                        self.stores[1] = Store::default();
                    }
                }
            }
            Event::Begin => {
                // What the emulator was reading ends here, as it would at
                // the command.
                emulator.feed(b"\x1b\\");
                self.upload.begin();
            }
            Event::Body(body) => self.upload.body(body),
            Event::End => {
                if let Some(request) = self.upload.end() {
                    self.run(emulator, request);
                }
            }
            Event::Abort => self.upload.abort(),
            Event::Sync(on) => {
                emulator.feed(b"\x1b\\");
                self.held = on;
            }
            Event::Origin(on) => self.origin = on,
            Event::Reset => {
                self.stores = Default::default();
                self.upload.abort();
                self.origin = false;
                self.held = false;
                self.dirty = true;
            }
        }
    }

    /// Whether commands go without an answer, those waiting for one included.
    pub(super) fn set_silent(&mut self, silent: bool) {
        self.silent = silent;
        if silent {
            self.answers.clear();
        }
    }

    pub(super) fn held(&self) -> bool {
        self.held
    }

    /// Shows a synchronized update the program has not ended in time.
    pub(super) fn release(&mut self) {
        self.held = false;
    }

    fn run(&mut self, emulator: &mut Emulator, request: Request) {
        let command = request.command.clone();
        if command.echoes() {
            return;
        }
        self.dirty = true;
        let (id, waits, outcome) = match command.action {
            Action::Delete => {
                if request.refusal.is_none() {
                    self.delete(emulator, &command);
                }
                return;
            }
            Action::Place => match request.refusal {
                Some(refusal) => (command.id, None, Err(refusal)),
                None => match self.store().named(&command).map(|i| (i.key, i.id)) {
                    Some((key, id)) => (id, None, self.place(emulator, &command, key)),
                    None => (command.id, None, Err(Refusal::Missing)),
                },
            },
            _ => match self.upload(emulator, &command, request) {
                Ok((id, job)) => (id, Some(job), Ok(())),
                Err(refusal) => (command.id, None, Err(refusal)),
            },
        };
        if !self.silent && command.answers() && self.answers.len() < MAX_ANSWERS {
            self.answers.push_back(Answer {
                waits,
                command,
                id,
                outcome,
            });
        }
    }

    /// Takes an image in, or only looks at it for a query, and places it when
    /// asked. The id it has and the decode that decides about it.
    fn upload(
        &mut self,
        emulator: &mut Emulator,
        command: &Command,
        request: Request,
    ) -> Result<(u32, u64), Refusal> {
        if let Some(refusal) = request.refusal {
            return Err(refusal);
        }
        if request.data.is_empty() {
            return Err(Refusal::Short);
        }
        if command.relative {
            return Err(Refusal::Unsupported);
        }
        let size = if command.format == Format::Png {
            decode::png_size(&request.data, command.zlib)?
        } else {
            // Known already: no place is made for it.
            if !command.zlib && request.data.len() < upload::raw_length(command)? {
                return Err(Refusal::Short);
            }
            (command.image_width, command.image_height)
        };
        let job = self.fresh();
        let mut id = command.id;
        if command.action != Action::Query {
            let key = self.fresh();
            let store = self.store();
            if id == 0 && command.number != 0 {
                id = store.free_id();
            }
            // Other terminals keep theirs: only this one's oldest go.
            let need = size.0 as usize * size.1 as usize * 4;
            let mut freed = 0;
            while super::over(need, freed) > 0 {
                let Some(bytes) = store.evict() else {
                    break;
                };
                freed += bytes;
            }
            let replaced = store.insert(Image {
                key,
                id,
                number: command.number,
                size,
                ready: None,
                job: Some(job),
                older: None,
                previous: None,
                used: key,
            })?;
            // Only the newest picture of an image is worth reading, and the
            // one being read already.
            if let (Some(old), older) = replaced
                && self.jobs.withdraw(old)
            {
                if let Some(image) = self.store().images.last_mut() {
                    image.older = older;
                }
                self.decided(old, Ok(()));
            }
            if command.action == Action::TransmitAndPlace
                && let Err(refusal) = self.place(emulator, command, key)
            {
                self.store().finish(job, &Err(refusal));
                return Err(refusal);
            }
        }
        if self.jobs.crowded(true) {
            self.drop_unneeded();
        }
        self.jobs.push(Job {
            id: job,
            format: command.format,
            zlib: command.zlib,
            width: size.0,
            height: size.1,
            data: request.data,
            _held: request.held,
        });
        Ok((id, job))
    }

    /// Lets go of images waiting to be read that no screen has any more and
    /// no answer waits for.
    fn drop_unneeded(&mut self) {
        let jobs = self.stores.iter().flat_map(Store::jobs);
        let needed: HashSet<u64> = jobs
            .chain(self.answers.iter().filter_map(|answer| answer.waits))
            .collect();
        self.jobs.keep(|job| needed.contains(&job));
    }

    fn decided(&mut self, job: u64, outcome: Result<(), Refusal>) {
        for answer in &mut self.answers {
            if answer.waits == Some(job) {
                answer.waits = None;
                answer.outcome = outcome;
            }
        }
    }

    /// The command's part of the image, inside it.
    fn source(command: &Command, (width, height): (u32, u32)) -> Result<[u32; 4], Refusal> {
        let [x, y, w, h] = command.source;
        let part = |start: u32, length: u32, whole: u32| {
            let left = whole.checked_sub(start).filter(|left| *left > 0);
            let left = left.ok_or(Refusal::Control)?;
            Ok(if length == 0 { left } else { length.min(left) })
        };
        Ok([x, y, part(x, w, width)?, part(y, h, height)?])
    }

    fn place(
        &mut self,
        emulator: &mut Emulator,
        command: &Command,
        image: u64,
    ) -> Result<(), Refusal> {
        if command.relative {
            return Err(Refusal::Unsupported);
        }
        let size = self.store().image(image).ok_or(Refusal::Missing)?.size;
        let source = Self::source(command, size)?;
        let cell = (self.cell.0 as f32, self.cell.1 as f32);
        let (width, height) = (source[2] as f32, source[3] as f32);
        let offset = (
            (command.offset[0] as f32).min(cell.0 - 1.).max(0.),
            (command.offset[1] as f32).min(cell.1 - 1.).max(0.),
        );
        // A side not given follows from the other, in proportion.
        let given = |cells: u32, cell: f32, offset: f32| cells as f32 * cell - offset;
        let (across, down) = match (command.cols, command.rows) {
            (0, 0) => (width, height),
            (cols, 0) => {
                let across = given(cols, cell.0, offset.0);
                (across, across * height / width)
            }
            (0, rows) => {
                let down = given(rows, cell.1, offset.1);
                (down * width / height, down)
            }
            (cols, rows) => (given(cols, cell.0, offset.0), given(rows, cell.1, offset.1)),
        };
        let cols = match command.cols {
            0 => cells(across + offset.0, self.cell.0),
            cols => cols,
        };
        let rows = match command.rows {
            0 => cells(down + offset.1, self.cell.1),
            rows => rows,
        };
        if cols > MAX_CELLS || rows > MAX_CELLS {
            return Err(Refusal::Big);
        }
        let anchors = if command.placeholders {
            Vec::new()
        } else {
            self.mark(emulator, (cols, rows), !command.keeps_cursor)
        };
        let key = self.fresh();
        self.store().place(Placement {
            key,
            image,
            id: command.placement,
            anchors,
            cells: (cols, rows),
            extent: (across / cell.0, down / cell.1),
            offset: (offset.0 / cell.0, offset.1 / cell.1),
            source,
            z: command.z,
            holders: command.placeholders,
            used: key,
        });
        Ok(())
    }

    /// Marks the first cell of each row a picture of `cols` x `rows` cells
    /// covers from the cursor on. When it `moves` the cursor, that ends after
    /// the picture's last row, and the screen scrolls for the rows it lacks.
    fn mark(
        &mut self,
        emulator: &mut Emulator,
        (cols, rows): (u32, u32),
        moves: bool,
    ) -> Vec<Anchor> {
        let (frame, (x, y)) = live(emulator);
        let x = column(emulator, &frame, (x, y));
        let last = frame.width.saturating_sub(1);
        let mut output = Vec::new();
        let mut anchors = vec![self.anchor(&frame, (x, y), &mut output)];
        // Going down and up again is exact only while the cursor is on no
        // edge; else the first row alone is marked.
        if !moves && !self.origin && x < last {
            let below = u32::from(frame.height.saturating_sub(y + 1)).min(rows - 1);
            for row in (y + 1..).take(below as usize) {
                output.extend_from_slice(b"\x1b[B");
                anchors.push(self.anchor(&frame, (x, row), &mut output));
            }
            if below > 0 {
                output.extend_from_slice(format!("\x1b[{below}A").as_bytes());
            }
        }
        emulator.feed(&output);
        if x > 0 && x == last {
            // Whether the mark joined this cell or the one before depends on
            // a wrap the emulator does not tell.
            let found = marked(&live(emulator).0);
            if let Some((column, _)) = found.get(&anchors[0].mark) {
                anchors[0].right = u16::try_from(i32::from(x) - column).unwrap_or(0);
            }
        }
        if moves {
            self.descend(emulator, (x, rows - 1), &mut anchors);
            let after = if u32::from(x) + cols < u32::from(frame.width) {
                format!("\x1b[{cols}C")
            } else {
                "\r\x1bD".into()
            };
            emulator.feed(after.as_bytes());
        }
        anchors
    }

    /// Moves the cursor from the row of the newest of `anchors` down over the
    /// `rows` below it and marks those. A scroll region can keep the screen
    /// from moving along: then no more rows are marked, as they would claim a
    /// place the picture does not have.
    fn descend(
        &mut self,
        emulator: &mut Emulator,
        (x, mut rows): (u16, u32),
        anchors: &mut Vec<Anchor>,
    ) {
        let height = u32::from(emulator.size().rows());
        while !self.origin && height > 1 && rows > 0 {
            let step = rows.min(height - 1);
            emulator.feed(&b"\x1bD".repeat(step as usize));
            rows -= step;
            let (frame, (_, end)) = live(emulator);
            let above = i32::from(end) - i32::try_from(step).unwrap_or(i32::MAX);
            let newest = anchors.last().map(|anchor| anchor.mark);
            let moved = newest
                .and_then(|mark| marked(&frame).get(&mark).copied())
                .is_some_and(|(_, row)| row == above);
            if !moved {
                // The first row may have left a region; else it stays known.
                break;
            }
            // At the right edge, this ends a wrap that waits.
            let mut output = Vec::new();
            if x + 1 >= frame.width {
                output.extend_from_slice(b"\x1b[C");
            }
            if step > 1 {
                output.extend_from_slice(format!("\x1b[{}A", step - 1).as_bytes());
            }
            for row in end + 1 - u16::try_from(step).unwrap_or(end)..=end {
                anchors.push(self.anchor(&frame, (x, row), &mut output));
                if row < end {
                    output.extend_from_slice(b"\x1b[B");
                }
            }
            emulator.feed(&output);
        }
        emulator.feed(&b"\x1bD".repeat(rows as usize));
    }

    /// The mark of the cell at the cursor, (`x`, `y`) of `frame`; a new one
    /// goes to `output`. A cell has one mark however often a program draws
    /// there.
    fn anchor(&mut self, frame: &FrameData, (x, y): (u16, u16), output: &mut Vec<u8>) -> Anchor {
        let cell = |right: u16| {
            let column = x.checked_sub(right)?;
            let at = usize::from(y) * usize::from(frame.width) + usize::from(column);
            frame.cells.get(at)
        };
        let known = |right: u16| {
            let mark = marks::of(&cell(right)?.symbol)?;
            Some(Anchor { mark, right })
        };
        // A character without width joins the cell before the cursor, and on
        // the second cell of a wide character the first.
        let edge = x > 0 && x + 1 >= frame.width;
        let wide = |right: u16| u16::from(cell(right).is_some_and(|cell| cell.skip));
        let here = wide(0);
        let before = 1 + wide(1);
        let there = known(here).or_else(|| known(before).filter(|_| edge));
        if let Some(anchor) = there {
            return anchor;
        }
        let mark = self.next_mark % MARKS;
        self.next_mark = self.next_mark.wrapping_add(1);
        let inside = x > 0 && !edge;
        if inside {
            output.extend_from_slice(b"\x1b[C");
        }
        marks::write(mark, output);
        if inside {
            output.extend_from_slice(b"\x1b[D");
        }
        Anchor {
            mark,
            right: if edge { before } else { here },
        }
    }

    fn delete(&mut self, emulator: &mut Emulator, command: &Command) {
        if self.store().images.is_empty() {
            return;
        }
        let (marks, cursor, size) = if Store::asks_places(command.delete) {
            let (frame, cursor) = live(emulator);
            (marked(&frame), cursor, (frame.width, frame.height))
        } else {
            (Marks::default(), (0, 0), (0, 0))
        };
        let shown = Shown {
            marks: &marks,
            cursor: (i32::from(cursor.0), i32::from(cursor.1)),
            size,
        };
        self.store().delete(command, &shown);
    }

    /// Takes in what the decoder finished.
    pub(super) fn poll(&mut self) {
        if self.jobs.crowded(false) {
            self.drop_unneeded();
        }
        for (job, outcome) in self.jobs.poll() {
            for store in &mut self.stores {
                self.dirty |= store.finish(job, &outcome);
            }
            self.decided(job, outcome.map(drop));
        }
    }

    /// The next answer, in the order of the commands.
    pub(super) fn answer(&mut self) -> Option<Vec<u8>> {
        while self.answers.front().is_some_and(|a| a.waits.is_none()) {
            let answer = self.answers.pop_front()?;
            let text = answer.command.answer(answer.id, answer.outcome);
            if text.is_some() {
                return text;
            }
        }
        None
    }

    /// Takes the marks out of what is about to be drawn and remembers them.
    pub(super) fn strip(&mut self, update: &mut SurfaceUpdate) {
        match update {
            SurfaceUpdate::Frame(frame) => {
                let width = usize::from(frame.width.max(1));
                self.rows = frame.cells.chunks_mut(width).map(marks::take).collect();
                self.width = frame.width;
                self.dirty = true;
            }
            SurfaceUpdate::Rows { rows, .. } => {
                for row in rows {
                    let new = marks::take(&mut row.cells);
                    if let Some(old) = self.rows.get_mut(usize::from(row.y))
                        && *old != new
                    {
                        *old = new;
                        self.dirty = true;
                    }
                }
            }
            _ => {}
        }
    }

    /// The pictures on the screen when they changed.
    pub(super) fn changed(&mut self) -> Option<Arc<[Item]>> {
        if self.held || !std::mem::take(&mut self.dirty) {
            return None;
        }
        let now = self.fresh();
        let screen = (
            self.width,
            u16::try_from(self.rows.len()).unwrap_or(u16::MAX),
        );
        let store = &mut self.stores[usize::from(self.alternate)];
        let items = scene::items(store, &self.rows, screen, self.cell, &self.shown, now);
        if items[..] == self.shown[..] {
            return None;
        }
        self.shown = items.into();
        Some(self.shown.clone())
    }

    pub(super) fn shows(&self) -> bool {
        !self.shown.is_empty()
    }

    #[cfg(test)]
    pub(super) fn waiting(&self) -> usize {
        self.jobs.waiting()
    }

    /// The rows marked by, and the number of, this screen's placements.
    #[cfg(test)]
    pub(super) fn anchors(&self) -> (usize, usize) {
        let placements = &self.stores[usize::from(self.alternate)].placements;
        let rows = placements.iter().map(|p| p.anchors.len()).sum();
        (rows, placements.len())
    }

    /// Whether the start of a sequence waits for more.
    #[cfg(test)]
    pub(super) fn reading(&self) -> bool {
        self.scanner.held() > 0
    }

    #[cfg(test)]
    pub(super) fn idle(&self) -> bool {
        self.jobs.idle()
    }
}

#[cfg(test)]
#[path = "board_tests.rs"]
pub(super) mod tests;
