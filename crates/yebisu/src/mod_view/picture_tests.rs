//! Pictures in a mod's view, from the bytes the line would bring.
use super::{
    draw::BUILT,
    draw_tests::{bounds, scene_host},
    fixtures::{Session, dim, publication, with},
    motion_tests::{step, under_root},
    picture::{PAINTED, Picture},
    *,
};
use gpui::{TestAppContext, px, size};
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

/// A view of a text over the picture `bytes`, 40 pt wide, adopted and
/// decoded from what the line brings.
fn scene(kind: AssetKind, bytes: &[u8], frames: usize) -> Result<Scene> {
    let manifest = manifest(kind, bytes, frames);
    let place = with(Component::Div, None, &[], vec![dim("w", 40.)]);
    let text = with(Component::Text, Some("Working"), &[], vec![dim("h", 20.)]);
    let nodes = vec![with(Component::VFlex, None, &[1, 2], vec![]), text, place];
    let mut publish = publication(1, 1, nodes)?;
    // Both at once: neither is valid without the other.
    publish.asset_manifests = vec![manifest.clone()];
    let picture = &mut publish.views_full[0].nodes[2];
    picture.component = Component::Image;
    picture.asset = Some(wire::AssetRef {
        id: manifest.id.clone(),
        digest: manifest.digest.clone(),
    });
    let mut session = Session::new()?;
    let mut scene = session.adopt(publish)?;
    let received = session.deliver(&manifest, bytes)?;
    scene.show(&manifest.id, &received)?;
    Ok(scene)
}

/// herdr-app #1837: a two-frame picture changes ten times in a second, in
/// its own place, and nothing around it is built or asked to draw again.
#[gpui::test]
fn issue_1837_an_animated_picture_plays_without_its_view_drawn_again(cx: &mut TestAppContext) {
    for (kind, bytes) in [
        (AssetKind::WebP, webp(2, 100)),
        (AssetKind::Gif, gif(2, 100)),
    ] {
        let scene = scene(kind, &bytes, 2).unwrap_or_else(|e| panic!("{kind:?}: {e}"));
        let (view, cx) = scene_host(cx, scene);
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

/// A picture is a host program's data: another size than announced, broken
/// bytes and an animation without end stay out of the window's memory.
#[test]
fn issue_1837_a_picture_is_checked_before_it_is_shown() {
    let still = webp(1, 100);
    let mut lies = manifest(AssetKind::WebP, &still, 1);
    lies.width = 4;
    assert!(
        Picture::decode(&still, &lies, ROOM).is_err(),
        "another size"
    );
    let true_one = manifest(AssetKind::WebP, &still, 1);
    assert!(Picture::decode(&still[..still.len() - 9], &true_one, ROOM).is_err());
    assert!(Picture::decode(&still, &manifest(AssetKind::Gif, &still, 1), ROOM).is_err());
    assert!(scene(AssetKind::Svg, b"<svg/>", 1).is_err());
    // 16 MiB are 65,536 frames of 8 x 8.
    let endless = gif(65_600, 20);
    let picture = Picture::decode(&endless, &manifest(AssetKind::Gif, &endless, 65_600), ROOM)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(!picture.plays());
    assert_eq!(picture.image.frame_count(), 1);
}

/// Many tiny frames, a frame far larger than its picture and many pictures
/// that play cost more than one picture's pixels say.
#[test]
fn issue_1837_the_cost_of_an_animation_is_bounded() {
    for (frames, plays) in [(1_000, true), (1_001, false)] {
        let bytes = gif(frames, 20);
        let picture = Picture::decode(&bytes, &manifest(AssetKind::Gif, &bytes, frames), ROOM)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(picture.plays(), plays, "{frames} frames");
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
    let refused = Picture::decode(&large, &manifest(AssetKind::Gif, &large, 2), ROOM);
    assert!(refused.is_err(), "a frame of 256 x 256 in 8 x 8");

    // The same in a WebP, whose lossy frame says 16,383 x 16,383.
    let mut lossy = webp(1, 100);
    let still = [0x10, 0, 0, 0x9d, 1, 0x2a, 0xff, 0x3f, 0xff, 0x3f];
    let side = [SIDE as u8 - 1, 0, 0];
    let place = [[0; 6].as_slice(), &side, &side, &[100, 0, 0, 0]].concat();
    lossy.extend(chunk(b"ANMF", &[place, chunk(b"VP8 ", &still)].concat()));
    let length = (lossy.len() as u32 - 8).to_le_bytes();
    lossy[4..8].copy_from_slice(&length);
    let refused = Picture::decode(&lossy, &manifest(AssetKind::WebP, &lossy, 2), ROOM);
    let Err(error) = refused else {
        panic!("a frame of 16,383 x 16,383 in 8 x 8");
    };
    assert_eq!(
        error.to_string(),
        "picture: a frame larger than its picture"
    );

    // Two frames fit, a third does not; what a scene already shows counts.
    let frame = SIDE * SIDE * 4;
    for (frames, plays) in [(2, true), (3, false)] {
        let bytes = gif(frames, 20);
        let manifest = manifest(AssetKind::Gif, &bytes, frames);
        let picture =
            Picture::decode(&bytes, &manifest, 2 * frame).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(picture.plays(), plays, "{frames} frames in the room for 2");
    }
    let scene = scene(AssetKind::Gif, &gif(2, 20), 2).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(scene.room("another"), 64 * 1024 * 1024 - 2 * frame);
    assert_eq!(scene.room("orb"), 64 * 1024 * 1024);
}

/// The pictures of a scene that went leave the window's atlas; those the next
/// one shows too stay.
#[test]
fn issue_1837_a_replaced_scene_gives_its_pictures_back() {
    let bytes = webp(2, 100);
    let first = scene(AssetKind::WebP, &bytes, 2).unwrap_or_else(|e| panic!("{e}"));
    let mut state = ModViewState::default();
    state.install(Ok(first.clone()));
    state.install(Ok(first));
    assert_eq!(state.gone.len(), 0, "still shown");
    state.install(Fixture::Counter.adopt());
    assert_eq!(state.gone.len(), 1);
}
