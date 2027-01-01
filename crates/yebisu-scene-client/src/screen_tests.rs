use super::*;
use crate::{OpenWindow, Status, Uplink};
use yebisu_scene_wire::{Area, Fix, Frame, Notes, Op, Paint, Rect, Tile, TileFormat};

const MIB: usize = 1 << 20;

/// A picture of `win` with so many tiles of 4 MiB.
fn picture(win: u32, epoch: u32, tiles: u32) -> Result<Shown, yebisu_scene_wire::Error> {
    let mut scene = Scene {
        window: win,
        width: 100,
        height: 80,
        scale: 2.0,
        ..Scene::default()
    };
    for id in 1..=tiles {
        let tile = Tile::new(TileFormat::Bgra, 1024, 1024, vec![0; 4 * MIB])?;
        scene.tiles.insert(id, Arc::new(tile));
        scene.ops.push(Op {
            clip: Area::window(100, 80),
            group: false,
            paint: Paint::Image {
                tile: id,
                rect: Rect {
                    x: 0,
                    y: 0,
                    w: 2,
                    h: 2,
                },
                source: None,
                radii: [Fix::ZERO; 4],
                opacity: 255,
                gray: false,
            },
        });
    }
    let frame = Frame {
        id: 1,
        scene: Arc::new(scene),
        notes: Arc::new(Notes::default()),
    };
    Ok(Shown::new(frame, epoch, Uplink::new(Arc::default(), 1)))
}

fn news(windows: &[(u32, bool)], frames: Vec<Shown>) -> News {
    let windows = windows.iter().map(|(win, main)| OpenWindow {
        win: *win,
        title: String::new(),
        main: *main,
    });
    News {
        status: Status::Online,
        connection: 1,
        windows: Arc::new(windows.collect()),
        frames,
        ..News::default()
    }
}

/// Everything that the screen still keeps alive, each tile once.
fn held(screen: &Screen) -> usize {
    let pictures = screen.frames.values().chain(&screen.layers);
    let tiles = pictures.flat_map(|shown| shown.scene().tiles.values());
    let tiles: std::collections::HashMap<_, _> = tiles
        .map(|tile| (Arc::as_ptr(tile), tile.bytes().len()))
        .collect();
    tiles.values().sum()
}

/// Every broken message begins a new epoch, and a window that is not painted
/// again would keep what it had in the old one.
#[test]
fn pictures_of_old_epochs_share_the_limit_of_one() -> Result<(), yebisu_scene_wire::Error> {
    let mut screen = Screen::default();
    let windows = [(1, true), (2, false), (3, false), (4, false), (5, false)];
    screen.update(news(&windows, vec![picture(1, 1, 0)?]));
    for (epoch, win) in (1..).zip(2..=5) {
        // Each as much as the wire lets one epoch hold.
        screen.add(vec![picture(win, epoch, 48)?]);
        assert!(held(&screen) <= MAX_TILE_BYTES, "epoch {epoch}");
        let front = screen.front().map(|shown| shown.window());
        assert_eq!(front, Some(win), "the newest is there");
    }
    // One that is light enough stays.
    assert_eq!(screen.layers().len(), 1, "the first has given way");
    screen.add(vec![picture(4, 9, 2)?, picture(3, 9, 2)?]);
    let windows: Vec<_> = screen.layers().iter().map(|shown| shown.window()).collect();
    assert_eq!(windows, [3, 4]);
    screen.add(vec![picture(5, 10, 2)?]);
    assert_eq!(screen.layers().len(), 3, "nothing goes without need");
    Ok(())
}

/// A picture that had to wait for its parts comes after its window has closed,
/// or after its connection has ended.
#[test]
fn a_late_picture_of_something_that_is_gone_is_dropped() -> Result<(), yebisu_scene_wire::Error> {
    let mut screen = Screen::default();
    screen.update(news(&[(1, true)], vec![picture(1, 1, 0)?]));
    screen.add(vec![picture(7, 1, 0)?]);
    assert_eq!(screen.layers().len(), 1);
    let next = News {
        connection: 2,
        ..news(&[(1, true)], Vec::new())
    };
    screen.update(next);
    assert!(!screen.is_live(), "it is a memory");
    screen.add(vec![picture(1, 1, 0)?]);
    assert!(!screen.is_live(), "that one is of the connection before");
    Ok(())
}
