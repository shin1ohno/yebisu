use super::{Corner, Policy, Route};
use crate::{Error, Result};

/// The longest delay a file may name, in seconds.
const MAX_DELAY: u64 = 600;

#[derive(Default)]
pub(crate) struct Edits {
    route: bool,
    sound: bool,
    volume: bool,
    muted: bool,
    quiet: bool,
    finished: bool,
    blocked_delay: bool,
    corner: bool,
    badge: bool,
    commands: bool,
}
impl Edits {
    pub fn track(&mut self, old: &Policy, new: &Policy) {
        self.route |= old.route != new.route;
        self.sound |= old.sound != new.sound;
        self.volume |= old.volume != new.volume;
        self.muted |= old.muted != new.muted;
        self.quiet |= old.quiet != new.quiet;
        self.finished |= old.finished != new.finished;
        self.blocked_delay |= old.blocked_delay != new.blocked_delay;
        self.corner |= old.corner != new.corner;
        self.badge |= old.badge != new.badge;
        self.commands |= old.commands != new.commands;
    }
    pub fn merge(&self, draft: &mut Policy, loaded: Policy) {
        if !self.route {
            draft.route = loaded.route;
        }
        if !self.sound {
            draft.sound = loaded.sound;
        }
        if !self.volume {
            draft.volume = loaded.volume;
        }
        if !self.muted {
            draft.muted = loaded.muted;
        }
        if !self.quiet {
            draft.quiet = loaded.quiet;
        }
        if !self.finished {
            draft.finished = loaded.finished;
        }
        if !self.blocked_delay {
            draft.blocked_delay = loaded.blocked_delay;
        }
        if !self.corner {
            draft.corner = loaded.corner;
        }
        if !self.badge {
            draft.badge = loaded.badge;
        }
        if !self.commands {
            draft.commands = loaded.commands;
        }
    }
}
impl Policy {
    pub fn encode(&self) -> serde_json::Value {
        let mut value = serde_json::json!({"route": match self.route { Route::Off => "off", Route::Toast => "toast", Route::System => "system" }, "sound":self.sound,"volume":self.volume,"muted":self.muted,"quiet":self.quiet});
        // Later choices are written only when they are not the default, so a
        // file of an older build stays as it is.
        if !self.finished {
            value["finished"] = false.into();
        }
        if self.blocked_delay != 0 {
            value["blocked_delay"] = self.blocked_delay.into();
        }
        if self.corner != Corner::default() {
            value["corner"] = self.corner.key().into();
        }
        if self.badge {
            value["badge"] = true.into();
        }
        if self.commands {
            value["commands"] = true.into();
        }
        value
    }
    pub fn decode(value: Option<&serde_json::Value>) -> Result<Self> {
        let Some(value) = value else {
            return Ok(Self::default());
        };
        let invalid = || Error::Settings("invalid notification preferences".into());
        let route = match value["route"].as_str() {
            Some("off") => Route::Off,
            Some("toast") => Route::Toast,
            Some("system") => Route::System,
            _ => return Err(invalid()),
        };
        let sound = value["sound"].as_bool().ok_or_else(invalid)?;
        let muted = value["muted"].as_bool().ok_or_else(invalid)?;
        let volume = value["volume"]
            .as_u64()
            .filter(|v| *v <= 100)
            .ok_or_else(invalid)? as u8;
        let quiet = match value.get("quiet") {
            Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::Array(pair)) if pair.len() == 2 => {
                let start = pair[0].as_u64().filter(|v| *v < 1440).ok_or_else(invalid)? as u16;
                let end = pair[1].as_u64().filter(|v| *v < 1440).ok_or_else(invalid)? as u16;
                Some((start, end))
            }
            _ => return Err(invalid()),
        };
        let flag = |key: &str, default: bool| match value.get(key) {
            None => Ok(default),
            Some(value) => value.as_bool().ok_or_else(invalid),
        };
        let finished = flag("finished", true)?;
        let badge = flag("badge", false)?;
        let commands = flag("commands", false)?;
        let blocked_delay = match value.get("blocked_delay") {
            None => 0,
            Some(value) => value
                .as_u64()
                .filter(|v| *v <= MAX_DELAY)
                .ok_or_else(invalid)? as u16,
        };
        let corner = match value.get("corner") {
            None => Corner::default(),
            Some(value) => value
                .as_str()
                .and_then(Corner::from_key)
                .ok_or_else(invalid)?,
        };
        Ok(Self {
            route,
            sound,
            volume,
            muted,
            quiet,
            finished,
            blocked_delay,
            corner,
            badge,
            commands,
        })
    }
}
