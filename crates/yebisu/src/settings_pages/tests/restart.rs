//! Every two-way choice the file holds is in force after a restart: the
//! first load gives it to the app, whose live values the next poll saves
//! back. One the load leaves out is lost there.
use super::support::{directory, open, wait};
use crate::{
    app::Smoke,
    settings::{SettingsHost, Values, input_options::FIELDS},
};
use gpui::{AppContext as _, TestAppContext};
use std::time::{Duration, Instant};

#[gpui::test]
fn every_stored_choice_is_in_force_after_a_restart(cx: &mut TestAppContext) {
    let root = directory("restart-choices");
    let mut stored = Values::default();
    for field in FIELDS {
        (field.set)(&mut stored, !field.default);
    }
    let mut host = open(&root);
    host.edit(stored.clone());
    wait(&mut host, SettingsHost::ready);
    drop(host);

    let view = cx.new(Smoke::new);
    let store = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("open: {e}"));
    view.update(cx, |this, _| this.settings = Some(store));
    let until = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_settings(cx);
        this.settings.as_ref().is_some_and(SettingsHost::loaded)
    }) {
        assert!(Instant::now() < until, "the file did not load");
        std::thread::sleep(Duration::from_millis(2));
    }
    // The next polls read the live values back into the draft.
    for _ in 0..3 {
        view.update(cx, |this, cx| this.poll_settings(cx));
    }
    view.read_with(cx, |this, _| {
        let live = this.settings_values();
        let draft = this.settings.as_ref().map(|host| host.draft.clone());
        for field in FIELDS {
            assert_eq!((field.get)(&live), !field.default, "{} live", field.key);
            assert_eq!(
                draft.as_ref().map(field.get),
                Some(!field.default),
                "{} draft",
                field.key
            );
        }
    });
}
