//! Move up and Move down in a host row's menu: the order of the saved hosts,
//! which the sidebar, the rail and the Hosts sheet follow (herdr-app issue
//! 573).
use crate::{
    app::Smoke,
    setup::Job,
    shell::style::{color, metric},
};
use gpui::{AnyElement, Context, Role, div, prelude::*, px, rgb};

impl Smoke {
    /// The two rows; none for a host that is not saved or is the only one.
    pub(super) fn host_menu_moves(&self, host: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let hosts = &self.setup.hosts;
        let at = hosts.iter().position(|saved| saved == host)?;
        if hosts.len() < 2 {
            return None;
        }
        let row = |id: &'static str, label: &'static str, up: bool, enabled: bool| {
            let target = host.to_owned();
            let ink = if enabled {
                color::TEXT
            } else {
                color::DISABLED
            };
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .role(Role::Button)
                .aria_label(label)
                .min_h(px(metric::TOUCH))
                .px(px(metric::INSET))
                .flex()
                .items_center()
                .text_color(rgb(ink))
                .child(label)
                .when(enabled, |row| {
                    row.on_click(cx.listener(move |this, _, _, cx| {
                        this.shell.sidebar.long_press = None;
                        this.start_job(Job::Move(target.clone(), up), cx);
                        cx.notify();
                    }))
                })
        };
        // One host job at a time: another one would be dropped.
        let free = !self.setup.busy;
        let last = at + 1 == hosts.len();
        let up = row("sidebar-host-move-up", "Move up", true, free && at > 0);
        let down = row("sidebar-host-move-down", "Move down", false, free && !last);
        Some(div().child(up).child(down).into_any_element())
    }
}
