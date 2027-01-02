//! Sounds of the host and the badge of its app. This view only finds out what they
//! are; whether anything is heard or seen is for the app, the person's settings
//! and iPadOS (`notification_view/remote.rs`).
use super::{
    RemoteSurface, SurfaceEvent, sent,
    viewer::{Part, Reading, is_place},
};
use crate::notifications::{Sound, sound::Source};
use gpui::Context;
use yebisu_scene_client::Uplink;
use yebisu_scene_wire::ClientControl;

/// A sound of the host's files is read no further: fifteen seconds of music.
const MAX_SOUND: u64 = 3 << 20;
/// What an icon has room for.
const MAX_BADGE: u32 = 9_999;

#[derive(Default)]
pub(super) struct Noise {
    /// A sound that is on its way, and its name.
    coming: Option<Coming>,
    /// The name of the last one that was played.
    last: String,
    badge: u32,
    /// The connection whose badge this is.
    badge_of: u64,
}

struct Coming {
    name: String,
    id: u32,
    reading: Reading,
    from: Uplink,
}

/// The number on the app's icon. It shows nothing else, so any other word is 1.
fn badge_count(text: &str) -> u32 {
    let text = text.trim();
    let digits = text.strip_suffix('+').unwrap_or(text);
    if digits.is_empty() {
        return u32::from(!text.is_empty());
    }
    if digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return digits
            .parse()
            .map_or(MAX_BADGE, |count: u32| count.min(MAX_BADGE));
    }
    1
}

impl RemoteSurface {
    pub(super) fn hear_sound(&mut self, name: String, from: Uplink, cx: &mut Context<Self>) {
        self.noise.coming = None;
        let known = match name.as_str() {
            "done" => Some(Sound::Done),
            "blocked" => Some(Sound::Request),
            _ => None,
        };
        if let Some(sound) = known {
            self.play(name, Source::BuiltIn(sound), cx);
        } else if is_place(&name) {
            let mut reading = Reading::new(name.clone());
            reading.want_all();
            self.noise.coming = Some(Coming {
                name,
                id: self.viewer.first_id(),
                reading,
                from,
            });
            self.read_sound(cx);
        }
    }

    fn play(&mut self, name: String, source: Source, cx: &mut Context<Self>) {
        self.noise.last = name;
        cx.emit(SurfaceEvent::Sound(source));
    }

    fn read_sound(&mut self, cx: &mut Context<Self>) {
        let Some(coming) = &mut self.noise.coming else {
            return;
        };
        let is_large = coming
            .reading
            .total()
            .is_some_and(|total| total > MAX_SOUND);
        let is_lost = coming.reading.trouble().is_some() || is_large;
        if !is_lost && !coming.reading.is_done() {
            coming.id = coming.id.wrapping_add(1);
            if let Some(question) = coming.reading.next(coming.id) {
                sent(coming.from.send(question));
            }
            return;
        }
        let source = if is_lost {
            // Something was to be heard.
            Source::BuiltIn(Sound::Done)
        } else {
            Source::File(coming.reading.bytes().into())
        };
        if let Some(coming) = self.noise.coming.take() {
            self.play(coming.name, source, cx);
        }
    }

    /// A part of a sound. False if it is not for one.
    pub(super) fn hear_sound_part(
        &mut self,
        id: u32,
        part: &Part<'_>,
        cx: &mut Context<Self>,
    ) -> bool {
        let coming = self.noise.coming.as_mut();
        let Some(coming) = coming.filter(|coming| coming.reading.is_asked(id)) else {
            return false;
        };
        coming.reading.put(part);
        self.read_sound(cx);
        true
    }

    pub(super) fn end_sound(&mut self, name: &str, cx: &mut Context<Self>) {
        self.noise.coming.take_if(|coming| coming.name == name);
        if self.noise.last == name {
            cx.emit(SurfaceEvent::SoundEnd);
        }
    }

    pub(super) fn hear_badge(&mut self, text: &str, from: &Uplink, cx: &mut Context<Self>) {
        self.noise.badge_of = from.connection();
        self.set_badge(badge_count(text), cx);
    }

    fn set_badge(&mut self, count: u32, cx: &mut Context<Self>) {
        if self.noise.badge != count {
            self.noise.badge = count;
            cx.emit(SurfaceEvent::Badge(count));
        }
    }

    /// A new link begins without a badge. The host says the one that stands before
    /// its first picture.
    pub(super) fn follow_badge(&mut self, cx: &mut Context<Self>) {
        let is_live = self.screen.is_live();
        if is_live && self.noise.badge_of != self.screen.connection() {
            self.noise.badge_of = self.screen.connection();
            self.set_badge(0, cx);
        }
    }

    /// The person opened a notification of the host.
    pub(crate) fn notification_opened(&self, tag: String) {
        let uplink = self
            .link
            .as_ref()
            .and_then(yebisu_scene_client::Link::uplink);
        if let Some(uplink) = uplink {
            sent(uplink.send(ClientControl::NotifyOpen { tag }));
        }
    }
}

#[cfg(test)]
#[path = "noise_tests.rs"]
mod tests;
