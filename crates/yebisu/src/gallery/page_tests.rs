use super::*;
use yebisu_scene_wire::GalleryStepState;

fn labels(item: &GalleryItem, all_stopped: bool) -> Vec<&'static str> {
    let acts = acts(item, &[], all_stopped).into_iter();
    acts.map(Act::label).collect()
}

#[test]
fn only_what_makes_sense_is_offered() {
    let mut item = GalleryItem::default();
    assert_eq!(labels(&item, false), ["Install…"]);
    assert_eq!(labels(&item, true), ["Install…"]);
    item.installed = true;
    assert_eq!(labels(&item, false), ["Open", "Stop", "Remove…"]);
    item.open = true;
    item.update = true;
    let all = ["Open", "Close It", "Update…", "Stop", "Remove…"];
    assert_eq!(labels(&item, false), all);
    // While everything is stopped nothing of it can be opened or started alone.
    assert_eq!(labels(&item, true), ["Update…", "Remove…"]);
    item.stopped = true;
    item.open = false;
    assert_eq!(labels(&item, false), ["Start", "Update…", "Remove…"]);
}

#[test]
fn a_setup_that_went_wrong_can_be_done_again() {
    let mut item = GalleryItem {
        installed: true,
        ..GalleryItem::default()
    };
    let steps = |state| {
        vec![GalleryStep {
            state,
            ..GalleryStep::default()
        }]
    };
    for (state, wanted) in [
        (GalleryStepState::Done, false),
        (GalleryStepState::Waiting, false),
        (GalleryStepState::Failed, true),
        (GalleryStepState::Asks, true),
    ] {
        let has = acts(&item, &steps(state), false).contains(&Act::SetUp);
        assert_eq!(has, wanted, "{state:?}");
    }
    item.update = true;
    let acts = acts(&item, &steps(GalleryStepState::Failed), false);
    assert!(!acts.contains(&Act::SetUp), "the update does it");
}
