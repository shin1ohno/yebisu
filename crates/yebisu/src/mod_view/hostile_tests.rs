//! What a mod publishes to harm the app: pictures and shapes that would take
//! the stack, the memory or the UI thread.
use super::draw_tests::host_scene;
use super::fixtures::{Session, dim, manifest, method, picture, publication, style, with};
use super::pictures::{Decoded, Error as PictureError, Fit, Pictures, Variant};
use super::*;
use gpui::{SvgRenderer, TestAppContext};
use yebisu_mod_wire::{Argument, AssetKind, Component, Node};

fn adopt(nodes: Vec<Node>) -> Scene {
    let publish = publication(1, 1, nodes).unwrap();
    Session::new().unwrap().adopt(publish).unwrap()
}

/// Reads and draws an SVG on a thread with the stack of a GCD worker. A stack
/// that is too small ends the whole test process.
fn drawn(inside: String) -> std::result::Result<(), PictureError> {
    let text =
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20">{inside}</svg>"#);
    let mut asset = scene::Asset {
        manifest: manifest("pic").unwrap(),
    };
    asset.manifest.kind = AssetKind::Svg;
    let variant = Variant {
        fit: Fit {
            width: 20,
            height: 20,
            x: 0,
            y: 0,
            w: 20,
            h: 20,
        },
        pixelated: false,
        ink: None,
    };
    let worker = std::thread::Builder::new().stack_size(512 << 10);
    let read = worker.spawn(move || {
        let vectors = SvgRenderer::new(Arc::new(()));
        Decoded::read(&asset, text.as_bytes(), &[variant], &vectors).map(|_| ())
    });
    read.unwrap().join().unwrap()
}

/// `count` elements of `kind`, each with what is in it drawn through the next.
fn chain(kind: &str, attribute: &str, count: usize, last: usize) -> String {
    let part = |at: usize| {
        let next = if at + 1 < count { at + 1 } else { last };
        format!(
            "<{kind} id='m{at}'><rect width='9' height='9' {attribute}='url(#m{next})'/></{kind}>"
        )
    };
    let parts: String = (0..count).map(part).collect();
    format!("<defs>{parts}</defs><rect width='9' height='9' {attribute}='url(#m0)'/>")
}

#[test]
fn issue_1767_an_svg_cannot_take_the_stack_or_the_memory() {
    let nested = |depth: usize| {
        let (open, close) = ("<g opacity='.9'>".repeat(depth), "</g>".repeat(depth));
        format!("{open}<rect width='9' height='9'/>{close}")
    };
    // Drawn, on a stack that takes 32 levels without a thread of its own.
    drawn(nested(200)).unwrap();
    drawn(chain("mask", "mask", 20, 99)).unwrap();
    let copies = |count: usize| {
        let part = "<rect width='.1' height='.1'/>".repeat(count);
        let users = "<rect width='9' height='9' clip-path='url(#m)'/>".repeat(count);
        format!(
            "<defs><clipPath id='m' clipPathUnits='objectBoundingBox'>{part}</clipPath></defs>{users}"
        )
    };
    drawn(copies(9)).unwrap();
    let styled = "<style>.a, .b{mask:url(#m)} rect{fill:#fff}</style>\
        <mask id='m'><rect class='c' width='9' height='9'/></mask>\
        <rect class='b' width='9' height='9'/>";
    drawn(styled.into()).unwrap();
    let marked = |corners: usize| {
        let line = "L1 1".repeat(corners);
        let arrow = "<path d='M0 0L1 1'/>".repeat(20);
        format!(
            "<marker id='a'>{arrow}</marker><path d='M0 0{line}' stroke='red' marker-mid='url(#a)'/>"
        )
    };
    drawn(marked(20)).unwrap();
    for (name, refused) in [
        ("deep", nested(1_000)),
        ("a ring of masks", chain("mask", "mask", 3, 0)),
        ("a ring of clips", chain("clipPath", "clip-path", 3, 0)),
        ("a long chain", chain("mask", "mask", 5_000, 9_999)),
        (
            "a ring in a style sheet",
            styled.replace("class='c'", "class='a'"),
        ),
        ("copies", copies(1_000)),
        ("markers", marked(20_000)),
    ] {
        assert!(matches!(drawn(refused), Err(PictureError::Large)), "{name}");
    }
}

#[gpui::test]
fn issue_1180_many_large_pictures_stay_in_the_memory_of_one_view(cx: &mut TestAppContext) {
    // The fixture file of each letter is a picture of its own.
    let name = |index: usize| char::from(b'0' + index as u8).to_string();
    let large = |index: usize| {
        let sharp = vec![Argument::Text("pixelated".into())];
        let ops = vec![
            style("absolute").unwrap(),
            dim("size", 700. + index as f64),
            method("image_rendering", sharp),
        ];
        picture(Component::Image, &name(index), ops).unwrap()
    };
    let names: Vec<String> = (1..=40).map(name).collect();
    let children: Vec<usize> = (1..=40).collect();
    let mut nodes = vec![with(
        Component::Div,
        None,
        &children,
        vec![style("size_full").unwrap()],
    )];
    nodes.extend(children.iter().map(|&index| large(index)));
    let mut publish = publication(1, 1, nodes).unwrap();
    publish.asset_manifests = names.iter().map(|name| manifest(name).unwrap()).collect();
    let scene = Session::new().unwrap().adopt(publish).unwrap();
    let (view, cx) = host_scene(cx, scene);
    // A region as large as the window.
    view.update(cx, |host, cx| {
        host.size = (700., 700.);
        cx.notify();
    });
    cx.run_until_parked();
    let pictures = view.update(cx, |host, _| host.state.pictures.clone());
    assert_eq!(pictures.held().0, 40);
    let pixels = pictures.pixels();
    assert!(pixels > 8_000_000, "as many as fit are made: {pixels}");
    assert!(pixels <= 24_000_000, "{pixels}");
}

#[gpui::test]
fn issue_1180_pictures_that_change_their_size_give_the_old_ones_back(cx: &mut TestAppContext) {
    let names = ["a", "b", "c"];
    let sized = |revision: u64| {
        let show = |name: &&str| {
            let sharp = vec![Argument::Text("pixelated".into())];
            let ops = vec![
                style("absolute").unwrap(),
                dim("size", 700. + revision as f64),
                method("image_rendering", sharp),
            ];
            picture(Component::Image, name, ops).unwrap()
        };
        let mut nodes = vec![with(Component::Div, None, &[1, 2, 3], vec![])];
        nodes.extend(names.iter().map(show));
        let mut publish = publication(revision, revision, nodes).unwrap();
        publish.asset_manifests = names.map(|name| manifest(name).unwrap()).into();
        Session::new().unwrap().adopt(publish).unwrap()
    };
    let (view, cx) = host_scene(cx, sized(1));
    let pictures: Pictures = view.update(cx, |host, _| host.state.pictures.clone());
    for revision in 2..20 {
        view.update(cx, |host, cx| {
            host.size = (700., 700.);
            host.state.install(Ok(sized(revision)));
            cx.notify();
        });
        cx.run_until_parked();
        // More than all of them would take: the ones not drawn any more go,
        // and each picture is drawn at its own size in the end.
        for node in 1..=3 {
            let drawn = pictures.variants(node)[0].fit.width;
            assert_eq!(drawn, 2 * (700 + revision as u32), "{node}");
        }
        assert!(pictures.pixels() <= 24_000_000, "{}", pictures.pixels());
    }
}

/// A closed shape of `count` lines, each of which crosses most others.
fn star(count: usize, part: bool) -> Node {
    let spot = |at: usize| {
        let turn = at as f64 * 2.4;
        let (x, y) = (200. + 190. * turn.cos(), 200. + 190. * turn.sin());
        if part && at == 1 {
            return vec![Argument::Text("50%".into()), Argument::Number(y)];
        }
        vec![Argument::Number(x), Argument::Number(y)]
    };
    let mut ops = vec![method("move_to", spot(0))];
    ops.extend((1..count).map(|at| method("line_to", spot(at))));
    with(Component::Path, None, &[], ops)
}

#[test]
fn issue_1492_a_fill_of_many_lines_is_not_worked_out_on_the_ui_thread() {
    let one = |node: Node| adopt(vec![with(Component::Div, None, &[1], vec![]), node]);
    let small = one(star(100, false));
    let shape = small.nodes[1].look.shape.clone().unwrap();
    assert_eq!((shape.steps.len(), shape.solid.len()), (100, 0));

    // An outline without crossings, as a chart has.
    let mut outline = vec![method(
        "move_to",
        vec![Argument::Number(0.), Argument::Number(90.)],
    )];
    outline.extend((0..2_000).map(|at| {
        let y = f64::from(at % 7);
        method(
            "line_to",
            vec![Argument::Number(f64::from(at)), Argument::Number(y)],
        )
    }));
    outline.push(method(
        "line_to",
        vec![Argument::Number(1_999.), Argument::Number(90.)],
    ));
    let chart = one(with(Component::Path, None, &[], outline));
    let shape = chart.nodes[1].look.shape.clone().unwrap();
    assert_eq!(shape.steps, []);
    let area: f32 = shape
        .solid
        .iter()
        .map(|[a, b, c]| ((b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1)).abs() / 2.)
        .sum();
    // 1,999 wide, and 90 less the mean of 0 to 6 high.
    assert!((area / (1_999. * 87.) - 1.).abs() < 0.01, "{area}");

    // More triangles than a frame may take, and one that needs its size.
    for node in [star(700, false), star(500, true)] {
        let refused = one(node);
        assert_eq!(refused.nodes[1].kind, Kind::Unknown(Component::Path));
    }
}

#[test]
fn issue_1492_a_mesh_shown_in_many_places_counts_each_time() {
    let mesh = |children: &[usize]| {
        let corners = "0 0 9 0 9 9 ".repeat(1_000);
        let texts = [corners, "ff0000 ".repeat(1_000)].map(Argument::Text);
        adopt(vec![
            with(Component::Div, None, children, vec![]),
            with(
                Component::Path,
                None,
                &[],
                vec![method("triangles", texts.to_vec())],
            ),
        ])
    };
    assert_eq!(mesh(&[1; 10]).nodes[1].kind, Kind::Path);
    let refused = mesh(&[1; 11]);
    assert_eq!(refused.nodes[1].kind, Kind::Unknown(Component::Path));
}
