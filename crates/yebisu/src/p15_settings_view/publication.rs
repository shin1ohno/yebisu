//! A completed snapshot may be projected only while every captured identity is current.
use super::{editor::Coordinator, worker::Identity as EditorIdentity};
use crate::host_settings::{
    Identity, State,
    authority::{ViewStamp, owner},
    service::Status,
};

pub(crate) struct Fence {
    editor: EditorIdentity,
    stamp: ViewStamp,
    request: Identity,
}

fn request(status: &Status) -> Option<&Identity> {
    if status.unavailable.is_some() {
        return None;
    }
    if status.loading() {
        return match &status.state {
            State::Loading(identity) => Some(identity),
            _ => None,
        };
    }
    match &status.state {
        State::Finished(snapshot) => Some(&snapshot.identity),
        State::Disconnected | State::Loading(_) => None,
    }
}

impl Fence {
    #[cfg(any(
        all(target_os = "ios", any(target_abi = "sim", feature = "device-check")),
        test
    ))]
    pub(super) fn request_id(&self) -> u64 {
        self.request.request_id
    }
    pub(super) fn capture(
        editor: EditorIdentity,
        coordinator: &Coordinator,
        generation: u64,
        status: &Status,
    ) -> Option<Self> {
        if !coordinator.is_current_approved(&editor) {
            return None;
        }
        let draft = coordinator.draft.as_ref()?;
        let stamp = owner().view_stamp()?;
        let identity = request(status)?.clone();
        if stamp.bound_generation != Some(generation)
            || identity.connection_generation != generation
            || identity.host.as_str() != editor.target
            || identity.path.as_str() != draft.path
            || stamp.selection.as_ref().is_none_or(|selection| {
                selection.host != editor.target
                    || selection.path.as_deref() != Some(draft.path.as_str())
                    || !selection.reader_approved
            })
        {
            return None;
        }
        Some(Self {
            editor,
            stamp,
            request: identity,
        })
    }

    pub(super) fn project(
        &self,
        coordinator: &Coordinator,
        connected: bool,
        target: &str,
        generation: u64,
        status: &Status,
        path: Option<&str>,
    ) -> Option<crate::host_settings::display::Display> {
        self.current(coordinator, connected, target, generation, status)
            .then(|| crate::host_settings::display::display(true, target, generation, status, path))
    }

    pub(super) fn current(
        &self,
        coordinator: &Coordinator,
        connected: bool,
        target: &str,
        generation: u64,
        status: &Status,
    ) -> bool {
        connected
            && target == self.editor.target
            && generation == self.request.connection_generation
            && coordinator.is_current_approved(&self.editor)
            && owner().view_stamp().as_ref() == Some(&self.stamp)
            && request(status) == Some(&self.request)
    }
}

pub(super) struct Projection<'a> {
    pub fence: Option<&'a Fence>,
    pub coordinator: &'a Coordinator,
    pub active: bool,
    pub connected: bool,
    pub target: &'a str,
    pub generation: u64,
    pub status: &'a Status,
    pub path: Option<&'a str>,
    pub preview: &'a str,
}

pub(super) fn projected_display(input: Projection<'_>) -> crate::host_settings::display::Display {
    if input.active
        && let Some(shown) = input.fence.and_then(|fence| {
            fence.project(
                input.coordinator,
                input.connected,
                input.target,
                input.generation,
                input.status,
                input.path,
            )
        })
    {
        return shown;
    }
    crate::host_settings::display::Display {
        path: input.path.map_or_else(
            || super::PATH_LINE.to_owned(),
            |value| format!("File: {value}"),
        ),
        status: input.preview.to_owned(),
        detail: None,
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "publication_tests.rs"]
mod tests;
