//! The compose sheet: the page's field on one side, the demo herd on the other.
use crate::{Play, play::LINK};
use serde_json::Value;
use std::collections::BTreeMap;
use yebisu_parity::compose::{
    AttachmentId, Composer, Desk, DictationId, DraftKey, Effect, Msg, Reader, Report, Step, Target,
};
use yebisu_parity::demo::AgentState;

/// The open sheet, the drafts, and the message on its way.
#[derive(Default)]
pub(crate) struct Sheet {
    desk: Desk,
    pub(crate) open: Option<Composer>,
    dictation: Option<DictationId>,
    /// The size in bytes of each photo.
    photos: BTreeMap<u64, (String, usize)>,
    on_the_way: Option<(String, Vec<AttachmentId>, yebisu_parity::compose::SendId)>,
}

/// The one change between two texts, as a UTF-16 range and its new text.
fn change(old: &str, new: &str) -> Option<(std::ops::Range<usize>, String)> {
    if old == new {
        return None;
    }
    let (a, b): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (rest_a, rest_b) = (&a[head..], &b[head..]);
    let tail = rest_a.iter().rev().zip(rest_b.iter().rev());
    let tail = tail.take_while(|(x, y)| x == y).count();
    let units = |chars: &[char]| chars.iter().map(|c| c.len_utf16()).sum::<usize>();
    let start = units(&a[..head]);
    let end = start + units(&rest_a[..rest_a.len() - tail]);
    Some((start..end, rest_b[..rest_b.len() - tail].iter().collect()))
}

impl Play {
    fn target(&self) -> Target {
        Target {
            generation: 1,
            boot: LINK.into(),
            target: self.pane.clone(),
        }
    }

    fn update(&mut self, msg: Msg) {
        let Some(mut sheet) = self.compose.open.take() else {
            return;
        };
        let mut open = true;
        for effect in sheet.update(msg) {
            match effect {
                Effect::StartDictation(id) => self.compose.dictation = Some(id),
                Effect::StopDictation(_) | Effect::CancelDictation(_) => {
                    self.compose.dictation = None;
                }
                Effect::Send => {
                    let target = self.target();
                    let agent = self.agent(&self.pane).and_then(|r| r.status.as_ref());
                    let asks = agent.is_some_and(|s| s.state == AgentState::Blocked);
                    let reader = Reader::new(agent.map(|s| s.app.as_str()), asks);
                    let now = self.now;
                    match self.compose.desk.send_to(&mut sheet, target, reader, now) {
                        Ok(sending) => {
                            let pane = self.pane.clone();
                            self.compose.on_the_way = Some((pane, sending.photos, sending.id));
                            open = false;
                        }
                        Err(error) => self.notice = error.to_string(),
                    }
                }
                Effect::Close => {
                    if let Err(error) = self.compose.desk.keep(&sheet) {
                        self.notice = error.to_string();
                    }
                    open = false;
                }
                Effect::PresentPhotos { .. } => {}
            }
        }
        if open {
            self.compose.open = Some(sheet);
        }
    }

    pub(crate) fn compose_tap(&mut self, id: &str) {
        match id {
            "compose:open" => {
                let key = DraftKey {
                    host: LINK.into(),
                    target: self.pane.clone(),
                };
                let agent = self.agent(&self.pane).is_some();
                match self.compose.desk.open(&key, agent) {
                    Ok(sheet) => self.compose.open = Some(sheet),
                    Err(error) => self.notice = error.to_string(),
                }
            }
            "compose:close" => self.update(Msg::Close),
            "compose:discard" => self.update(Msg::Discard),
            "compose:send" => self.update(Msg::Send),
            "compose:photo" => self.update(Msg::PickPhotos),
            "compose:screenshot" => self.update(Msg::PickScreenshot),
            "compose:return" => {
                let on = self.compose.open.as_ref().map(|s| s.view().press_return);
                self.update(Msg::SetReturn(!on.unwrap_or_default()));
            }
            _ => {
                let id = id
                    .strip_prefix("attach-remove:")
                    .and_then(|id| id.parse().ok());
                if let Some(id) = id {
                    self.update(Msg::Remove(AttachmentId(id)));
                }
            }
        }
    }

    pub(crate) fn compose_event(&mut self, event: &Value) {
        let text = |name: &str| event.get(name).and_then(Value::as_str).unwrap_or_default();
        match text("e") {
            "compose_text" => {
                let old = self.compose.open.as_ref().map(|s| s.view().text.to_owned());
                if let Some((range, text)) = old.and_then(|old| change(&old, text("text"))) {
                    self.update(Msg::Insert {
                        range: Some(range),
                        text,
                    });
                }
            }
            "compose_paste" => self.update(Msg::Paste(text("text").into())),
            "attach" => {
                let id = self.compose.desk.new_photo();
                let name: String = text("name").chars().take(64).collect();
                let bytes = event.get("bytes").and_then(Value::as_u64).unwrap_or(1);
                let bytes = usize::try_from(bytes).unwrap_or(usize::MAX);
                self.update(Msg::AttachLoading(id, name.clone()));
                self.compose.photos.insert(id.0, (name, bytes));
                self.update(Msg::AttachReady {
                    id,
                    bytes,
                    width: 1206,
                    height: 2622,
                });
            }
            "dictate" => {
                if self.compose.dictation.is_none() {
                    self.update(Msg::DictateToggle);
                }
                let Some(session) = self.compose.dictation else {
                    return;
                };
                let (text, last) = (
                    text("text").to_owned(),
                    event.get("final") == Some(&Value::Bool(true)),
                );
                self.update(Msg::DictatePartial {
                    session,
                    text: text.clone(),
                    segment_end: false,
                });
                if last {
                    self.update(Msg::DictateDone { session, text });
                    self.compose.dictation = None;
                }
            }
            _ => {}
        }
    }

    /// Moves the message on its way one step on.
    pub(crate) fn compose_step(&mut self) {
        for _ in 0..8 {
            let Some((pane, photos, id)) = self.compose.on_the_way.clone() else {
                return;
            };
            let front = self.target();
            match self.compose.desk.step(self.now, Some(&front)) {
                Step::Wait => return,
                Step::Upload => {
                    let mut paths = Vec::new();
                    for photo in photos {
                        let file = self.compose.photos.get(&photo.0).cloned();
                        let (name, bytes) = file.unwrap_or_else(|| ("photo.jpg".into(), 1));
                        match self.herd.put(&pane, &name, bytes) {
                            Ok(path) => {
                                self.log(&pane, format!("[{name} → {path}]"));
                                paths.push(path);
                            }
                            Err(error) => self.notice = error.to_string(),
                        }
                    }
                    self.compose
                        .desk
                        .report(id, self.now, Report::Uploaded(paths));
                }
                Step::Paste(text) => {
                    self.send(&pane, format!("\x1b[200~{text}\x1b[201~").as_bytes());
                    self.compose.desk.report(id, self.now, Report::Pasted);
                }
                Step::Type(key) => {
                    self.send(&pane, key.as_bytes());
                    self.compose.desk.report(id, self.now, Report::Pasted);
                }
                Step::Right => {
                    self.send(&pane, b"\x1b[C");
                }
                Step::Return => {
                    self.send(&pane, b"\r");
                }
                Step::Finish(_) | Step::Cancel => self.compose.on_the_way = None,
                Step::Restore(failure) => {
                    self.notice = failure.to_string();
                    self.compose.on_the_way = None;
                }
            }
        }
    }
}
