//! A banner when an agent needs the person or has finished, on every
//! connected host and both Herdrs. The model says which change is news: once
//! per agent and turn, and never for an agent in front of the person.
//!
//! Delivery, Mute and Quiet hours are the notification settings'. With
//! Toast, this banner stands in for the unnamed toast of the same Herdr 1
//! event; with System, Herdr 1's own events post as before and Herdr 2's news
//! posts the same unnamed text, so no host text leaves the app. The end of
//! a long Herdr 2 command is told the same way.
use super::{actions::AgentTarget, feed};
use crate::{
    Error, Result,
    app::Smoke,
    board::snapshot,
    notification_view::minute,
    notifications::{Route, Topic},
    shell::{
        HerdrKind,
        herdr2_frame::{session::split_pane_identity, sidebar::CoreRow},
        sidebar::view::SidebarTap,
        style::{color, metric, radius, shadow, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{AnyElement, Context, Role, div, prelude::*, px, rgb};
use sheprd_client::protocol::SemanticNotificationKind as Kind;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
};
use yebisu_parity::inbox::{AgentKey, Banner, Group, Herdr, News};

/// How long a banner stays, as the toast does.
const SHOWN_MS: u64 = 5_000;
/// How long an agent that rings on is quiet after it alerted, unless the
/// person opens it.
const BELL_MS: u64 = 60_000;
/// Most banners drawn at once; the rest are counted under them.
const MOST: usize = 3;
/// How long a tap waits for its host after the app comes back.
const WAITS_MS: u64 = 60_000;
/// Most news kept, drawn or held, and system notifications whose tap still
/// opens their agent.
const KEPT: usize = 64;

#[derive(Debug)]
struct Shown {
    banner: Banner,
    topic: Topic,
    /// The agent rang its bell while it works on (`poll_bells`).
    rang: bool,
    /// The daemon it came from: a tap on another daemon's agent is stale.
    epoch: String,
    /// When a shown one goes, or a held one is told.
    until_ms: u64,
}

#[derive(Debug, Default)]
pub(super) struct Banners {
    /// Newest first.
    shown: VecDeque<Shown>,
    /// Agents that must wait for the person a while longer before that is
    /// news (herdr-app #999).
    held: VecDeque<Shown>,
    posted: VecDeque<(String, AgentKey, String)>,
    /// When each agent's bell was told last, while that keeps it quiet, and
    /// the daemon epoch it rang in: a later one has other agents.
    rang: BTreeMap<AgentKey, (String, u64)>,
    /// The tapped one whose host is not back yet, until this time.
    tapped: Option<(AgentKey, String, u64)>,
}

impl Banners {
    /// The person went on by hand: a tap that still waits is over.
    pub(super) fn drop_tapped(&mut self) {
        self.tapped = None;
    }
}

impl Banners {
    /// The newest system notification's tag and the agent it opens.
    #[cfg(test)]
    pub(super) fn posted_to(&self) -> Option<(String, String)> {
        let (tag, key, _) = self.posted.front()?;
        Some((tag.clone(), key.pane.clone()))
    }

    /// The names on the banners, newest first.
    #[cfg(test)]
    pub(super) fn names(&self) -> Vec<String> {
        let shown = self.shown.iter();
        shown.map(|shown| shown.banner.title.clone()).collect()
    }

    /// How many are shown and how many are held.
    #[cfg(test)]
    pub(super) fn sizes(&self) -> (usize, usize) {
        (self.shown.len(), self.held.len())
    }
}

/// Host text without controls and marks that reorder what is around them,
/// as the model cleans an agent's texts.
fn plain(text: &str) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{061c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{feff}'
                | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}')
    };
    text.chars().filter(|c| !hidden(*c)).take(64).collect()
}

impl Topic {
    fn of(news: News) -> Self {
        match news {
            News::NeedsYou => Self::NeedsYou,
            News::Done => Self::Finished,
        }
    }

    /// The toast kind with the same colour.
    fn kind(self) -> Kind {
        match self {
            Self::NeedsYou => Kind::NeedsAttention,
            Self::Finished | Self::Command => Kind::Finished,
            Self::Update => Kind::UpdateInstalled,
            Self::Custom => Kind::Custom,
        }
    }
}

/// Puts `new` first in `list`, in place of an older one of the same agent.
fn keep_newest(list: &mut VecDeque<Shown>, new: Shown) {
    list.retain(|old| old.banner.key != new.banner.key);
    list.truncate(KEPT - 1);
    list.push_front(new);
}

impl Smoke {
    /// Whether the Inbox tells of this Herdr 1 pane, so that the unnamed
    /// toast for the same event would be a second one.
    pub(crate) fn inbox_tells_of(&self, host: &str, pane: &str) -> bool {
        self.notifications.policy.route == Route::Toast
            && self
                .shell
                .inbox
                .index
                .contains_key(&feed::daemon_key(host, pane))
    }

    pub(super) fn show_banner(&mut self, banner: Banner, now: u64, cx: &mut Context<Self>) {
        if banner.news == News::Done && self.is_helper(&banner.key) {
            return;
        }
        self.show_banner_at(banner, now, minute(), cx);
    }

    /// Whether it works for another agent (`facts::is_helper`): its finish is
    /// told to that agent, not to the person (herdr-app issue 1789). One that
    /// waits for the person still tells the person.
    fn is_helper(&self, key: &AgentKey) -> bool {
        let id = feed::identity(key);
        let (session, address) = split_pane_identity(&id.pane);
        let facts = self.session_facts(&id.host, session);
        id.kind == HerdrKind::Herdr2 && crate::core::kin::is_helper(&facts, address)
    }

    /// What a connected host's Herdr 2 session says of its terminals.
    fn session_facts(&self, host: &str, session: &str) -> Arc<crate::core::kin::Facts> {
        let mut terminals = self.board.terminals(&self.terminal);
        let core = terminals
            .find(|terminal| terminal.core_mode && terminal.reconnect.target == host)
            .and_then(|terminal| terminal.core.as_ref());
        core.and_then(|core| core.facts().remove(session))
            .unwrap_or_default()
    }

    /// An agent that works on and rings asks for the person without waiting
    /// (herdr-app issue 1780). Its state stays; one that is in front, waits or
    /// has finished is told of already. A burst of bells alerts once, and one that
    /// rings on alerts again after `BELL_MS`, or once the person has opened it.
    pub(super) fn poll_bells(
        &mut self,
        now: u64,
        viewed: &BTreeSet<AgentKey>,
        cx: &mut Context<Self>,
    ) {
        let mut rung = Vec::new();
        for terminal in self.board.terminals(&self.terminal).filter(|t| t.core_mode) {
            if let Some(core) = &terminal.core {
                let host = &terminal.reconnect.target;
                let bells = core.take_bells().into_iter();
                rung.extend(bells.map(|address| feed::core_key(host, core.name(), &address)));
            }
        }
        let quiet = &mut self.shell.inbox.banners.rang;
        quiet.retain(|key, (_, at)| now.saturating_sub(*at) < BELL_MS && !viewed.contains(key));
        for key in rung.into_iter().filter(|key| !viewed.contains(key)) {
            let row = self.inbox_row(&feed::identity(&key));
            let Some(row) = row.filter(|row| row.group == Group::Working) else {
                continue;
            };
            let told = self.shell.inbox.banners.rang.get(&key);
            if told.is_some_and(|(epoch, _)| *epoch == row.epoch) {
                continue;
            }
            let epoch = row.epoch.clone();
            let banner = Banner {
                key: key.clone(),
                news: News::NeedsYou,
                turn: None,
                title: row.title.clone(),
                place: row.place.clone(),
                detail: row.detail.clone(),
            };
            let news = Shown {
                banner,
                topic: Topic::NeedsYou,
                rang: true,
                epoch: epoch.clone(),
                until_ms: now,
            };
            // Told at once: no later look could say whether a bell still waits.
            if self.tell(news, now, minute(), cx) {
                self.shell.inbox.banners.rang.insert(key, (epoch, now));
            }
        }
    }

    pub(super) fn show_banner_at(
        &mut self,
        banner: Banner,
        now: u64,
        minute: u16,
        cx: &mut Context<Self>,
    ) {
        let topic = Topic::of(banner.news);
        let list = (banner.key.host.clone(), banner.key.herdr);
        let Some(epoch) = self.shell.inbox.live.get(&list).cloned() else {
            return;
        };
        let delay = self.notifications.policy.delay(topic);
        let news = Shown {
            banner,
            topic,
            rang: false,
            epoch,
            until_ms: now.saturating_add(u64::try_from(delay.as_millis()).unwrap_or(u64::MAX)),
        };
        if delay.is_zero() {
            self.tell(news, now, minute, cx);
        } else {
            keep_newest(&mut self.shell.inbox.banners.held, news);
        }
    }

    /// Tells of `news` now, as the notification settings want it; false when
    /// they want nothing told.
    fn tell(&mut self, news: Shown, now: u64, minute: u16, cx: &mut Context<Self>) -> bool {
        let policy = &self.notifications.policy;
        let key = &news.banner.key;
        if policy.suppression(minute).is_some()
            || !policy.wants(news.topic)
            || (self.shell.sidebar).is_agent_muted(&feed::identity(key), &news.epoch)
        {
            return false;
        }
        match policy.route {
            Route::Off => return false,
            Route::System => {
                // Herdr 1's own event posts it already.
                if key.herdr == Herdr::Two {
                    let who = format!("{}\0{}", key.host, key.pane);
                    let tag = self.notifications.post_plain(news.topic, &who);
                    let posted = &mut self.shell.inbox.banners.posted;
                    let full = posted.split_off(posted.len().min(KEPT - 1));
                    posted.push_front((tag, news.banner.key, news.epoch));
                    let tags = full.into_iter().map(|(tag, ..)| tag).collect();
                    self.notifications.withdraw(tags);
                }
            }
            Route::Toast => {
                if !self.notifications.active {
                    return false;
                }
                let until_ms = now.saturating_add(SHOWN_MS);
                let shown = &mut self.shell.inbox.banners.shown;
                keep_newest(shown, Shown { until_ms, ..news });
                cx.notify();
            }
        }
        true
    }

    /// The end of a long Herdr 2 command, unless the person watches it
    /// (herdr-app #749).
    pub(super) fn tell_commands(&mut self, now: u64, cx: &mut Context<Self>) {
        let mut ended = Vec::new();
        for terminal in self.board.terminals(&self.terminal) {
            let Some(core) = &terminal.core else {
                continue;
            };
            let host = &terminal.reconnect.target;
            for command in core.take_finished() {
                ended.push((feed::core_key(host, core.name(), &command.address), command));
            }
        }
        for (key, command) in ended {
            let id = feed::identity(&key);
            let list = (key.host.clone(), key.herdr);
            let Some(epoch) = self.shell.inbox.live.get(&list).cloned() else {
                continue;
            };
            if self.notifications.active && self.agent_in_front(&id) {
                continue;
            }
            let banner = Banner {
                key,
                news: News::Done,
                turn: None,
                title: plain(&command.program),
                place: format!(
                    "{} · {}",
                    plain(&command.address),
                    self.setup.host_name(&id.host)
                ),
                detail: Some("Command finished".into()),
            };
            let news = Shown {
                banner,
                topic: Topic::Command,
                rang: false,
                epoch,
                until_ms: now,
            };
            self.tell(news, now, minute(), cx);
        }
    }

    /// Whether the agent's row still says what `news` told, from the daemon
    /// that said it. A command's end stays true.
    fn still_news(&self, news: &Shown) -> bool {
        let wanted = match news.topic {
            Topic::NeedsYou if news.rang => Group::Working,
            Topic::NeedsYou => Group::NeedsYou,
            Topic::Finished => Group::Done,
            _ => {
                let key = &news.banner.key;
                let list = (key.host.clone(), key.herdr);
                return self.shell.inbox.live.get(&list) == Some(&news.epoch);
            }
        };
        self.inbox_row(&feed::identity(&news.banner.key))
            .is_some_and(|row| row.group == wanted && row.epoch == news.epoch)
    }

    /// Tells what was held long enough, and drops banners whose time is over
    /// or whose news is: the agent was seen or is in front (`viewed`), works
    /// again, or its host is gone; true when one went. While a host is away
    /// its held news waits: it is judged by what the host says when it is
    /// back.
    pub(super) fn poll_banners(
        &mut self,
        now: u64,
        viewed: &BTreeSet<AgentKey>,
        cx: &mut Context<Self>,
    ) -> bool {
        for news in std::mem::take(&mut self.shell.inbox.banners.held) {
            let key = &news.banner.key;
            let list = (key.host.clone(), key.herdr);
            if !self.shell.inbox.live.contains_key(&list) {
                self.shell.inbox.banners.held.push_back(news);
                continue;
            }
            if !self.still_news(&news) {
                continue;
            }
            if now >= news.until_ms {
                if !viewed.contains(&news.banner.key) {
                    self.tell(news, now, minute(), cx);
                }
            } else {
                self.shell.inbox.banners.held.push_back(news);
            }
        }
        let mut banners = std::mem::take(&mut self.shell.inbox.banners.shown);
        let before = banners.len();
        let allowed = self.notifications.active
            && self.notifications.policy.route == Route::Toast
            && self.notifications.policy.suppression(minute()).is_none();
        banners.retain(|shown| {
            allowed
                && self.notifications.policy.wants(shown.topic)
                && now < shown.until_ms
                && !viewed.contains(&shown.banner.key)
                && self.still_news(shown)
        });
        let changed = banners.len() != before;
        self.shell.inbox.banners.shown = banners;
        changed
    }

    pub(super) fn forget_banners(&mut self, host: &str) {
        let other = |key: &AgentKey| feed::saved_host(&key.host) != host;
        let banners = &mut self.shell.inbox.banners;
        banners.shown.retain(|shown| other(&shown.banner.key));
        banners.held.retain(|held| other(&held.banner.key));
        let mut tags = Vec::new();
        banners.posted.retain(|(tag, key, _)| {
            if !other(key) {
                tags.push(tag.clone());
            }
            other(key)
        });
        banners.tapped.take_if(|(key, ..)| !other(key));
        banners.rang.retain(|key, _| other(key));
        self.notifications.withdraw(tags);
        self.notifications.forget_host(host);
    }

    /// The name and second part of each banner, newest first.
    #[cfg(test)]
    pub(super) fn banner_texts(&self) -> Vec<(String, String)> {
        let shown = self.shell.inbox.banners.shown.iter();
        let text = |shown: &Shown| (shown.banner.title.clone(), shown.banner.place.clone());
        shown.map(text).collect()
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
            let now = self.inbox_now(cx);
            let until = now.saturating_add(WAITS_MS);
            self.shell.inbox.banners.tapped = Some((key, epoch, until));
            self.open_tapped_banner(now, cx);
        }
        true
    }

    /// Opens the agent of a tapped notification once its host is listed
    /// again; the tap itself dials nothing.
    pub(super) fn open_tapped_banner(&mut self, now: u64, cx: &mut Context<Self>) {
        let tapped = &mut self.shell.inbox.banners.tapped;
        let Some((key, epoch, until)) = tapped.take() else {
            return;
        };
        let list = (key.host.clone(), key.herdr);
        if self.shell.inbox.live.contains_key(&list) || now >= until {
            self.open_from_banner(&key, &epoch, cx);
        } else {
            self.shell.inbox.banners.tapped = Some((key, epoch, until));
        }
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
        let news = &self.shell.inbox.banners.shown;
        let more = news.len().saturating_sub(MOST);
        let shown = news.iter().take(MOST).enumerate();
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
                let style = self.toast_style(Some(shown.topic.kind()));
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
                    .bg(rgb(style.fill))
                    .border_1()
                    .border_color(rgb(style.edge))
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
            .chain((more > 0).then(|| {
                div()
                    .debug_selector(|| "inbox-banner-more".into())
                    .px(px(metric::INSET))
                    .py(px(metric::SMALL_INSET))
                    .rounded(radius::of(radius::POPOVER))
                    .bg(rgb(color::RAISED))
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::TEXT))
                    .child(format!("and {more} more in the Inbox"))
                    .into_any_element()
            }))
            .collect()
    }
}
