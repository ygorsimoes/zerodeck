//! Data models parsed from the `zerodeckctl` JSON surfaces and the dashboard actions.

use serde::Deserialize;
use serde::de::{self, Deserializer};

/// A loaded resource, as rendered by the dashboard.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Load<T> {
    /// Still loading.
    #[default]
    Loading,
    /// Waiting for an explicit, authorized request before reading protected state.
    NeedsAuthorization,
    /// Loaded successfully.
    Ready(T),
    /// Failed with a human-readable detail.
    Failed(String),
}

impl<T> Load<T> {
    /// Returns the loaded value, when ready.
    #[must_use]
    pub const fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(value) => Some(value),
            Self::Loading | Self::NeedsAuthorization | Self::Failed(_) => None,
        }
    }

    /// Returns the failure detail, when failed.
    #[must_use]
    pub fn failed(&self) -> Option<&str> {
        match self {
            Self::Failed(detail) => Some(detail),
            Self::Loading | Self::NeedsAuthorization | Self::Ready(_) => None,
        }
    }

    /// Whether the resource is still loading.
    #[must_use]
    pub const fn is_loading(&self) -> bool {
        matches!(self, Self::Loading)
    }

    /// Whether the resource needs an explicit authorized request.
    #[must_use]
    pub const fn needs_authorization(&self) -> bool {
        matches!(self, Self::NeedsAuthorization)
    }
}

impl<T> From<Result<T, String>> for Load<T> {
    fn from(result: Result<T, String>) -> Self {
        match result {
            Ok(value) => Self::Ready(value),
            Err(detail) => Self::Failed(detail),
        }
    }
}

/// Release identity of a staged or authorized candidate.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct ReleaseCandidate {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub build_id: String,
    #[serde(default)]
    pub digest: String,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub size: u64,
}

/// Candidate field of the controller status document.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum CandidateState {
    /// No authorized candidate.
    #[default]
    None,
    /// The controller could not determine the candidate (`"unknown"`).
    Unknown,
    /// Authorized release identity.
    Release(ReleaseCandidate),
}

/// An in-flight activation transaction.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Pending {
    #[serde(default)]
    pub phase: String,
    #[serde(default)]
    pub candidate: Option<String>,
    #[serde(default)]
    pub previous: Option<String>,
    #[serde(default)]
    pub was_running: bool,
}

/// Active development preview.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Preview {
    #[serde(default)]
    pub pr: u64,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub build_id: String,
    #[serde(default)]
    pub digest: String,
    #[serde(default)]
    pub tested_sha: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default, deserialize_with = "deserialize_optional_generation")]
    pub anchor: Option<String>,
    #[serde(default)]
    pub previous_preview: Option<String>,
    #[serde(default)]
    pub expires: u64,
}

/// Last signed update check recorded in the public snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct UpdateCheck {
    #[serde(default)]
    pub checked_at: Option<u64>,
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub outcome: Option<String>,
    #[serde(default)]
    pub available_version: Option<String>,
    #[serde(default)]
    pub available_digest: Option<String>,
    #[serde(default)]
    pub valid_until: Option<u64>,
    #[serde(default)]
    pub failure: Option<String>,
}

/// Redacted public status snapshot (`zerodeck status --json` as the desktop user).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PublicStatus {
    #[serde(default)]
    pub schema: Option<u32>,
    #[serde(default)]
    pub controller_version: Option<String>,
    #[serde(default, alias = "active")]
    pub current: Option<String>,
    #[serde(default)]
    pub last_confirmed: Option<String>,
    #[serde(default)]
    pub rollback: Option<String>,
    #[serde(default)]
    pub installed_version: Option<String>,
    #[serde(default)]
    pub installed_build_id: Option<String>,
    #[serde(default)]
    pub installed_digest: Option<String>,
    #[serde(default)]
    pub selected_channel: Option<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub pending: Option<Pending>,
    #[serde(default)]
    pub preview: Option<Preview>,
    #[serde(default)]
    pub update: Option<UpdateCheck>,
    #[serde(default)]
    pub quarantined: usize,
    #[serde(default)]
    pub updated_at: Option<u64>,
}

/// Controller status document (`zerodeckctl status --json` as root).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ControllerStatus {
    #[serde(default)]
    pub active: Option<String>,
    #[serde(default)]
    pub rollback: Option<String>,
    #[serde(default, deserialize_with = "deserialize_candidate")]
    pub candidate: CandidateState,
    #[serde(default)]
    pub quarantine: Vec<String>,
    #[serde(default)]
    pub pending: Option<Pending>,
    #[serde(default)]
    pub preview: Option<Preview>,
    #[serde(default)]
    pub last_result: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
}

/// Parsed status document, covering both the public snapshot and the controller document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Redacted public snapshot.
    Public(PublicStatus),
    /// Full controller document.
    Controller(ControllerStatus),
    /// The controller reported that no public snapshot is readable.
    Unavailable {
        /// Explanation returned by the controller.
        detail: String,
    },
}

impl Status {
    /// Parses the JSON emitted by `zerodeckctl status --json`.
    pub fn parse(input: &str) -> Result<Self, String> {
        let value: serde_json::Value =
            serde_json::from_str(input).map_err(|error| format!("invalid JSON: {error}"))?;
        let object = value
            .as_object()
            .ok_or_else(|| "JSON document is not an object".to_owned())?;
        if object.get("available").and_then(serde_json::Value::as_bool) == Some(false) {
            let detail = object
                .get("detail")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("status unavailable")
                .to_owned();
            return Ok(Self::Unavailable { detail });
        }
        if object.contains_key("controller_version")
            || object.contains_key("last_confirmed")
            || object.contains_key("installed_version")
        {
            let public = serde_json::from_value(value)
                .map_err(|error| format!("invalid public status: {error}"))?;
            return Ok(Self::Public(public));
        }
        if object.contains_key("active")
            || object.contains_key("candidate")
            || object.contains_key("quarantine")
            || object.contains_key("last_result")
            || object.contains_key("last_error")
        {
            let controller = serde_json::from_value(value)
                .map_err(|error| format!("invalid controller status: {error}"))?;
            return Ok(Self::Controller(controller));
        }
        Err("unknown status format".to_owned())
    }

    /// Detail of an unavailable snapshot.
    #[must_use]
    pub fn unavailable_detail(&self) -> Option<&str> {
        match self {
            Self::Unavailable { detail } => Some(detail),
            Self::Public(_) | Self::Controller(_) => None,
        }
    }

    /// Human label of the document source.
    #[must_use]
    pub const fn source_label(&self) -> &'static str {
        match self {
            Self::Public(_) => "public snapshot",
            Self::Controller(_) => "controller",
            Self::Unavailable { .. } => "unavailable",
        }
    }

    /// Controller version, when the public snapshot reports it.
    #[must_use]
    pub fn controller_version(&self) -> Option<&str> {
        match self {
            Self::Public(public) => public.controller_version.as_deref(),
            Self::Controller(_) | Self::Unavailable { .. } => None,
        }
    }

    /// Installed runtime version.
    #[must_use]
    pub fn installed_version(&self) -> Option<&str> {
        match self {
            Self::Public(public) => public.installed_version.as_deref(),
            Self::Controller(_) | Self::Unavailable { .. } => None,
        }
    }

    /// Version shown in the header.
    #[must_use]
    pub fn header_version(&self) -> Option<&str> {
        self.controller_version()
            .or_else(|| self.installed_version())
    }

    /// Installed build identity.
    #[must_use]
    pub fn installed_build_id(&self) -> Option<&str> {
        match self {
            Self::Public(public) => public.installed_build_id.as_deref(),
            Self::Controller(_) | Self::Unavailable { .. } => None,
        }
    }

    /// Installed runtime digest.
    #[must_use]
    pub fn installed_digest(&self) -> Option<&str> {
        match self {
            Self::Public(public) => public.installed_digest.as_deref(),
            Self::Controller(_) | Self::Unavailable { .. } => None,
        }
    }

    /// Selected channel label, or `pin` when the selection is pinned.
    #[must_use]
    pub fn channel_label(&self) -> Option<&str> {
        match self {
            Self::Public(public) if public.pinned => Some("pin"),
            Self::Public(public) => public.selected_channel.as_deref(),
            Self::Controller(_) | Self::Unavailable { .. } => None,
        }
    }

    /// Currently active generation.
    #[must_use]
    pub fn active(&self) -> Option<&str> {
        match self {
            Self::Public(public) => public.current.as_deref(),
            Self::Controller(controller) => controller.active.as_deref(),
            Self::Unavailable { .. } => None,
        }
    }

    /// Last confirmed generation.
    #[must_use]
    pub fn last_confirmed(&self) -> Option<&str> {
        match self {
            Self::Public(public) => public.last_confirmed.as_deref(),
            Self::Controller(_) | Self::Unavailable { .. } => None,
        }
    }

    /// Retained rollback generation.
    #[must_use]
    pub fn rollback(&self) -> Option<&str> {
        match self {
            Self::Public(public) => public.rollback.as_deref(),
            Self::Controller(controller) => controller.rollback.as_deref(),
            Self::Unavailable { .. } => None,
        }
    }

    /// Pending activation transaction.
    #[must_use]
    pub fn pending(&self) -> Option<&Pending> {
        match self {
            Self::Public(public) => public.pending.as_ref(),
            Self::Controller(controller) => controller.pending.as_ref(),
            Self::Unavailable { .. } => None,
        }
    }

    /// Active preview session.
    #[must_use]
    pub fn preview(&self) -> Option<&Preview> {
        match self {
            Self::Public(public) => public.preview.as_ref(),
            Self::Controller(controller) => controller.preview.as_ref(),
            Self::Unavailable { .. } => None,
        }
    }

    /// Candidate state from the controller document.
    #[must_use]
    pub fn candidate_state(&self) -> Option<&CandidateState> {
        match self {
            Self::Controller(controller) => Some(&controller.candidate),
            Self::Public(_) | Self::Unavailable { .. } => None,
        }
    }

    /// Authorized release candidate, when present.
    #[must_use]
    pub fn candidate(&self) -> Option<&ReleaseCandidate> {
        match self.candidate_state() {
            Some(CandidateState::Release(candidate)) => Some(candidate),
            Some(CandidateState::None | CandidateState::Unknown) | None => None,
        }
    }

    /// Number of quarantined generations.
    #[must_use]
    pub fn quarantine_count(&self) -> usize {
        match self {
            Self::Public(public) => public.quarantined,
            Self::Controller(controller) => controller.quarantine.len(),
            Self::Unavailable { .. } => 0,
        }
    }

    /// Quarantined generation digests (controller document only).
    #[must_use]
    pub fn quarantine(&self) -> &[String] {
        match self {
            Self::Controller(controller) => &controller.quarantine,
            Self::Public(_) | Self::Unavailable { .. } => &[],
        }
    }

    /// Last recorded result.
    #[must_use]
    pub fn last_result(&self) -> Option<&str> {
        match self {
            Self::Controller(controller) => controller.last_result.as_deref(),
            Self::Public(_) | Self::Unavailable { .. } => None,
        }
    }

    /// Last recorded error.
    #[must_use]
    pub fn last_error(&self) -> Option<&str> {
        match self {
            Self::Controller(controller) => controller.last_error.as_deref(),
            Self::Public(_) | Self::Unavailable { .. } => None,
        }
    }

    /// Last signed update check (public snapshot only).
    #[must_use]
    pub fn update(&self) -> Option<&UpdateCheck> {
        match self {
            Self::Public(public) => public.update.as_ref(),
            Self::Controller(_) | Self::Unavailable { .. } => None,
        }
    }
}

fn deserialize_optional_generation<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.and_then(generation_from_value))
}

fn generation_from_value(value: serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(generation) => Some(generation),
        serde_json::Value::Object(object) => object
            .get("generation")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        _ => None,
    }
}

fn deserialize_candidate<'de, D>(deserializer: D) -> Result<CandidateState, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    match value {
        None | Some(serde_json::Value::Null) => Ok(CandidateState::None),
        Some(serde_json::Value::String(_)) => Ok(CandidateState::Unknown),
        Some(value @ serde_json::Value::Object(_)) => serde_json::from_value(value)
            .map(CandidateState::Release)
            .map_err(de::Error::custom),
        Some(_) => Err(de::Error::custom("invalid candidate")),
    }
}

/// Outcome of one doctor check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckStatus {
    /// Passed.
    Ok,
    /// Passed with a warning.
    Warn,
    /// Failed.
    Fail,
}

impl CheckStatus {
    /// Symbol shown next to the check.
    #[must_use]
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Ok => "✔",
            Self::Warn => "!",
            Self::Fail => "✖",
        }
    }

    /// Stable lowercase label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Fail => "fail",
        }
    }
}

/// One named doctor check.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DoctorCheck {
    #[serde(default)]
    pub name: String,
    pub status: CheckStatus,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub code: Option<String>,
}

/// Parsed `zerodeckctl doctor --json` report.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DoctorReport {
    #[serde(default)]
    pub healthy: bool,
    #[serde(default)]
    pub checks: Vec<DoctorCheck>,
}

impl DoctorReport {
    /// Parses the doctor JSON report.
    pub fn parse(input: &str) -> Result<Self, String> {
        serde_json::from_str(input).map_err(|error| format!("invalid doctor JSON: {error}"))
    }

    /// Counts of `(ok, warn, fail)` checks.
    #[must_use]
    pub fn counts(&self) -> (usize, usize, usize) {
        let mut ok = 0;
        let mut warn = 0;
        let mut fail = 0;
        for check in &self.checks {
            match check.status {
                CheckStatus::Ok => ok += 1,
                CheckStatus::Warn => warn += 1,
                CheckStatus::Fail => fail += 1,
            }
        }
        (ok, warn, fail)
    }
}

/// Parsed `zerodeckctl qam status --json` document.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct QamStatus {
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub source: String,
}

impl QamStatus {
    /// Parses the QAM status JSON.
    pub fn parse(input: &str) -> Result<Self, String> {
        serde_json::from_str(input).map_err(|error| format!("invalid qam JSON: {error}"))
    }
}

/// An action the dashboard can hand to the binary after restoring the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    /// Advisory update check (`update --check-only --read-only`).
    UpdateCheck,
    /// One-shot upgrade (`update --apply --start`).
    Upgrade,
    /// Switch to stable (`switch stable --start`).
    SwitchStable,
    /// Switch to beta (`switch beta --start`).
    SwitchBeta,
    /// Return to the retained generation (`switch back --start`).
    SwitchBack,
    /// Offline rollback (`rollback`).
    Rollback,
    /// Disable native QAM (`qam off`).
    QamOff,
    /// Automatic native QAM (`qam auto`).
    QamAuto,
    /// Force native QAM (`qam on`).
    QamOn,
}

impl Action {
    /// Every action, in display order.
    pub const ALL: [Self; 9] = [
        Self::UpdateCheck,
        Self::Upgrade,
        Self::SwitchStable,
        Self::SwitchBeta,
        Self::SwitchBack,
        Self::Rollback,
        Self::QamOff,
        Self::QamAuto,
        Self::QamOn,
    ];

    /// Controller arguments for the action.
    #[must_use]
    pub const fn args(self) -> &'static [&'static str] {
        match self {
            Self::UpdateCheck => &["update", "--check-only", "--read-only"],
            Self::Upgrade => &["update", "--apply", "--start"],
            Self::SwitchStable => &["switch", "stable", "--start"],
            Self::SwitchBeta => &["switch", "beta", "--start"],
            Self::SwitchBack => &["switch", "back", "--start"],
            Self::Rollback => &["rollback"],
            Self::QamOff => &["qam", "off"],
            Self::QamAuto => &["qam", "auto"],
            Self::QamOn => &["qam", "on"],
        }
    }

    /// Human-readable action name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::UpdateCheck => "Check for update",
            Self::Upgrade => "Upgrade now",
            Self::SwitchStable => "Switch to stable",
            Self::SwitchBeta => "Switch to beta",
            Self::SwitchBack => "Switch back",
            Self::Rollback => "Offline rollback",
            Self::QamOff => "QAM off",
            Self::QamAuto => "QAM auto",
            Self::QamOn => "QAM on",
        }
    }

    /// Whether the action uses the privileged controller path (`sudo`).
    ///
    /// Every action maps to a `zerodeck` subcommand that `needs_privilege()` marks as
    /// privileged: they read root-owned state and/or mutate the installation.
    #[must_use]
    pub const fn privileged(self) -> bool {
        match self {
            Self::UpdateCheck
            | Self::Upgrade
            | Self::SwitchStable
            | Self::SwitchBeta
            | Self::SwitchBack
            | Self::Rollback
            | Self::QamOff
            | Self::QamAuto
            | Self::QamOn => true,
        }
    }

    /// Whether the action mutates the installation or its selection.
    #[must_use]
    pub const fn destructive(self) -> bool {
        match self {
            Self::UpdateCheck => false,
            Self::Upgrade
            | Self::SwitchStable
            | Self::SwitchBeta
            | Self::SwitchBack
            | Self::Rollback
            | Self::QamOff
            | Self::QamAuto
            | Self::QamOn => true,
        }
    }

    /// Privilege hint shown in the actions list.
    #[must_use]
    pub const fn privilege_hint(self) -> &'static str {
        if self.privileged() {
            "requires sudo"
        } else {
            "no sudo"
        }
    }

    /// Command displayed in the actions list and confirmation modal.
    #[must_use]
    pub fn command_display(self) -> String {
        format!("zerodeckctl {}", self.args().join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, CandidateState, CheckStatus, DoctorReport, Load, QamStatus, Status};

    const PUBLIC_JSON: &str = r#"{
        "schema": 1,
        "controller_version": "0.1.7",
        "current": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "last_confirmed": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "rollback": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
        "installed_version": "0.1.7",
        "installed_build_id": "build-public",
        "installed_digest": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "selected_channel": "stable",
        "pinned": false,
        "pending": {
            "phase": "verifying",
            "candidate": "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd",
            "previous": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "was_running": true
        },
        "preview": {
            "pr": 42,
            "version": "0.1.8-preview",
            "build_id": "build-preview",
            "digest": "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee",
            "scope": "managed",
            "anchor": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "expires": 1893456000
        },
        "update": {
            "checked_at": 1700000000,
            "channel": "stable",
            "outcome": "available",
            "available_version": "0.1.8",
            "available_digest": "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
            "valid_until": 1700003600,
            "failure": null
        },
        "quarantined": 2,
        "updated_at": 1700000100
    }"#;

    const CONTROLLER_JSON: &str = r#"{
        "active": "1111111111111111111111111111111111111111111111111111111111111111",
        "rollback": "2222222222222222222222222222222222222222222222222222222222222222",
        "candidate": {
            "version": "0.1.8",
            "build_id": "build-candidate",
            "digest": "3333333333333333333333333333333333333333333333333333333333333333",
            "channel": "beta",
            "size": 1048576
        },
        "quarantine": ["4444444444444444444444444444444444444444444444444444444444444444"],
        "pending": null,
        "preview": {
            "pr": 7,
            "version": "0.1.8-rc.1",
            "build_id": "build-preview",
            "digest": "5555555555555555555555555555555555555555555555555555555555555555",
            "anchor": {
                "generation": "1111111111111111111111111111111111111111111111111111111111111111",
                "selection": "unknown",
                "data_schema": 1
            },
            "expires": 1893456000
        },
        "last_result": "upgraded to 0.1.7",
        "last_error": "none"
    }"#;

    #[test]
    fn parses_the_public_status_snapshot() {
        let status = Status::parse(PUBLIC_JSON).expect("public status");
        assert_eq!(status.source_label(), "public snapshot");
        assert_eq!(status.controller_version(), Some("0.1.7"));
        assert_eq!(status.installed_version(), Some("0.1.7"));
        assert_eq!(status.installed_build_id(), Some("build-public"));
        assert_eq!(status.channel_label(), Some("stable"));
        assert_eq!(status.quarantine_count(), 2);
        assert_eq!(status.preview().expect("preview").pr, 42);
        assert_eq!(
            status.preview().expect("preview").scope.as_deref(),
            Some("managed")
        );
        assert_eq!(status.pending().expect("pending").phase, "verifying");
        let update = status.update().expect("update");
        assert_eq!(update.outcome.as_deref(), Some("available"));
        assert_eq!(update.available_version.as_deref(), Some("0.1.8"));
        assert_eq!(update.valid_until, Some(1_700_003_600));
        assert_eq!(update.failure, None);
    }

    #[test]
    fn parses_the_controller_status_document() {
        let status = Status::parse(CONTROLLER_JSON).expect("controller status");
        assert_eq!(status.source_label(), "controller");
        assert_eq!(
            status.active(),
            Some("1111111111111111111111111111111111111111111111111111111111111111")
        );
        assert_eq!(
            status.rollback(),
            Some("2222222222222222222222222222222222222222222222222222222222222222")
        );
        let candidate = status.candidate().expect("candidate");
        assert_eq!(candidate.version, "0.1.8");
        assert_eq!(candidate.build_id, "build-candidate");
        assert_eq!(candidate.channel, "beta");
        assert_eq!(candidate.size, 1_048_576);
        assert_eq!(status.quarantine_count(), 1);
        assert_eq!(status.last_result(), Some("upgraded to 0.1.7"));
        assert_eq!(status.last_error(), Some("none"));
        let preview = status.preview().expect("preview");
        assert_eq!(preview.pr, 7);
        assert_eq!(
            preview.anchor.as_deref(),
            Some("1111111111111111111111111111111111111111111111111111111111111111")
        );
    }

    #[test]
    fn parses_unavailable_and_marker_candidates() {
        let unavailable = Status::parse(
            r#"{"schema":1,"available":false,"detail":"no readable public status snapshot"}"#,
        )
        .expect("unavailable");
        assert_eq!(
            unavailable.unavailable_detail(),
            Some("no readable public status snapshot")
        );

        let status = Status::parse(r#"{"active":null,"candidate":"unknown","quarantine":[]}"#)
            .expect("controller");
        assert_eq!(status.candidate_state(), Some(&CandidateState::Unknown));
        assert!(status.candidate().is_none());

        let status = Status::parse(r#"{"active":null,"candidate":null,"quarantine":[]}"#)
            .expect("controller");
        assert_eq!(status.candidate_state(), Some(&CandidateState::None));
    }

    #[test]
    fn rejects_unknown_documents() {
        assert!(Status::parse("not json").is_err());
        assert!(Status::parse("{}").is_err());
        assert!(Status::parse("[]").is_err());
    }

    #[test]
    fn parses_doctor_and_qam_documents() {
        let doctor = DoctorReport::parse(
            r#"{"healthy":false,"checks":[
                {"name":"update root","status":"ok","detail":"/home/.zerodeck"},
                {"name":"steam","status":"warn","detail":"not running","code":"steam_stopped"},
                {"name":"daemon","status":"fail","detail":"unreachable"}
            ]}"#,
        )
        .expect("doctor");
        assert!(!doctor.healthy);
        assert_eq!(doctor.counts(), (1, 1, 1));
        assert_eq!(doctor.checks[0].status, CheckStatus::Ok);
        assert_eq!(doctor.checks[1].code.as_deref(), Some("steam_stopped"));
        assert_eq!(doctor.checks[2].status.symbol(), "✖");

        let qam = QamStatus::parse(r#"{"mode":"auto","source":"file"}"#).expect("qam");
        assert_eq!(qam.mode, "auto");
        assert_eq!(qam.source, "file");
        assert!(QamStatus::parse("{}").is_ok());
        assert!(DoctorReport::parse("{}").is_ok());
    }

    #[test]
    fn load_exposes_state() {
        let load: Load<u8> = Load::Loading;
        assert!(load.is_loading());
        assert!(load.ready().is_none());
        assert!(load.failed().is_none());
        assert!(!load.needs_authorization());
        let load: Load<u8> = Load::NeedsAuthorization;
        assert!(load.needs_authorization());
        assert!(load.ready().is_none());
        assert!(load.failed().is_none());
        let load: Load<u8> = Ok(3).into();
        assert_eq!(load.ready(), Some(&3));
        let load: Load<u8> = Err("denied".to_owned()).into();
        assert_eq!(load.failed(), Some("denied"));
    }

    #[test]
    fn actions_map_to_controller_arguments_and_policy() {
        assert_eq!(
            Action::UpdateCheck.args(),
            ["update", "--check-only", "--read-only"]
        );
        assert_eq!(Action::Upgrade.args(), ["update", "--apply", "--start"]);
        assert_eq!(Action::SwitchStable.args(), ["switch", "stable", "--start"]);
        assert_eq!(Action::SwitchBeta.args(), ["switch", "beta", "--start"]);
        assert_eq!(Action::SwitchBack.args(), ["switch", "back", "--start"]);
        assert_eq!(Action::Rollback.args(), ["rollback"]);
        assert_eq!(Action::QamOff.args(), ["qam", "off"]);
        assert_eq!(Action::QamAuto.args(), ["qam", "auto"]);
        assert_eq!(Action::QamOn.args(), ["qam", "on"]);
        assert_eq!(
            Action::Upgrade.command_display(),
            "zerodeckctl update --apply --start"
        );
        assert_eq!(Action::Upgrade.label(), "Upgrade now");

        for action in Action::ALL {
            assert!(action.privileged());
            assert_eq!(action.destructive(), action != Action::UpdateCheck);
            assert_eq!(action.privilege_hint(), "requires sudo");
        }
    }
}
