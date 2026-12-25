use super::*;

fn labels(item: &GalleryItem, all_stopped: bool) -> Vec<&'static str> {
    let acts = acts(item, all_stopped).into_iter();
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
