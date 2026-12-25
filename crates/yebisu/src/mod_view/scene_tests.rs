//! R1 and R2: what the renderer adopted becomes the drawn scene, and what the
//! prototype cannot draw is refused whole.
use super::fixtures::{Session, callback, dim, publication, style, with};
use super::*;
use yebisu_mod_wire::{Argument, Component, Op};

fn adopt(nodes: Vec<yebisu_mod_wire::Node>) -> Result<Scene> {
    let mut session = Session::new()?;
    session.adopt(publication(1, 1, nodes)?)
}

#[test]
fn r1_scene_keeps_the_adopted_root_view_order_and_indices() {
    let scene = Fixture::Counter
        .adopt()
        .unwrap_or_else(|e| panic!("counter: {e}"));
    assert_eq!((scene.generation, scene.pub_rev, scene.root), (1, 1, 0));
    let kinds: Vec<Kind> = scene.nodes.iter().map(|n| n.kind).collect();
    assert_eq!(
        kinds,
        [
            Kind::Column,
            Kind::Text,
            Kind::Row,
            Kind::Button,
            Kind::Button
        ]
    );
    assert_eq!(scene.nodes[0].children, [1, 2]);
    assert_eq!(scene.nodes[2].children, [3, 4]);
    assert_eq!(scene.nodes[1].text.as_deref(), Some("Count 3"));
    assert_eq!(
        (scene.nodes[3].click, scene.nodes[4].click),
        (Some(7), Some(8))
    );
    let root = scene.nodes[0].style;
    assert!(root.fill);
    assert_eq!((root.padding, root.gap), (12., 8.));
    assert_eq!(
        (scene.nodes[3].style.width, scene.nodes[3].style.height),
        (Some(96.), Some(44.))
    );
}

#[test]
fn r1_every_fixture_passes_the_renderers_receiving_rules() {
    for fixture in Fixture::ALL {
        let scene = fixture
            .adopt()
            .unwrap_or_else(|e| panic!("{}: {e}", fixture.name()));
        assert!(scene.node(scene.root).is_some(), "{}", fixture.name());
        assert_eq!(Fixture::from_name(fixture.name()), Ok(fixture));
    }
    assert_eq!(
        Fixture::from_name("missing"),
        Err(Error::UnknownFixture("missing".into()))
    );
}

#[test]
fn r1_a_name_outside_the_reflection_tables_is_refused_by_the_renderer() -> Result<()> {
    let unknown = Op::Callback {
        name: "on_hover".into(),
        id: yebisu_mod_wire::Counter(3),
    };
    let publish = publication(1, 1, vec![with(Component::Div, None, &[], vec![unknown])])?;
    let mut session = Session::new()?;
    // A runner whose tables differ: it encodes what this renderer never listed.
    let mut theirs = tables();
    theirs.callbacks.insert("on_hover".into());
    let bytes = session.encode_with(publish, &theirs)?;
    let result = session.adopt_bytes(&bytes);
    assert_eq!(result, Err(Error::UnsupportedOp("on_hover".into())));
    Ok(())
}

#[test]
fn r2_a_component_the_prototype_cannot_draw_is_a_placeholder() -> Result<()> {
    let scene = adopt(vec![
        with(Component::VFlex, None, &[1], vec![]),
        with(Component::Progress, None, &[], vec![]),
    ])?;
    assert_eq!(scene.nodes[1].kind, Kind::Unknown(Component::Progress));
    Ok(())
}

#[test]
fn r2_a_style_argument_of_the_wrong_kind_refuses_the_scene() {
    let text = Op::ParamStyle {
        name: "w".into(),
        args: vec![Argument::Text("wide".into())],
    };
    assert_eq!(
        adopt(vec![with(Component::Div, None, &[], vec![text])]),
        Err(Error::StyleArgument("w".into()))
    );
}

fn background(value: Argument) -> Result<Scene> {
    let bg = Op::ParamStyle {
        name: "bg".into(),
        args: vec![value],
    };
    adopt(vec![
        with(Component::Div, None, &[1], vec![bg]),
        with(Component::Text, Some("sleep 600"), &[], vec![]),
    ])
}

#[test]
fn issue_1840_a_translucent_colour_is_drawn_and_an_unreadable_one_hides_nothing() -> Result<()> {
    let text = |value: &str| Argument::Text(value.into());
    let number = |value: u32| Argument::Number(f64::from(value));
    for (value, expected) in [
        (text("#ffffff80"), Some(0xFFFF_FF80)),
        (text("#00000000"), Some(0)),
        (text("#22AA33"), Some(0x22AA_33FF)),
        (text("#2a3"), Some(0x22AA_33FF)),
        (number(0xFFFF_FF80), Some(0xFFFF_FF80)),
        (number(0x22_AA33), Some(0x22AA_33FF)),
        // The report's own value: alpha appended to a colour that had one.
        (text("#ffffff8000"), None),
        (text("#+fffff"), None),
        (text("#ééé"), None),
        (text("red"), None),
        (text(""), None),
        (number(0xFFFF_FFFF), Some(0xFFFF_FFFF)),
        (Argument::Number(4_294_967_296.), None),
        (Argument::Number(-1.), None),
        (Argument::Number(0.5), None),
        (Argument::Bool(true), None),
    ] {
        let mut state = ModViewState::default();
        state.install(background(value.clone()));
        assert_eq!(state.error, None, "{value:?}");
        let scene = state.scene.unwrap_or_else(|| panic!("{value:?}: no scene"));
        assert_eq!(scene.nodes[0].style.background, expected, "{value:?}");
        assert_eq!(scene.nodes[1].text.as_deref(), Some("sleep 600"));
    }
    Ok(())
}

#[test]
fn issue_88_reloads_free_every_old_generation() {
    let first = Fixture::Nested
        .adopt()
        .unwrap_or_else(|e| panic!("nested: {e}"));
    let mut state = ModViewState::default();
    let mut installed = Vec::new();
    for generation in 1..=100 {
        let mut scene = first.clone();
        scene.generation = generation;
        state.install(Ok(scene));
        let drawn = state.scene.as_ref().unwrap_or_else(|| panic!("no scene"));
        installed.push(Arc::downgrade(drawn));
    }
    assert!(state.hit(Hit::Tap(2)));
    let alive: Vec<u64> = installed
        .iter()
        .filter_map(|scene| scene.upgrade())
        .map(|scene| scene.generation)
        .collect();
    assert_eq!(alive, [100]);
    let nodes = state.scene.as_ref().map(|scene| scene.nodes.len());
    assert_eq!(nodes, Some(first.nodes.len()));
    let events = state.events.drain();
    let sent: Vec<_> = events.iter().map(|e| (e.generation, e.target)).collect();
    assert_eq!(sent, [(100, 2)]);
}

#[test]
fn r2_a_refused_publication_keeps_the_last_scene_without_input() {
    let mut state = ModViewState::default();
    state.install(Fixture::Counter.adopt());
    state.focused = Some(3);
    assert!(state.scene.is_some());
    let wide = Op::ParamStyle {
        name: "w".into(),
        args: vec![Argument::Text("wide".into())],
    };
    let refused = adopt(vec![with(Component::Div, None, &[], vec![wide])]);
    let drawn = state.scene.clone();
    state.install(refused);
    assert_eq!(state.scene, drawn);
    assert_eq!(state.focused, None);
    assert_eq!(state.error, Some(Error::StyleArgument("w".into())));
    assert!(!state.hit(Hit::Tap(3)));
    assert_eq!(state.events.len(), 0);
}

#[test]
fn r1_fixture_helpers_name_registered_ops() -> Result<()> {
    let tables = tables();
    assert!(matches!(
        style("size_full")?,
        Op::NullaryStyle { index: 1, .. }
    ));
    assert!(style("flex_row").is_err());
    assert!(tables.param_styles.contains("w"));
    assert!(matches!(dim("h", 2.), Op::ParamStyle { .. }));
    assert!(tables.callbacks.contains("on_click"));
    assert!(matches!(callback("on_click", 1), Op::Callback { .. }));
    Ok(())
}
