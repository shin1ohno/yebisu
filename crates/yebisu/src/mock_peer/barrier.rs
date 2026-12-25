//! The barrier a client sends behind a command (`board::Navigation::begin`).
//! Herdr answers it once the command is done and names the projection that
//! shows the result. It asks for nothing by itself: the peer keeps it out of
//! the receipts its tests and checks count, and no gate holds it.
use super::tick_surface;
use sheprd_client::protocol::{
    ClientMessage, ClientShellSnapshot, ServerMessage, endpoint::ENDPOINT_SNAPSHOT_KIND,
};

/// The id of a barrier's request; `None` for any other message.
pub(super) fn request(message: &ClientMessage) -> Option<String> {
    let ClientMessage::ClientShellEndpointRequest { request, .. } = message else {
        return None;
    };
    let request: serde_json::Value = serde_json::from_str(request).ok()?;
    (request["method"] == "client_shell.surface.set")
        .then(|| request["id"].as_str())?
        .map(str::to_owned)
}

/// What Herdr sends for it: an activation is a new projection.
pub(super) fn answer(
    id: String,
    snapshot: &mut ClientShellSnapshot,
    serial: &mut u64,
    size: Option<(u16, u16)>,
) -> Result<[ServerMessage; 3], serde_json::Error> {
    snapshot.revision += 1;
    let response = serde_json::json!({"id": id, "result": {
        "type": "client_shell_surface_set",
        "active": true,
        "projection_revision": snapshot.revision,
    }});
    Ok([
        ServerMessage::ClientShellEndpointResponseChunk {
            boot_id: snapshot.boot_id.clone(),
            request_id: id,
            final_chunk: true,
            data: serde_json::to_vec(&response)?,
        },
        ServerMessage::EndpointControl {
            kind: ENDPOINT_SNAPSHOT_KIND.into(),
            data: serde_json::to_string(snapshot)?,
        },
        ServerMessage::PaneSurface(tick_surface(snapshot, serial, size)),
    ])
}
