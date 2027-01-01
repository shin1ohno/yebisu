//! Animated pictures in a mod's view: how they play, and what they may cost.
use super::{
    draw::BUILT,
    draw_tests::{Host, bounds, host_scene},
    fixtures::{Session, dim, publication, with},
    motion_tests::{step, under_root},
    pictures::{Error as PictureError, Frames, MAX_SCENE_BYTES, PAINTED, Shown},
    *,
};
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use image::{Delay, Frame, Rgba, RgbaImage};
use wire::{AssetKind, AssetManifest, Component};

const SIDE: usize = 8;
const ROOM: usize = usize::MAX;

fn flat(frame: usize) -> RgbaImage {
    let level = (frame * 100) as u8;
    RgbaImage::from_pixel(
        SIDE as u32,
        SIDE as u32,
        Rgba([255 - level, level, 10, 255]),
    )
}

fn chunk(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = name.to_vec();
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
    out
}

/// An animated WebP of `frames` lossless frames, each shown for `ms`. The
/// `image` crate reads these and writes none.
fn webp(frames: usize, ms: u32) -> Vec<u8> {
    let u24 = |value: u32| value.to_le_bytes()[..3].to_vec();
    let side = u24(SIDE as u32 - 1);
    let mut body = b"WEBP".to_vec();
    let header = [vec![0b10, 0, 0, 0], side.clone(), side.clone()].concat();
    body.extend(chunk(b"VP8X", &header));
    body.extend(chunk(b"ANIM", &[0; 6]));
    for frame in 0..frames {
        let mut still = Vec::new();
        image::codecs::webp::WebPEncoder::new_lossless(&mut still)
            .encode(
                &flat(frame),
                SIDE as u32,
                SIDE as u32,
                image::ExtendedColorType::Rgba8,
            )
            .unwrap_or_else(|e| panic!("{e}"));
        let place = [u24(0), u24(0), side.clone(), side.clone(), u24(ms), vec![0]];
        // After the still's own "RIFF", length and "WEBP".
        let shown = [place.concat(), still[12..].to_vec()].concat();
        body.extend(chunk(b"ANMF", &shown));
    }
    chunk(b"RIFF", &body)
}

fn gif(frames: usize, ms: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = image::codecs::gif::GifEncoder::new(&mut out);
    for frame in 0..frames {
        let delay = Delay::from_numer_denom_ms(ms, 1);
        let frame = Frame::from_parts(flat(frame), 0, 0, delay);
        encoder
            .encode_frame(frame)
            .unwrap_or_else(|e| panic!("{e}"));
    }
    drop(encoder);
    out
}

fn manifest(kind: AssetKind, bytes: &[u8], frames: usize) -> AssetManifest {
    AssetManifest {
        id: "orb".into(),
        digest: wire::bytes_digest(bytes),
        kind,
        encoded_bytes: bytes.len(),
        decoded_bytes: SIDE * SIDE * 4 * frames,
        width: SIDE,
        height: SIDE,
    }
}

/// A view of a text over a picture 40 pt wide, which is `manifest`'s.
fn scene(manifest: AssetManifest) -> Result<Scene> {
    let place = with(Component::Div, None, &[], vec![dim("w", 40.)]);
    let text = with(Component::Text, Some("Working"), &[], vec![dim("h", 20.)]);
    let nodes = vec![with(Component::VFlex, None, &[1, 2], vec![]), text, place];
    let mut publish = publication(1, 1, nodes)?;
    let picture = &mut publish.views_full[0].nodes[2];
    picture.component = Component::Image;
    picture.asset = Some(wire::AssetRef {
        id: manifest.id.clone(),
        digest: manifest.digest.clone(),
    });
    // Both at once: neither is valid without the other.
    publish.asset_manifests = vec![manifest];
    Session::new()?.adopt(publish)
}

/// The runner's bytes: two frames of a tenth of a second.
fn two_frames(asset: &scene::Asset) -> Result<Vec<u8>> {
    Ok(match asset.manifest.kind {
        AssetKind::WebP => webp(2, 100),
        _ => gif(2, 100),
    })
}

/// The region with a picture of `kind` that plays, once its bytes are here.
fn playing(cx: &mut TestAppContext, kind: AssetKind) -> (Entity<Host>, &mut VisualTestContext) {
    let bytes = match kind {
        AssetKind::WebP => webp(2, 100),
        _ => gif(2, 100),
    };
    let scene = scene(manifest(kind, &bytes, 2)).unwrap_or_else(|e| panic!("{kind:?}: {e}"));
    let (view, cx) = host_scene(cx, scene);
    view.update(cx, |host, cx| {
        host.state.pictures = Pictures::from(two_frames as fn(&scene::Asset) -> _);
        cx.notify();
    });
    cx.run_until_parked();
    let shown = view.update(cx, |host, _| host.state.pictures.shown(2));
    assert_eq!(shown, Shown::Picture, "{kind:?}");
    (view, cx)
}

/// herdr-app #1837: a two-frame picture changes ten times in a second, in
/// its own place, and nothing around it is built or asked to draw again.
#[gpui::test]
fn issue_1837_an_animated_picture_plays_without_its_view_drawn_again(cx: &mut TestAppContext) {
    for kind in [AssetKind::WebP, AssetKind::Gif] {
        let (view, cx) = playing(cx, kind);
        assert_eq!(bounds(cx, 2).size, size(px(40.), px(40.)), "its own shape");
        let notified = under_root(&view, cx);
        BUILT.set(0);
        PAINTED.take();
        for _ in 0..10 {
            step(cx, 100);
        }
        let shown = PAINTED.take();
        assert_eq!(shown.len(), 10, "{kind:?}: {shown:?}");
        assert!(
            shown.windows(2).all(|pair| pair[0] != pair[1]),
            "{kind:?}: {shown:?}"
        );
        assert_eq!((BUILT.get(), notified.get()), (0, 0), "{kind:?}");
        // With its view drawn again it is still painted once, by the layer.
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(PAINTED.take().len(), 1, "{kind:?}: painted twice");
        // Reduce Motion: the first frame, once.
        cx.update(|_, cx| cx.set_reduce_motion(true));
        cx.run_until_parked();
        PAINTED.take();
        step(cx, 100);
        step(cx, 100);
        assert_eq!(PAINTED.take(), [0; 0], "{kind:?}: steps with Reduce Motion");
        cx.update(|_, cx| cx.set_reduce_motion(false));
    }
}

/// The frames of `bytes` as the pictures of a view get them, `None` for one
/// that shows its first frame.
fn read(
    bytes: &[u8],
    manifest: &AssetManifest,
    room: usize,
) -> std::result::Result<Option<usize>, PictureError> {
    let frames = Frames::read(manifest, bytes, room)?;
    Ok(frames.map(|frames| frames.image.frame_count()))
}

/// A picture is a host program's data: broken bytes and an animation without
/// end stay out of the window's memory. (Another size than announced is
/// `picture_tests.rs`'s.)
#[test]
fn issue_1837_a_picture_is_checked_before_it_plays() {
    let still = webp(1, 100);
    let one = manifest(AssetKind::WebP, &still, 1);
    assert!(read(&still[..still.len() - 9], &one, ROOM).is_err());
    assert!(read(&still, &manifest(AssetKind::Gif, &still, 1), ROOM).is_err());
    // 16 MiB are 65,536 frames of 8 x 8.
    let endless = gif(65_600, 20);
    let of = manifest(AssetKind::Gif, &endless, 65_600);
    assert!(matches!(read(&endless, &of, ROOM), Ok(None)));
}

/// Many tiny frames, a frame far larger than its picture and many pictures
/// that play cost more than one picture's pixels say.
#[test]
fn issue_1837_the_cost_of_an_animation_is_bounded() {
    for (frames, plays) in [(1_000, Some(1_000)), (1_001, None)] {
        let bytes = gif(frames, 20);
        let read = read(&bytes, &manifest(AssetKind::Gif, &bytes, frames), ROOM);
        assert_eq!(
            read.unwrap_or_else(|e| panic!("{e}")),
            plays,
            "{frames} frames"
        );
    }
    let mut large = Vec::new();
    let mut encoder = image::codecs::gif::GifEncoder::new(&mut large);
    for side in [SIDE as u32, 256] {
        let frame = Frame::new(RgbaImage::from_pixel(side, side, Rgba([9, 9, 9, 255])));
        encoder
            .encode_frame(frame)
            .unwrap_or_else(|e| panic!("{e}"));
    }
    drop(encoder);
    let refused = read(&large, &manifest(AssetKind::Gif, &large, 2), ROOM);
    assert!(refused.is_err(), "a frame of 256 x 256 in 8 x 8");

    // The same in a WebP, whose lossy frame says 16,383 x 16,383; also where
    // there is no room for its frames.
    let mut lossy = webp(1, 100);
    let still = [0x10, 0, 0, 0x9d, 1, 0x2a, 0xff, 0x3f, 0xff, 0x3f];
    let side = [SIDE as u8 - 1, 0, 0];
    let place = [[0; 6].as_slice(), &side, &side, &[100, 0, 0, 0]].concat();
    lossy.extend(chunk(b"ANMF", &[place, chunk(b"VP8 ", &still)].concat()));
    let length = (lossy.len() as u32 - 8).to_le_bytes();
    lossy[4..8].copy_from_slice(&length);
    for room in [ROOM, 0] {
        let refused = read(&lossy, &manifest(AssetKind::WebP, &lossy, 2), room);
        assert!(matches!(refused, Err(PictureError::Size)), "{refused:?}");
    }

    // Two frames fit, a third does not.
    let frame = SIDE * SIDE * 4;
    for (frames, plays) in [(2, Some(2)), (3, None)] {
        let bytes = gif(frames, 20);
        let manifest = manifest(AssetKind::Gif, &bytes, frames);
        let read = read(&bytes, &manifest, 2 * frame);
        assert_eq!(
            read.unwrap_or_else(|e| panic!("{e}")),
            plays,
            "{frames} in the room for 2"
        );
    }
}

/// What a view already plays counts for the next animation; the pictures of a
/// view that went leave the window.
#[gpui::test]
fn issue_1837_a_view_shares_its_room_and_gives_its_pictures_back(cx: &mut TestAppContext) {
    let (view, cx) = playing(cx, AssetKind::Gif);
    let pictures = view.update(cx, |host, _| host.state.pictures.clone());
    let digest = pictures.digest(2).unwrap_or_default();
    let taken = 2 * SIDE * SIDE * 4;
    assert_eq!(pictures.animation_room("another"), MAX_SCENE_BYTES - taken);
    assert_eq!(pictures.animation_room(&digest), MAX_SCENE_BYTES);
    view.update(cx, |host, cx| {
        host.state.install(Fixture::Counter.adopt());
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(pictures.held(), (0, 0));
    assert_eq!(pictures.animation_room("another"), MAX_SCENE_BYTES);
}
