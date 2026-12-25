//! A banner when an agent needs the person or has finished, on every
//! connected host and both Herdrs. The model says which change is news: once
//! per agent and turn, and never for an agent in front of the person.
//!
//! Delivery, Mute and Quiet hours are the notification settings'. With
//! Toast, this banner stands in for the unnamed toast of the same Herdr 1
//! event; with System, Herdr 1's own events post as before and Herdr 2's news
//! posts the same unnamed text, so no host text leaves the app.
use super::{actions::AgentTarget, feed};
use crate::{
    Error, Result,
    app::Smoke,
    board::snapshot,
    notifications::Route,
    shell::{
        HerdrKind,
        herdr2_frame::sidebar::CoreRow,
        sidebar::view::SidebarTap,
        style::{color, metric, radius, shadow, text, weight},
        text_size::TextPoints as _,
    },
};
use chrono::Timelike as _;
use gpui::{AnyElement, Context, Role, div, prelude::*, px, rgb};
use std::collections::VecDeque;
use yebisu_parity::inbox::{AgentKey, Banner, Group, Herdr, News};

/// How long a banner stays, as the toast does.
const SHOWN_MS: u64 = 5_000;
/// Most banners at once; an older one goes, its row keeps the news.
const MOST: usize = 3;
/// System notifications whose tap still opens their agent.
const POSTED: usize = 64;

#[derive(Debug)]
struct Shown {
    banner: Banner,
    /// The daemon it came from: a tap on another daemon's agent is stale.
    epoch: String,
    until_ms: u64,
}

#[derive(Debug, Default)]
pub(super) struct Banners {
    /// Newest first.
    shown: VecDeque<Shown>,
    posted: VecDeque<(String, AgentKey, String)>,
}

impl Banners {
    /// The same daemon is listed under `to` now: a tap opens it there.
    pub(super) fn hand_over(&mut self, from: &str, to: &str, herdr: Herdr, epoch: &str) {
        let shown = self.shown.iter_mut();
        let shown = shown.map(|shown| (&mut shown.banner.key, &shown.epoch));
        let posted = self.posted.iter_mut();
        let posted = posted.map(|(_, key, epoch)| (key, &*epoch));
        for (key, of) in shown.chain(posted) {
            if key.herdr == herdr && key.host == from && of == epoch {
                key.host = to.to_owned();
            }
        }
    }
}

fn title(news: News) -> &'static str {
    match news {
        News::NeedsYou => "Agent needs attention",
        News::Done => "Agent finished",
    }
}

fn minute() -> u16 {
    let now = chrono::Local::now();
    (now.hour() * 60 + now.minute()) as u16
}

impl Smoke {
    /// Whether the Inbox tells of this Herdr 1 pane, so that the unnamed
    /// toast for the same event would be a second one.
    pub(crate) fn inbox_tells_of(&self, host: &str, pane: &str) -> bool {
        // The Inbox may list the pane under another address of the machine.
        let folds = self.same_host_folds();
        let host = folds.lead(host, HerdrKind::Herdr1);
        self.notifications.policy.route == Route::Toast
            && self
                .shell
                .inbox
                .index
                .contains_key(&feed::daemon_key(host, pane))
    }

    pub(super) fn show_banner(&mut self, banner: Banner, now: u64, cx: &mut Context<Self>) {
        self.show_banner_at(banner, now, minute(), cx);
    }

    pub(super) fn show_banner_at(
        &mut self,
        banner: Banner,
        now: u64,
        minute: u16,
        cx: &mut Context<Self>,
    ) {
        let policy = &self.notifications.policy;
        if policy.suppression(minute).is_some() {
            return;
        }
        let list = (banner.key.host.clone(), banner.key.herdr);
        let Some(epoch) = self.shell.inbox.live.get(&list).cloned() else {
            return;
        };
        match policy.route {
            Route::Off => {}
            Route::System => {
                // Herdr 1's own event posts it already.
                if banner.key.herdr == Herdr::Two {
                    let tag = self.notifications.post_plain(title(banner.news));
                    let posted = &mut self.shell.inbox.banners.posted;
                    posted.truncate(POSTED - 1);
                    posted.push_front((tag, banner.key, epoch));
                }
            }
            Route::Toast => {
                if !self.notifications.active {
                    return;
                }
                let shown = &mut self.shell.inbox.banners.shown;
                shown.retain(|old| old.banner.key != banner.key);
                shown.truncate(MOST - 1);
                shown.push_front(Shown {
                    banner,
                    epoch,
                    until_ms: now.saturating_add(SHOWN_MS),
                });
                cx.notify();
            }
        }
    }

    /// Drops banners whose time is over or whose news is: the agent was seen,
    /// works again, or its host is gone; true when one went.
    pub(super) fn poll_banners(&mut self, now: u64) -> bool {
        let mut banners = std::mem::take(&mut self.shell.inbox.banners.shown);
        let before = banners.len();
        let allowed = self.notifications.active
            && self.notifications.policy.route == Route::Toast
            && self.notifications.policy.suppression(minute()).is_none();
        banners.retain(|shown| {
            let row = self.inbox_row(&feed::identity(&shown.banner.key));
            let wanted = match shown.banner.news {
                News::NeedsYou => Group::NeedsYou,
                News::Done => Group::Done,
            };
            allowed
                && now < shown.until_ms
                && row.is_some_and(|row| row.group == wanted && row.epoch == shown.epoch)
        });
        let changed = banners.len() != before;
        self.shell.inbox.banners.shown = banners;
        changed
    }

    pub(super) fn forget_banners(&mut self, host: &str) {
        let other = |key: &AgentKey| feed::saved_host(&key.host) != host;
        let banners = &mut self.shell.inbox.banners;
        banners.shown.retain(|shown| other(&shown.banner.key));
        banners.posted.retain(|(_, key, _)| other(key));
    }

    pub(crate) fn has_banners(&self) -> bool {
        !self.shell.inbox.banners.shown.is_empty()
    }

    /// The response to a system notification of `show_banner`; false when
    /// the tag is not one of them.
    pub(crate) fn open_posted_banner(&mut self, tag: &str, cx: &mut Context<Self>) -> bool {
        let posted = &mut self.shell.inbox.banners.posted;
        let Some(at) = posted.iter().position(|(known, ..)| known == tag) else {
            return false;
        };
        if let Some((_, key, epoch)) = posted.remove(at) {
            self.open_from_banner(&key, &epoch, cx);
        }
        true
    }

    fn open_from_banner(&mut self, key: &AgentKey, epoch: &str, cx: &mut Context<Self>) {
        match self.open_inbox_agent(key, epoch, cx) {
            Ok(()) => {
                let shown = &mut self.shell.inbox.banners.shown;
                shown.retain(|shown| shown.banner.key != *key);
                self.close_list_over_terminal();
            }
            Err(error) => self.notifications.set_status(error.to_string()),
        }
        cx.notify();
    }

    /// Opens an agent by name on the connection its host has now, if that is
    /// still the daemon (`epoch`) the news came from.
    fn open_inbox_agent(
        &mut self,
        key: &AgentKey,
        epoch: &str,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let stale = || Error::Ssh("This agent is not there any more".into());
        if self.input_modal() {
            return Err(Error::Ssh("Close the sheet first".into()));
        }
        let list = (key.host.clone(), key.herdr);
        if self.shell.inbox.live.get(&list).map(String::as_str) != Some(epoch) {
            return Err(stale());
        }
        let id = feed::identity(key);
        let terminal = self.terminal_for(&id.host, id.kind).ok_or_else(stale)?;
        let boot = snapshot(&terminal.live).map_or_else(String::new, |s| s.boot_id.clone());
        let target = AgentTarget {
            epoch: epoch.to_owned(),
            generation: terminal.link.generation,
            boot,
            id,
        };
        if !self.agent_target_current(&target) {
            return Err(stale());
        }
        let AgentTarget {
            id,
            boot,
            generation,
            ..
        } = target;
        match id.kind {
            HerdrKind::Herdr1 => self.sidebar_tap(SidebarTap::Agent {
                host: id.host,
                pane: id.pane,
                boot,
                generation,
            }),
            HerdrKind::Herdr2 => {
                self.open_herdr2_row(&id.host, &boot, generation, CoreRow::Agent(id.pane), cx)
            }
        }
    }

    /// The banners, newest first, for the notification panel.
    pub(crate) fn render_banners(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let shown = self.shell.inbox.banners.shown.iter().enumerate();
        shown
            .map(|(index, shown)| {
                let Banner {
                    key,
                    news,
                    title: name,
                    place,
                    detail,
                    ..
                } = &shown.banner;
                let (word, ink) = match news {
                    News::NeedsYou => (Group::NeedsYou.label(), color::YELLOW),
                    News::Done => (Group::Done.label(), color::GREEN),
                };
                let line = match detail {
                    Some(detail) => format!("{detail} · {place}"),
                    None => place.clone(),
                };
                let (key, epoch) = (key.clone(), shown.epoch.clone());
                div()
                    .id(("inbox-banner", index))
                    .debug_selector(move || format!("inbox-banner-{index}"))
                    .role(Role::Button)
                    .aria_label(format!("{word}: {name}, {line}"))
                    .relative()
                    .occlude()
                    .w_full()
                    .min_h(px(metric::TOUCH))
                    .mb(px(metric::INLINE_GAP))
                    .px(px(metric::INSET))
                    .py(px(metric::SMALL_INSET))
                    .rounded(radius::of(radius::POPOVER))
                    .bg(rgb(color::RAISED))
                    .text_color(rgb(color::TEXT))
                    .shadow(vec![shadow::EDIT_BAR.box_shadow()])
                    .child(
                        div()
                            .flex()
                            .gap(px(metric::INLINE_GAP))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_points(text::NAME)
                                    .font_weight(weight::SEMIBOLD)
                                    .child(name.clone()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_points(text::SECONDARY)
                                    .font_weight(weight::BOLD)
                                    .text_color(rgb(ink))
                                    .child(word),
                            ),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_points(text::SECONDARY)
                            .text_color(rgb(color::MUTED))
                            .child(line),
                    )
                    .when(index == 0, |banner| {
                        banner.children(crate::qa_ax::mark(crate::qa_ax::ids::INBOX_BANNER, word))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.dismiss_virtual_keyboard();
                        this.open_from_banner(&key, &epoch, cx);
                    }))
                    .into_any_element()
            })
            .collect()
    }
}
