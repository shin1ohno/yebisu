//! What another screen takes along, and what it leaves alone. Against hosts:
//! `ux_lab::switch`.
use super::*;
use crate::shell::{
    HerdrKind,
    design::{Design, current},
    sidebar::AgentIdentity,
};
use gpui::{AppContext as _, TestAppContext};

fn agent() -> AgentIdentity {
    AgentIdentity {
        host: "studio".into(),
        kind: HerdrKind::Herdr2,
        pane: "t1".into(),
    }
}

#[gpui::test]
fn another_screen_starts_over_and_the_same_one_does_not(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        assert_eq!(current(), Design::default());
        this.shell.attention.dismiss();
        this.shell.advance.asks_for(Some(agent()));
        this.draw_screen(ScreenDesign::AsBefore, cx);
        assert!(this.shell.attention.is_dismissed(), "nothing changed");

        this.draw_screen(ScreenDesign::New, cx);
        assert_eq!(current(), Design::new_screen());
        assert!(!this.shell.attention.is_dismissed());
        assert!(!this.shell.advance.changes() && !this.shell.advance.holds());

        this.shell.attention.dismiss();
        this.draw_screen(ScreenDesign::New, cx);
        assert!(this.shell.attention.is_dismissed(), "the same screen again");
        this.draw_screen(ScreenDesign::AsBefore, cx);
        assert!(!this.shell.attention.is_dismissed());
        assert_eq!(current(), Design::default());
    });
}

#[gpui::test]
fn what_is_being_typed_and_chosen_stays(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        this.terminal.input.composition.text = "途中".into();
        this.setup_input.set_text("studio".into());
        let selection = this.board.selection;
        for screen in [ScreenDesign::New, ScreenDesign::AsBefore] {
            this.draw_screen(screen, cx);
            assert_eq!(this.terminal.input.composition.text, "途中");
            assert_eq!(this.setup_input.text, "studio");
            assert_eq!(this.board.selection, selection);
        }
    });
}
