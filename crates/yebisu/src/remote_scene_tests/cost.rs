//! What windows of a host that means harm may cost together.
use super::{
    stage::{Stage, app, window},
    support::Outcome,
};
use yebisu_scene_wire::{
    Area, Notes, Op, Paint, Rect, Rgba, Scene, Viewport,
    limits::{MAX_OPERATIONS, MAX_PAINTED_WINDOWS},
};

/// A window of so many fills, each of this size.
fn fills(win: u32, of: Viewport, count: usize, [w, h]: [u32; 2]) -> Scene {
    let op = |at: usize| Op {
        clip: Area::window(of.width, of.height),
        group: false,
        paint: Paint::Fill {
            rect: Rect { x: 0, y: 0, w, h },
            color: Rgba::new(at as u8, (at >> 8) as u8, win as u8, 9),
        },
    };
    Scene {
        window: win,
        width: of.width,
        height: of.height,
        scale: of.scale,
        ops: (0..count).map(op).collect(),
        ..Scene::default()
    }
}

impl Stage<'_> {
    fn pop_up(&mut self, win: u32, scene: &Scene) -> Outcome {
        self.host.say(&window(win, false))?;
        self.host.wait_ready()?;
        let bytes = self.host.encode(scene, &Notes::default())?;
        self.host.write(&bytes)?;
        self.until("the popup", |this| {
            let mut layers = this.screen.layers().iter();
            layers.any(|shown| shown.window() == win)
        })
    }
}

/// It is shrunk to the room there is, and it raised what all others might paint.
#[test]
fn a_window_that_says_it_is_huge_brings_no_room_to_paint() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let main = stage.viewport()?;
    let huge = Viewport {
        width: 8192,
        height: 8192,
        ..main
    };
    stage.pop_up(2, &fills(2, huge, 1, [8192, 8192]))?;
    let most = MAX_PAINTED_WINDOWS as usize;
    let whole = [main.width, main.height].map(u32::from);
    for win in 3..=5 {
        stage.pop_up(win, &fills(win, main, most, whole))?;
    }
    stage.act(|_, _, cx| cx.notify());
    let omitted = stage.read(|this| this.omitted);
    // The bar above the picture leaves room for a little more than one of them.
    assert!(omitted > most, "{omitted} of {} left out", 3 * most);
    Ok(())
}

#[test]
fn all_windows_together_have_the_operations_of_one() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let main = stage.viewport()?;
    let base = stage.read(|this| {
        let layers = this.screen.layers().iter();
        layers.map(|shown| shown.scene().ops.len()).sum::<usize>()
    });
    for win in 2..=4 {
        stage.pop_up(win, &fills(win, main, MAX_OPERATIONS / 2, [2, 2]))?;
    }
    stage.act(|_, _, cx| cx.notify());
    let omitted = stage.read(|this| this.omitted);
    assert_eq!(omitted, MAX_OPERATIONS / 2 + base);
    Ok(())
}
