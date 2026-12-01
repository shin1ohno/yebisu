//! Opt-in configuration for the physical history collector.
use crate::{Error, Result};
use serde_json::Value;
use std::path::Path;

const MAX_MANIFEST_BYTES: usize = 8192;
const MAX_TEXT_BYTES: usize = 1024;

pub(crate) fn restore_allowed(history_qa: bool) -> bool {
    !history_qa
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
pub(crate) fn start_requested<T>(
    raw: Option<&std::ffi::OsStr>,
    start: impl FnOnce(Manifest) -> Result<T>,
) -> Result<Option<T>> {
    raw.map(|raw| {
        raw.to_str()
            .ok_or(Error::HistoryConfig("invalid manifest encoding"))
            .and_then(Manifest::parse)
            .and_then(start)
    })
    .transpose()
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
pub(crate) fn seed_selected_session(
    state: &mut crate::shell::herdr2_frame::Herdr2State,
    manifest: Option<&Manifest>,
) {
    if let Some(manifest) = manifest {
        state.confirm_session(&manifest.host, &manifest.core_session);
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct LayoutSizes {
    pub(crate) cell_bytes: usize,
    pub(crate) row_bytes: usize,
    pub(crate) pointer_bits: u32,
    pub(crate) architecture: &'static str,
}

pub(crate) fn layout_sizes() -> LayoutSizes {
    use alacritty_terminal::{grid::Row, term::cell::Cell};
    LayoutSizes {
        cell_bytes: size_of::<Cell>(),
        row_bytes: size_of::<Row<Cell>>(),
        pointer_bits: usize::BITS,
        architecture: std::env::consts::ARCH,
    }
}

#[cfg(all(target_os = "ios", not(target_abi = "sim")))]
pub(crate) fn runtime_identity() -> Result<Value> {
    use objc2_foundation::{NSBundle, NSString};
    let bundle = NSBundle::mainBundle();
    let field = |key: &str| -> Result<String> {
        let value = bundle
            .objectForInfoDictionaryKey(&NSString::from_str(key))
            .ok_or(Error::HistoryConfig("missing signed bundle identity"))?;
        value
            .downcast_ref::<NSString>()
            .map(ToString::to_string)
            .ok_or(Error::HistoryConfig("invalid signed bundle identity"))
    };
    let bundle_id = bundle
        .bundleIdentifier()
        .map(|value| value.to_string())
        .ok_or(Error::HistoryConfig("missing bundle identifier"))?;
    let app_sha = field("YebisuHistoryGitSHA")?;
    let fork_revision = field("YebisuHistoryForkRevision")?;
    let target = field("YebisuHistoryBuildTarget")?;
    if bundle_id != "com.shin1ohno.yebisu"
        || target != "aarch64-apple-ios"
        || [&app_sha, &fork_revision]
            .iter()
            .any(|sha| sha.len() != 40 || !sha.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        return Err(Error::HistoryConfig("signed bundle identity mismatch"));
    }
    Ok(serde_json::json!({
        "bundle_id": bundle_id, "app_sha": app_sha,
        "fork_revision": fork_revision, "target": target
    }))
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
#[allow(dead_code)]
pub(crate) struct HistoryQa {
    pub(crate) manifest: Manifest,
    pub(crate) observation: crate::observation::Observation,
    pub(crate) launch_id: String,
}

#[cfg(all(target_os = "ios", not(target_abi = "sim")))]
static ACTIVE: std::sync::OnceLock<std::sync::Arc<HistoryQa>> = std::sync::OnceLock::new();

#[cfg(all(target_os = "ios", not(target_abi = "sim")))]
pub(crate) fn active() -> Option<&'static std::sync::Arc<HistoryQa>> {
    ACTIVE.get()
}

#[cfg(test)]
thread_local! {
    static TEST_ACTIVE: std::cell::RefCell<Option<std::sync::Arc<HistoryQa>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn set_test_active(value: Option<std::sync::Arc<HistoryQa>>) {
    TEST_ACTIVE.with(|active| *active.borrow_mut() = value);
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
pub(crate) fn current() -> Option<std::sync::Arc<HistoryQa>> {
    #[cfg(test)]
    {
        TEST_ACTIVE.with(|active| active.borrow().clone())
    }
    #[cfg(all(not(test), target_os = "ios", not(target_abi = "sim")))]
    {
        active().cloned()
    }
}

#[cfg(all(target_os = "ios", not(target_abi = "sim")))]
impl HistoryQa {
    pub(crate) fn start(manifest: Manifest) -> Result<std::sync::Arc<Self>> {
        let identity = runtime_identity()?;
        let size = layout_sizes();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| Error::HistoryConfig("system clock is before Unix epoch"))?;
        let launch_id = format!("{}-{}", std::process::id(), now.as_nanos());
        let observation = crate::observation::Observation::history(&manifest.run_id, &launch_id)?;
        let started = observation.try_record(serde_json::json!({
            "kind": "run-start", "run_id": manifest.run_id, "launch_id": launch_id,
            "pid": std::process::id(), "host": manifest.host,
            "core_session": manifest.core_session, "identity": identity,
            "case": manifest.case, "case_id": manifest.case_id, "panes": manifest.panes, "columns": manifest.columns,
            "planned_emitted_rows": manifest.emitted_rows, "fixture_timeout": manifest.fixture_timeout,
            "cell_bytes": size.cell_bytes, "row_bytes": size.row_bytes,
            "pointer_bits": size.pointer_bits, "architecture": size.architecture,
            "monotonic_time": 0, "sequence": 1, "history_attached": false,
        }));
        if !started {
            return Err(Error::HistoryConfig("run-start was not queued"));
        }
        let qa = std::sync::Arc::new(Self {
            manifest,
            observation,
            launch_id,
        });
        ACTIVE
            .set(qa.clone())
            .map_err(|_| Error::HistoryConfig("history QA was already started"))?;
        Ok(qa)
    }
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
pub(crate) fn record_connect_request(
    qa: Option<&HistoryQa>,
    host: &str,
    session: &str,
) -> Result<()> {
    if let Some(qa) = qa {
        qa.record(
            serde_json::json!({"kind":"qa-connect-request", "host":host, "core_session":session}),
        )?;
    }
    Ok(())
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
impl HistoryQa {
    pub(crate) fn record(&self, value: Value) -> Result<()> {
        if !value.is_object() {
            return Err(Error::HistoryObservation("history event is not an object"));
        }
        if !self.observation.try_record(value) {
            return Err(Error::HistoryObservation("history event was not queued"));
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Manifest {
    pub(crate) run_id: String,
    pub(crate) host: String,
    pub(crate) core_session: String,
    pub(crate) fixture_script: String,
    pub(crate) case: String,
    pub(crate) case_id: String,
    pub(crate) panes: u8,
    pub(crate) columns: u16,
    pub(crate) emitted_rows: u32,
    pub(crate) fixture_timeout: u32,
}

fn field<'a>(value: &'a Value, name: &str) -> Result<&'a str> {
    let text = value
        .get(name)
        .and_then(Value::as_str)
        .ok_or(Error::HistoryConfig("missing text field"))?;
    if text.is_empty() || text.len() > MAX_TEXT_BYTES || text.chars().any(char::is_control) {
        return Err(Error::HistoryConfig("invalid text field"));
    }
    Ok(text)
}

impl Manifest {
    pub(crate) fn parse(raw: &str) -> Result<Self> {
        if raw.len() > MAX_MANIFEST_BYTES {
            return Err(Error::HistoryConfig("manifest is too large"));
        }
        let value: Value =
            serde_json::from_str(raw).map_err(|_| Error::HistoryConfig("manifest is not JSON"))?;
        let run_id = field(&value, "run_id")?;
        if run_id.len() > 64
            || !run_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err(Error::HistoryConfig("invalid run identifier"));
        }
        let fixture_script = field(&value, "fixture_script")?;
        let case_id = match value.get("case_id") {
            Some(_) => field(&value, "case_id")?,
            None => run_id,
        };
        if case_id.len() > 64
            || !case_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err(Error::HistoryConfig("invalid case identifier"));
        }
        let path = Path::new(fixture_script);
        if !path.is_absolute()
            || path
                .components()
                .any(|part| matches!(part, std::path::Component::ParentDir))
        {
            return Err(Error::HistoryConfig("fixture path is not absolute"));
        }
        let panes = value
            .get("panes")
            .and_then(Value::as_u64)
            .filter(|value| [1, 2, 4].contains(value))
            .ok_or(Error::HistoryConfig("invalid pane count"))? as u8;
        let columns = value
            .get("columns")
            .and_then(Value::as_u64)
            .filter(|value| (1..=200).contains(value))
            .ok_or(Error::HistoryConfig("invalid columns"))? as u16;
        let emitted_rows = value
            .get("emitted_rows")
            .and_then(Value::as_u64)
            .filter(|value| (1..=60_000).contains(value))
            .ok_or(Error::HistoryConfig("invalid emitted rows"))? as u32;
        let fixture_timeout = value
            .get("fixture_timeout")
            .and_then(Value::as_u64)
            .filter(|value| (661..=14_400).contains(value))
            .ok_or(Error::HistoryConfig("invalid fixture timeout"))?
            as u32;
        let case = field(&value, "case")?;
        if !matches!(
            (case, panes, columns, emitted_rows),
            ("primary", 4, 200, 60_000)
        ) && !(case == "matrix" && [120, 200].contains(&columns) && (panes, columns) != (4, 200))
        {
            return Err(Error::HistoryConfig("invalid history case layout"));
        }
        Ok(Self {
            run_id: run_id.to_owned(),
            host: field(&value, "host")?.to_owned(),
            core_session: field(&value, "core_session")?.to_owned(),
            fixture_script: fixture_script.to_owned(),
            case: case.to_owned(),
            case_id: case_id.to_owned(),
            panes,
            columns,
            emitted_rows,
            fixture_timeout,
        })
    }
}

/// The owner has five minutes to reconnect the same post-gate fixture.
#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
pub(crate) const RECONNECT_LIMIT: std::time::Duration = std::time::Duration::from_secs(300);

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReconnectIdentity {
    pub(crate) run_id: String,
    pub(crate) host: String,
    pub(crate) core_id: String,
    pub(crate) terminals: Vec<String>,
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
#[derive(Default)]
pub(crate) struct ReconnectPermit {
    identity: Option<ReconnectIdentity>,
    deadline: Option<std::time::Instant>,
    claimed: bool,
    invalid: bool,
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
impl ReconnectPermit {
    pub(crate) fn ready(&mut self, identity: ReconnectIdentity) -> Result<()> {
        let unique = identity
            .terminals
            .iter()
            .collect::<std::collections::HashSet<_>>();
        if self.identity.is_some()
            || self.invalid
            || identity.run_id.is_empty()
            || identity.host.is_empty()
            || identity.core_id.is_empty()
            || identity.terminals.is_empty()
            || identity.terminals.iter().any(String::is_empty)
            || unique.len() != identity.terminals.len()
        {
            return Err(Error::HistoryObservation(
                "invalid reconnect fixture identity",
            ));
        }
        self.identity = Some(identity);
        Ok(())
    }

    pub(crate) fn arm(&mut self, now: std::time::Instant) -> Result<()> {
        if self.invalid || self.claimed || self.identity.is_none() || self.deadline.is_some() {
            return Err(Error::HistoryObservation("reconnect is not available"));
        }
        self.deadline = Some(now + RECONNECT_LIMIT);
        Ok(())
    }

    pub(crate) fn claim(
        &mut self,
        identity: &ReconnectIdentity,
        now: std::time::Instant,
    ) -> Result<()> {
        if self.invalid
            || self.claimed
            || self.deadline.is_none_or(|deadline| now > deadline)
            || self.identity.as_ref() != Some(identity)
        {
            self.invalid = true;
            return Err(Error::HistoryObservation(
                "reconnect identity or deadline mismatch",
            ));
        }
        self.claimed = true;
        Ok(())
    }

    pub(crate) fn invalidate(&mut self) {
        self.invalid = true;
    }
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
struct ReconnectSlot {
    permit: ReconnectPermit,
    payload: Option<Box<dyn std::any::Any + Send>>,
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
fn reconnect_slots() -> &'static std::sync::Mutex<std::collections::HashMap<String, ReconnectSlot>>
{
    static SLOTS: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, ReconnectSlot>>,
    > = std::sync::OnceLock::new();
    SLOTS.get_or_init(Default::default)
}

/// Retain only a fixture whose 20 app-side returns have finished.
#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
pub(crate) fn retain_reconnect(
    launch_id: &str,
    identity: ReconnectIdentity,
    payload: Box<dyn std::any::Any + Send>,
) -> Result<()> {
    let mut slots = reconnect_slots()
        .lock()
        .map_err(|_| Error::HistoryObservation("reconnect state unavailable"))?;
    if launch_id.is_empty() || slots.contains_key(launch_id) {
        return Err(Error::HistoryObservation("reconnect run already used"));
    }
    let mut permit = ReconnectPermit::default();
    permit.ready(identity.clone())?;
    slots.insert(
        launch_id.to_owned(),
        ReconnectSlot {
            permit,
            payload: Some(payload),
        },
    );
    Ok(())
}

/// The UI may arm exactly one deliberate post-gate detach.
#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
pub(crate) fn arm_reconnect(launch_id: &str) -> Result<bool> {
    let mut slots = reconnect_slots()
        .lock()
        .map_err(|_| Error::HistoryObservation("reconnect state unavailable"))?;
    let Some(slot) = slots.get_mut(launch_id) else {
        return Ok(false);
    };
    slot.permit.arm(std::time::Instant::now())?;
    let launch_id = launch_id.to_owned();
    std::thread::spawn(move || {
        std::thread::sleep(RECONNECT_LIMIT);
        expire_reconnect(&launch_id, std::time::Instant::now());
    });
    Ok(true)
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
fn expire_reconnect(launch_id: &str, now: std::time::Instant) {
    if let Ok(mut slots) = reconnect_slots().lock()
        && let Some(slot) = slots.get_mut(launch_id)
        && !slot.permit.claimed
        && slot.permit.deadline.is_some_and(|deadline| now >= deadline)
    {
        slot.permit.invalidate();
        let payload = slot.payload.take();
        drop(slots);
        drop(payload);
    }
}

#[cfg(test)]
pub(crate) fn expire_reconnect_for_test(launch_id: &str, now: std::time::Instant) {
    expire_reconnect(launch_id, now);
}

/// An existing but unarmed, expired or mismatched run must never spawn a substitute.
#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
pub(crate) fn take_reconnect(
    launch_id: &str,
    identity: &ReconnectIdentity,
) -> Result<Option<Box<dyn std::any::Any + Send>>> {
    let mut slots = reconnect_slots()
        .lock()
        .map_err(|_| Error::HistoryObservation("reconnect state unavailable"))?;
    let Some(slot) = slots.get_mut(launch_id) else {
        return Ok(None);
    };
    if let Err(error) = slot.permit.claim(identity, std::time::Instant::now()) {
        let payload = slot.payload.take();
        drop(slots);
        drop(payload);
        return Err(error);
    }
    slot.payload
        .take()
        .map(Some)
        .ok_or(Error::HistoryObservation("retained fixture is missing"))
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
pub(crate) fn reconnect_identity(launch_id: &str) -> Result<Option<ReconnectIdentity>> {
    let slots = reconnect_slots()
        .lock()
        .map_err(|_| Error::HistoryObservation("reconnect state unavailable"))?;
    if let Some(slot) = slots.get(launch_id) {
        if slot.permit.invalid {
            return Err(Error::HistoryObservation("reconnect run was invalidated"));
        }
        return Ok(slot.permit.identity.clone());
    }
    Ok(None)
}

/// Do not block the UI thread while terminating an owned fixture.
#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
pub(crate) fn invalidate_reconnect(launch_id: &str) {
    let mut slots = match reconnect_slots().lock() {
        Ok(slots) => slots,
        Err(error) => {
            tracing::error!("recovering poisoned history reconnect state during invalidation");
            error.into_inner()
        }
    };
    let slot = slots
        .entry(launch_id.to_owned())
        .or_insert_with(|| ReconnectSlot {
            permit: ReconnectPermit::default(),
            payload: None,
        });
    slot.permit.invalidate();
    let payload = slot.payload.take();
    drop(slots);
    if payload.is_some() {
        std::thread::spawn(move || drop(payload));
    }
}

#[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
pub(crate) fn invalidate_unarmed_reconnect(launch_id: &str) {
    let mut slots = match reconnect_slots().lock() {
        Ok(slots) => slots,
        Err(error) => {
            tracing::error!("recovering poisoned history reconnect state during worker exit");
            error.into_inner()
        }
    };
    if let Some(slot) = slots.get_mut(launch_id)
        && slot.permit.deadline.is_none()
        && !slot.permit.claimed
    {
        slot.permit.invalidate();
        let payload = slot.payload.take();
        drop(slots);
        if payload.is_some() {
            std::thread::spawn(move || drop(payload));
        }
    }
}

#[cfg(test)]
#[path = "history_device_tests.rs"]
mod tests;
