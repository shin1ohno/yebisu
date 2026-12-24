//! Terminals in the open app: looking needs a session, typing also needs a
//! fresh proof that a person is there.

use super::{
    app::App,
    questions::Poll,
    reply::{MAX_JSON, Refusal, Reply, json},
};
use crate::{
    auth::Session,
    origin::{Input, Screen},
};
use axum::{
    body::Body,
    extract::{Path, Query, State},
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use yebisu_bell_core::id::{HostId, RequestId};

const MAX_SCREEN: usize = 512 * 1024;
const MAX_KEYS: usize = 64;
const MAX_KEY: usize = 32;
const MAX_TEXT: usize = 16 * 1024;

/// Which host's agent is meant; needed only when two hosts share a name.
#[derive(Deserialize)]
pub(super) struct Where {
    host: Option<HostId>,
}

#[derive(Serialize)]
struct ScreenReply {
    v: u8,
    #[serde(flatten)]
    screen: Screen,
    now_ms: u64,
}

/// `GET /v1/agents/{agent}/screen?since=REV&wait=SECONDS`
pub(super) async fn screen(
    State(app): State<Arc<App>>,
    Path(agent): Path<String>,
    Query(poll): Query<Poll>,
    Query(place): Query<Where>,
    session: Session,
) -> Reply {
    let work = async {
        let screen = app
            .hub
            .screen(&agent, place.host, poll.since(), poll.wait())
            .await?;
        let reply = ScreenReply {
            v: 1,
            screen,
            now_ms: app.clock.wall_ms(),
        };
        json(&reply, MAX_SCREEN)
    };
    app.guarded(&session, work).await
}

/// Either keys or text. `request` makes a repeated request harmless.
#[derive(Deserialize)]
struct Typed {
    #[serde(default)]
    keys: Option<Vec<String>>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    request: Option<RequestId>,
}

impl Typed {
    /// Control characters never travel as text: one of them could end a paste
    /// early and turn the rest into commands. Keys are named instead.
    fn input(self) -> Result<Input, Refusal> {
        match (self.keys, self.text) {
            (Some(keys), None) => {
                let named = |key: &String| {
                    (1..=MAX_KEY).contains(&key.len()) && !key.chars().any(char::is_control)
                };
                let fine = (1..=MAX_KEYS).contains(&keys.len()) && keys.iter().all(named);
                fine.then_some(Input::Keys(keys))
            }
            (None, Some(text)) => {
                let plain =
                    |character: char| !character.is_control() || matches!(character, '\n' | '\t');
                let fine = (1..=MAX_TEXT).contains(&text.len()) && text.chars().all(plain);
                fine.then_some(Input::Text(text))
            }
            _ => None,
        }
        .ok_or(Refusal::MALFORMED)
    }
}

#[derive(Serialize)]
struct Done {
    v: u8,
    now_ms: u64,
}

/// `POST /v1/agents/{agent}/input` with `{"keys":["ctrl+c"]}` or `{"text":"..."}`,
/// and `"request":"32 hex"` with either.
pub(super) async fn input(
    State(app): State<Arc<App>>,
    Path(agent): Path<String>,
    Query(place): Query<Where>,
    session: Session,
    body: Body,
) -> Reply {
    let work = async {
        if !app.auth.is_elevated(&session) {
            return Err(Refusal::NEEDS_PRESENCE);
        }
        let typed: Typed = app.json(body).await?;
        let request = typed.request;
        let input = typed.input()?;
        // Keys that certainly reach nobody do not use the request up.
        let terminal = app.hub.terminal(&agent, place.host)?;
        // Noted before it is typed: typing twice is worse than not at all.
        if request.is_some_and(|request| !app.auth.first_input(&session, request)) {
            return Err(Refusal::REPEATED);
        }
        terminal.input(input).await?;
        let reply = Done {
            v: 1,
            now_ms: app.clock.wall_ms(),
        };
        json(&reply, MAX_JSON)
    };
    app.guarded(&session, work).await
}
