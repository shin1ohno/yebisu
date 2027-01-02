//! Pictures: how they are resampled, fetched, kept and replaced.
use super::draw_tests::{Host, bounds, frame, host_scene};
use super::fixtures::{Session, dim, manifest, method, picture, publication, style, with};
use super::pictures::{Decoded, Error as PictureError, Fit, Pictures, Shown, resample};
use super::*;
use gpui::{SvgRenderer, TestAppContext, VisualTestContext};
use yebisu_mod_wire::{Argument, AssetKind, Component, Node};

type Made = std::result::Result<(), Box<dyn std::error::Error>>;

/// Adopts `nodes`, which show the fixture files `names`.
fn adopt(pub_rev: u64, nodes: Vec<Node>, names: &[&str]) -> Result<Scene> {
    Session::new()?.adopt(publish(pub_rev, nodes, names)?)
}

fn publish(pub_rev: u64, nodes: Vec<Node>, names: &[&str]) -> Result<wire::Publish> {
    let mut publish = publication(pub_rev, pub_rev, nodes)?;
    let manifests = names.iter().map(|name| manifest(name));
    publish.asset_manifests = manifests.collect::<Result<_>>()?;
    Ok(publish)
}

fn whole(width: u32, height: u32) -> Fit {
    Fit {
        width,
        height,
        x: 0,
        y: 0,
        w: width,
        h: height,
    }
}

/// White, 200 by 100, with a black line one pixel wide every 50.
fn grid() -> Vec<u8> {
    let line = |x: u32| if x % 50 == 25 { 0 } else { 255 };
    (0..200 * 100)
        .flat_map(|at| [line(at % 200), line(at % 200), line(at % 200), 255])
        .collect()
}

#[test]
fn issue_1180_a_pixel_stays_sharp_when_large_and_a_thin_line_dark_when_small() {
    let drawn = |width: u32, height: u32| {
        resample(&grid(), 200, 100, whole(width, height))
            .unwrap_or_else(|| panic!("{width}x{height}"))
    };
    // 200%: two pixels of the line's own colour, and white beside them.
    let large = drawn(400, 200);
    assert_eq!(large.len(), 400 * 200 * 4);
    for (at, pixel) in large.as_chunks::<4>().0.iter().enumerate() {
        let black = matches!((at % 400) % 100, 50 | 51);
        let expected = if black { 0 } else { 255 };
        assert_eq!(pixel, &[expected, expected, expected, 255], "{at}");
    }
    // Smaller, every line is as dark as the others and as its share of white.
    for (width, height, share) in [(72, 36, 0.36), (66, 33, 0.33), (150, 75, 0.75)] {
        let small = drawn(width, height);
        let row = small.as_chunks::<4>().0.get(..width as usize);
        let dark = |line: u32| -> f64 {
            let middle = (f64::from(line * 50) + 25.5) * f64::from(width) / 200.;
            let near = |x: usize| (x as f64 + 0.5 - middle).abs() < 3.;
            let pixels = row.into_iter().flatten().enumerate();
            let sum: u32 = pixels
                .filter(|(x, _)| near(*x))
                .map(|(_, pixel)| u32::from(255 - pixel[0]))
                .sum();
            f64::from(sum) / 255.
        };
        for line in 0..4 {
            let error = (dark(line) / share - 1.).abs();
            assert!(error < 0.05, "{width}: line {line} is {error} off");
        }
    }
    // A part of the drawn picture is the same pixels.
    let part = Fit {
        x: 40,
        y: 10,
        w: 20,
        h: 5,
        ..whole(400, 200)
    };
    let part = resample(&grid(), 200, 100, part).unwrap_or_default();
    let start = (10 * 400 + 40) * 4;
    assert_eq!(part.get(..80), large.get(start..start + 80));
    assert_eq!(resample(&grid(), 200, 99, whole(10, 10)), None);
}

#[gpui::test]
fn issue_1180_a_zoomed_picture_is_drawn_from_its_own_pixels(cx: &mut TestAppContext) {
    let sharp = vec![Argument::Text("pixelated".into())];
    let nodes = vec![
        with(Component::VFlex, None, &[1, 2], vec![]),
        picture(Component::Image, "grid", vec![dim("w", 36.)]).unwrap(),
        picture(
            Component::Image,
            "pic",
            vec![dim("w", 60.), method("image_rendering", sharp)],
        )
        .unwrap(),
    ];
    let scene = adopt(1, nodes, &["grid", "pic"]).unwrap();
    let (view, cx) = host_scene(cx, scene);
    let pictures = view.update(cx, |host, _| host.state.pictures.clone());
    let scale = cx.update(|window, _| window.scale_factor());
    let device = |points: f32| (points * scale) as u32;
    let small = pictures.variants(1);
    assert_eq!(
        small.first().map(|v| (v.fit, v.pixelated)),
        Some((whole(device(36.), device(18.)), false))
    );
    let large = pictures.variants(2);
    assert_eq!(
        large.first().map(|v| (v.fit, v.pixelated)),
        Some((whole(device(60.), device(60.)), true))
    );
    // One side given, the other follows.
    assert_eq!(frame(cx, 1), (0., 0., 36., 18.));
}

#[gpui::test]
fn issue_1180_only_the_part_in_sight_of_a_large_picture_is_made(cx: &mut TestAppContext) {
    let sharp = vec![Argument::Text("pixelated".into())];
    let nodes = vec![
        with(
            Component::Div,
            None,
            &[1],
            vec![
                dim("w", 300.),
                dim("h", 200.),
                style("overflow_hidden").unwrap(),
            ],
        ),
        picture(
            Component::Image,
            "grid",
            vec![
                style("absolute").unwrap(),
                method_style("left", -40.),
                dim("w", 200. * 100.),
                dim("h", 100. * 100.),
                method("image_rendering", sharp),
            ],
        )
        .unwrap(),
    ];
    let scene = adopt(1, nodes, &["grid"]).unwrap();
    let (view, cx) = host_scene(cx, scene);
    let fit = view.update(cx, |host, _| host.state.pictures.variants(1))[0].fit;
    let scale = cx.update(|window, _| window.scale_factor());
    assert_eq!(fit.width, (20_000. * scale) as u32);
    assert!((fit.w as f32) < 300. * scale + 600., "{fit:?}");
    assert!((fit.h as f32) < 200. * scale + 600., "{fit:?}");
}

/// A style whose number can be negative.
fn method_style(name: &str, value: f64) -> wire::Op {
    wire::Op::ParamStyle {
        name: name.into(),
        args: vec![Argument::Number(value)],
    }
}

/// A column with a text, `name`'s picture and another text.
fn between(name: &str) -> Vec<Node> {
    vec![
        with(Component::VFlex, None, &[1, 2, 3], vec![]),
        with(Component::Text, Some("before"), &[], vec![]),
        picture(Component::Image, name, vec![]).unwrap_or_else(|e| panic!("{e}")),
        with(Component::Text, Some("after"), &[], vec![]),
    ]
}

#[gpui::test]
fn issue_1124_a_picture_stands_beside_the_text(cx: &mut TestAppContext) {
    let nodes = vec![
        with(Component::VFlex, None, &[1, 2], vec![]),
        with(Component::Text, Some("README"), &[], vec![]),
        picture(Component::Image, "grid", vec![]).unwrap(),
    ];
    let scene = adopt(1, nodes, &["grid"]).unwrap();
    assert_eq!(scene.nodes.len(), 3);
    assert_eq!(scene.nodes[1].text.as_deref(), Some("README"));
    let node = &scene.nodes[2];
    let asset = node.look.picture.as_ref().and_then(|it| it.asset.as_ref());
    let named = asset.map(|asset| (asset.manifest.id.as_str(), asset.size()));
    assert_eq!(
        (node.kind, named),
        (Kind::Image, Some(("grid", (200., 100.))))
    );
    let (view, cx) = host_scene(cx, scene);
    let (_, y, width, height) = frame(cx, 2);
    assert!(y > 0., "under the text");
    assert_eq!((width, height), (200., 100.));
    let shown = view.update(cx, |host, _| host.state.pictures.shown(2));
    assert_eq!(shown, Shown::Picture);
}

#[gpui::test]
fn issue_1767_a_picture_that_does_not_arrive_leaves_its_place_and_the_text(
    cx: &mut TestAppContext,
) {
    let scene = adopt(1, between("pic"), &["pic"]).unwrap();
    let kinds: Vec<Kind> = scene.nodes.iter().skip(1).map(|node| node.kind).collect();
    assert_eq!(kinds, [Kind::Text, Kind::Image, Kind::Text]);
    let (view, cx) = host_scene(cx, scene);
    let shown = |host: &mut Host| host.state.pictures.shown(2);
    assert_eq!(view.update(cx, |host, _| shown(host)), Shown::Picture);
    assert!(cx.debug_bounds("mod-picture-missing-2").is_none());

    // The runner has no such bytes: the manifest's digest matches none.
    let url = "http://127.0.0.1:48731/pic.png";
    let mut nodes = between("pic");
    nodes[2].text = Some(url.into());
    let other = manifest("other").unwrap();
    let mut wrong = publish(2, nodes, &["pic"]).unwrap();
    wrong.asset_manifests[0].digest = other.digest.clone();
    wrong.views_full[0].nodes[2].asset = Some(wire::AssetRef {
        id: "pic".into(),
        digest: other.digest,
    });
    let scene = Session::new().unwrap().adopt(wrong).unwrap();
    missing(&view, cx, scene);

    // Nor does an image that names no asset open the address it carries. The
    // pinned receiver refuses such a node, so the scene is made without it.
    let mut scene = adopt(3, between("pic"), &["pic"]).unwrap();
    scene.nodes[2].text = Some(url.into());
    if let Some(picture) = &mut scene.nodes[2].look.picture {
        picture.asset = None;
    }
    missing(&view, cx, scene);
}

/// Draws `scene`: a placeholder in the place of node 2, between both texts.
fn missing(view: &gpui::Entity<Host>, cx: &mut VisualTestContext, scene: Scene) {
    view.update(cx, |host, cx| {
        host.state.install(Ok(scene));
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("mod-picture-missing-2").is_some());
    let (before, after) = (bounds(cx, 1), bounds(cx, 3));
    assert!(before.bottom() < after.top());
    view.update(cx, |host, _| {
        assert_eq!(host.state.error, None);
        assert_eq!(host.state.pictures.shown(2), Shown::Missing);
        assert!(host.opened.is_empty());
    });
}

fn vectors() -> SvgRenderer {
    SvgRenderer::new(Arc::new(()))
}

#[test]
fn issue_1767_the_bytes_must_be_what_the_manifest_says_and_name_no_file() -> Made {
    let scene = adopt(1, between("pic"), &["pic"])?;
    let node = scene.nodes[2].look.picture.clone();
    let asset = node.and_then(|it| it.asset).ok_or("no asset")?;
    let bytes = fixtures::fetch(&asset)?;
    let read =
        |asset: &scene::Asset, bytes: &[u8]| Decoded::read(asset, bytes, (&[], 0), &vectors());
    assert!(read(&asset, &bytes).is_ok());
    assert!(matches!(
        read(&asset, bytes.get(..20).unwrap_or_default()),
        Err(PictureError::Decode(_))
    ));
    let mut smaller = asset.clone();
    smaller.manifest.width = 1;
    assert!(matches!(read(&smaller, &bytes), Err(PictureError::Size)));

    let mut svg = asset;
    svg.manifest.kind = AssetKind::Svg;
    let plain = |inside: &str| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:x="http://www.w3.org/2000/svg" width="2" height="2">{inside}</svg>"#
        )
    };
    assert!(
        read(
            &svg,
            plain("<!-- drawn by hand --><rect width='2' height='2'/>").as_bytes()
        )
        .is_ok()
    );
    for inside in [
        "<image href='/etc/logo.png' width='2' height='2'/>",
        "<x:image\nhref='logo.svg'/>",
        "<filter id='f'><feImage href='/etc/logo.png'/></filter>",
    ] {
        let refused = read(&svg, plain(inside).as_bytes());
        assert!(matches!(refused, Err(PictureError::Files)), "{inside}");
    }
    let entity = format!(
        "<!DOCTYPE svg [<!ENTITY i '&#60;image/>'>]>{}",
        plain("&i;")
    );
    assert!(matches!(
        read(&svg, entity.as_bytes()),
        Err(PictureError::Files)
    ));
    assert!(matches!(
        read(&svg, &[0x1f, 0x8b, 8]),
        Err(PictureError::Files)
    ));
    Ok(())
}

/// The file `name`, decoded, as if its transfer had ended.
fn decoded(scene: &Scene) -> (String, std::result::Result<Decoded, PictureError>) {
    let named = scene.nodes[1].look.picture.as_ref();
    let asset = named.and_then(|it| it.asset.clone());
    let asset = asset.unwrap_or_else(|| panic!("no asset"));
    let bytes = fixtures::fetch(&asset).unwrap_or_else(|e| panic!("{e}"));
    let decoded = Decoded::read(&asset, &bytes, (&[], 0), &vectors());
    (asset.digest().to_owned(), decoded)
}

fn live(pub_rev: u64, name: &str) -> Scene {
    let nodes = vec![
        with(Component::VFlex, None, &[1], vec![]),
        picture(Component::Image, name, vec![dim("w", 60.), dim("h", 60.)])
            .unwrap_or_else(|e| panic!("{e}")),
    ];
    adopt(pub_rev, nodes, &[name]).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn issue_692_the_last_picture_stays_until_the_next_is_decoded() {
    let mut state = ModViewState::default();
    let pictures = Pictures::default();
    let mut install = |scene: Scene| {
        state.install(Ok(scene));
        assert_eq!(state.error, None);
        let scene = state.scene.clone().unwrap_or_else(|| panic!("no scene"));
        pictures.follow(&scene);
        decoded(&scene)
    };
    let (a, bytes) = install(live(1, "a"));
    assert_eq!(pictures.shown(1), Shown::Coming);
    pictures.arrived(&a, bytes);
    assert_eq!(pictures.digest(1), Some(a.clone()));
    let (b, bytes) = install(live(2, "b"));
    assert_eq!(pictures.digest(1), Some(a), "a stays while b is on its way");
    assert_eq!(pictures.held().0, 1);
    pictures.arrived(&b, bytes);
    assert_eq!(pictures.digest(1), Some(b.clone()));
    assert_eq!(pictures.held().0, 1, "a is let go");
    // One that cannot be read leaves no old picture that would be wrong.
    let (c, _) = install(live(3, "c"));
    pictures.arrived(&c, Err(PictureError::Size));
    assert_eq!(pictures.shown(1), Shown::Missing);
}

#[gpui::test]
fn issue_692_thirty_live_frames_show_no_gap_and_hold_two_pictures(cx: &mut TestAppContext) {
    let (view, cx) = host_scene(cx, live(1, "frame-1"));
    let pictures = view.update(cx, |host, _| host.state.pictures.clone());
    assert_eq!(pictures.shown(1), Shown::Picture);
    for number in 2..=30 {
        let before = pictures.digest(1);
        view.update(cx, |host, cx| {
            host.state
                .install(Ok(live(number, &format!("frame-{number}"))));
            cx.notify();
        });
        // Drawn before its bytes are here.
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(pictures.shown(1), Shown::Picture, "frame {number}");
        assert_eq!(pictures.digest(1), before, "frame {number}");
        cx.run_until_parked();
        assert_ne!(pictures.digest(1), before, "frame {number}");
        let (held, _) = pictures.held();
        assert!(held <= 2, "frame {number}: {held} held");
    }
}
