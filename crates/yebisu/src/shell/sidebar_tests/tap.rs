use super::*;
use view::SidebarTap;

#[gpui::test]
fn a_row_tap_gives_the_host_that_is_left_its_composition(cx: &mut gpui::TestAppContext) {
    let mut desk = crate::input_port::tests::support::terminal(cx);
    desk.mark("のこり");
    desk.update(|this, _, cx| {
        cx.notify();
        assert!(this.sidebar_tap(SidebarTap::Host("B".into())).is_ok());
        assert_eq!(this.terminal.reconnect.target, "B");
        assert!(this.board.hidden.contains_key("sandbox"));
    });
    assert_eq!(desk.update(|this, _, _| this.composed().to_owned()), "");
    assert_eq!(
        crate::input_port::tests::support::texts(&desk.wire),
        ["のこり"]
    );
    // An agent row of a host without a reader is refused.
    desk.update(|this, _, _| {
        let refused = this.sidebar_tap(SidebarTap::Agent {
            host: "B".into(),
            pane: "w1:p1".into(),
            boot: "boot-v1".into(),
            generation: 0,
        });
        assert!(refused.is_err());
    });
}
