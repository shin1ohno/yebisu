use super::nearby::{Device, Search, Snapshot, Status};
use crate::shell::text_size::{TextPoints as _, text_width};
use crate::{
    app::Smoke,
    shell::{
        add_host::{AddHostStep, SheetMode},
        style::{color, metric, radius, text, tint, weight},
    },
};
use gpui::{Context, Rgba, Role, Task, Window, div, prelude::*, px, rgb};
use herdr_ssh::Target;
use std::time::Duration;
use yebisu_parity::machines::Suggestion;

// Canvas v18 canvas.json notes.nearby, and the 56 pt row in fork 6c4b06eaa.
const ROW_HEIGHT: f32 = 56.;
/// What a device's name keeps, when it needs it, beside an address too long
/// for the row; otherwise the name takes all the room the address leaves.
const NAME_ROOM: f32 = 164.;
const SELECTION_MARK: f32 = text::PAGE_TITLE;
const POLL_INTERVAL: Duration = Duration::from_millis(150);

#[derive(Default)]
pub(super) struct NearbySheet {
    search: Option<Search>,
    poll: Option<Task<()>>,
    snapshot: Snapshot,
    chosen: Option<Suggestion>,
    /// The SSH options a suggestion wrote; other text is the person's own.
    pub(super) wrote: Option<String>,
    /// The Host field a suggestion wrote, and what was typed before it.
    pub(super) filled: Option<(String, String)>,
}

impl std::fmt::Debug for NearbySheet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NearbySheet")
            .field("snapshot", &self.snapshot)
            .field("chosen", &self.chosen)
            .finish_non_exhaustive()
    }
}

impl NearbySheet {
    fn already_saved(device: &Device, saved: &[String]) -> bool {
        let Some(candidate) = destination(&device.address) else {
            return true;
        };
        saved
            .iter()
            .filter_map(|target| Target::parse(target).ok())
            .any(|saved| saved.host == candidate.host && saved.port == candidate.port)
    }

    fn visible_devices<'a>(&'a self, saved: &'a [String]) -> impl Iterator<Item = &'a Device> {
        self.snapshot
            .devices
            .iter()
            .filter(|device| !Self::already_saved(device, saved))
    }

    /// The chosen machine while the Host field still names it.
    pub(super) fn current_choice(&self, typed: &str) -> Option<&Suggestion> {
        self.chosen.as_ref().filter(|chosen| {
            let address = place(chosen);
            match Target::parse(typed) {
                Ok(current) => destination(&address).is_some_and(|chosen| {
                    current.host == chosen.host && current.port == chosen.port
                }),
                Err(_) => typed == address,
            }
        })
    }

    fn chosen_is_current(&self, typed: &str) -> bool {
        self.current_choice(typed).is_some()
    }
}

/// The machine's `host[:port]`, without the account.
fn place(suggestion: &Suggestion) -> String {
    let text = suggestion.address.text();
    let bare = text.split_once('@').map(|(_, place)| place.to_owned());
    bare.unwrap_or(text)
}

fn destination(address: &str) -> Option<Target> {
    Target::parse(&format!("user@{address}")).ok()
}

impl Smoke {
    pub(super) fn nearby_needs_username(&self) -> bool {
        let typed = self.setup_input.text.trim();
        self.shell.hosts_sheet.nearby.chosen_is_current(typed) && Target::parse(typed).is_err()
    }

    pub(super) fn nearby_editable(&self) -> bool {
        !self.setup.busy
            && self.shell.hosts_sheet.add.as_ref().is_some_and(|session| {
                session.mode == SheetMode::Add && session.flow.step != AddHostStep::SignIn
            })
    }

    #[cfg(target_os = "ios")]
    fn browse_nearby(&mut self, restart: bool, cx: &mut Context<Self>) {
        if !cfg!(test)
            && self
                .shell
                .hosts_sheet
                .add
                .as_ref()
                .is_some_and(|session| session.mode == SheetMode::Add)
            && (restart || self.shell.hosts_sheet.nearby.search.is_none())
        {
            self.start_nearby_with(super::nearby::browse, cx);
        }
    }

    #[cfg(not(target_os = "ios"))]
    fn browse_nearby(&mut self, _: bool, _: &mut Context<Self>) {}

    pub(super) fn start_nearby_with(
        &mut self,
        browser: impl FnOnce(&super::nearby::Mailbox) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.shell.hosts_sheet.nearby.search.take();
        self.shell.hosts_sheet.nearby.poll.take();
        self.shell.hosts_sheet.nearby.snapshot = Snapshot::default();
        self.shell.hosts_sheet.nearby.search = Some(Search::start(browser));
        self.shell.hosts_sheet.nearby.poll = Some(cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(POLL_INTERVAL).await;
                if weak.update(cx, |this, cx| this.poll_nearby(cx)).is_err() {
                    break;
                }
            }
        }));
        cx.notify();
    }

    pub(super) fn poll_nearby(&mut self, cx: &mut Context<Self>) {
        let nearby = &mut self.shell.hosts_sheet.nearby;
        if let Some(snapshot) = nearby.search.as_ref().and_then(Search::take_latest)
            && snapshot != nearby.snapshot
        {
            nearby.snapshot = snapshot;
            cx.notify();
        }
    }

    /// Fills the form with a suggested machine. One that names its account
    /// and route needs nothing else, so its host key is read at once; the
    /// person still compares and trusts it.
    pub(super) fn choose_nearby(&mut self, chosen: &Suggestion, cx: &mut Context<Self>) {
        if !self.nearby_editable() {
            return;
        }
        let rows = self.suggested_machines();
        if !rows.rows.contains(chosen) {
            // The row can vanish between paint and pointer up.
            return;
        }
        let filled = self.filled(chosen);
        let typed = self.typed_by_hand().to_owned();
        self.shell.hosts_sheet.nearby.filled = Some((filled.host.clone(), typed));
        if filled.host != self.setup_input.text {
            self.setup_input.set_text(filled.host.clone());
            if Target::parse(&self.setup_input.text).is_err() {
                self.setup_input.selected = 0..0;
            }
            self.hosts_sync_field();
            self.setup.pending = None;
            self.setup.fingerprints.clear();
        }
        let routed = self.write_options(&filled.options, cx);
        let sheet = &mut self.shell.hosts_sheet;
        sheet.nearby.chosen = Some(chosen.clone());
        if let Some(field) = &sheet.name {
            let address = place(chosen);
            let name = filled.name.clone();
            field.update(cx, |field, cx| field.suggest(&address, name, cx));
        }
        if chosen.address.user().is_some() && routed && filled.ready() {
            self.hosts_scan(cx);
        }
        cx.notify();
    }

    pub(super) fn suggested_machines(&self) -> yebisu_parity::machines::Suggestions {
        let sheet = &self.shell.hosts_sheet;
        let devices = &sheet.nearby.snapshot.devices;
        sheet.sources.suggestions(devices, &self.setup.hosts)
    }

    pub(super) fn nearby_list(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        if self.shell.hosts_sheet.add.as_ref()?.mode != SheetMode::Add {
            return None;
        }
        self.browse_nearby(false, cx);
        let nearby = &self.shell.hosts_sheet.nearby;
        let named = self.shell.hosts_sheet.sources.named();
        // Host tests never trigger native browsing unless they inject a browser.
        if nearby.search.is_none() && !named {
            return None;
        }
        let machines = self.suggested_machines();
        let found = nearby.visible_devices(&self.setup.hosts).count();
        let status = match nearby.snapshot.status {
            Status::Searching => "Searching Bonjour…".into(),
            Status::WaitingForPermission => {
                "Waiting for iPadOS to allow yebisu on your local network…".into()
            }
            Status::Finished => {
                let noun = if found == 1 { "device" } else { "devices" };
                format!("Search finished. Found {found} {noun}.")
            }
            Status::Unavailable => {
                "Bonjour is unavailable. Check Local Network in Settings.".into()
            }
        };
        let editable = self.nearby_editable();
        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(metric::INLINE_GAP))
            .child(
                div()
                    .flex_none()
                    .text_points(text::SMALL)
                    .font_weight(weight::SEMIBOLD)
                    .text_color(rgb(color::MUTED))
                    .child(if named {
                        "SUGGESTED MACHINES"
                    } else {
                        "NEARBY DEVICES"
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_right()
                    .text_color(rgb(color::MUTED))
                    .child(status),
            )
            .when(
                matches!(
                    nearby.snapshot.status,
                    Status::Finished | Status::Unavailable
                ),
                |header| {
                    header.child(
                        super::view::button("nearby-search-again", "Search again", editable, false)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.nearby_editable() {
                                    this.browse_nearby(true, cx);
                                }
                            })),
                    )
                },
            );
        let list = div()
            .id("nearby-rows")
            .flex()
            .flex_col()
            .flex_shrink_0()
            .max_h(px(ROW_HEIGHT * 4.5))
            .overflow_y_scroll()
            .track_scroll(self.shell.indicators.nearby.handle())
            .on_scroll(self.shell.indicators.nearby.contain())
            .children(
                machines
                    .rows
                    .into_iter()
                    .enumerate()
                    .map(|(index, machine)| {
                        let current = nearby.current_choice(self.setup_input.text.trim());
                        let selected = current.is_some_and(|chosen| {
                            chosen.jumps == machine.jumps && place(chosen) == place(&machine)
                        });
                        let address = place(&machine);
                        // One private address can lie behind two routes.
                        let route: Vec<_> = machine.jumps.iter().map(|jump| jump.text()).collect();
                        let route = route.join(",");
                        let target = self.filled(&machine).host;
                        let sources = machine.sources_text();
                        let name = machine.name.clone();
                        let name_width = text_width(&name, weight::REGULAR, window);
                        div()
                            .id(gpui::SharedString::from(format!(
                                "nearby-device-{address}-{route}"
                            )))
                            .debug_selector(move || format!("nearby-device-{index}"))
                            .role(Role::Button)
                            .aria_label(format!("{name}, {target}, {sources}"))
                            .h(px(ROW_HEIGHT))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(metric::INLINE_GAP))
                            .px(px(metric::INLINE_GAP))
                            .rounded(radius::of(radius::CONTROL))
                            .when(selected, |row| row.bg::<Rgba>(tint::SELECTED.into()))
                            .when(editable, |row| {
                                row.cursor_pointer().hover(|row| row.bg(rgb(color::RAISED)))
                            })
                            .child(
                                div()
                                    .debug_selector(move || format!("nearby-name-{index}"))
                                    // Gives way before the address does.
                                    .flex_shrink(1000.)
                                    .min_w(px(name_width.min(NAME_ROOM)))
                                    .truncate()
                                    .child(name),
                            )
                            .child(
                                div()
                                    .debug_selector(move || format!("nearby-address-{index}"))
                                    .flex_auto()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(rgb(color::MUTED))
                                    .child(target),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(rgb(color::MUTED))
                                    .child(sources),
                            )
                            .when(selected, |row| {
                                row.child(
                                    div()
                                        .flex_none()
                                        .debug_selector(move || format!("nearby-chosen-{index}"))
                                        .size(px(SELECTION_MARK))
                                        .icon_points(SELECTION_MARK)
                                        .text_color(rgb(color::ACCENT))
                                        .child("✓"),
                                )
                            })
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.choose_nearby(&machine, cx)),
                            )
                    }),
            )
            .child(self.shell.indicators.nearby.thumb());
        Some(
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .child(header)
                .child(list)
                .children((machines.left_out > 0).then(|| {
                    div()
                        .text_color(rgb(color::MUTED))
                        .child(format!("{} more are not shown.", machines.left_out))
                })),
        )
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "nearby_tests.rs"]
mod tests;
