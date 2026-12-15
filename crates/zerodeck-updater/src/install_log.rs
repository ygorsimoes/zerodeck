//! Bounded desktop installation reports. Never copy command lines, URLs or child output.
use crate::UpdateError;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Sanitized terminal result of one installation attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallResult {
    /// Installation completed or the verified no-op path succeeded.
    Success,
    /// The requested state was already healthy and unchanged.
    Noop,
    /// The user declined the verified plan.
    Cancelled,
    /// The operation failed.
    Failure,
}

/// Structured optional details stored with an install report.
#[derive(Debug, Default, Clone)]
pub struct ReportDetails<'a> {
    pub stage: Option<&'a str>,
    pub error_code: Option<&'a str>,
    pub version: Option<&'a str>,
    pub build_id: Option<&'a str>,
    pub generation: Option<&'a str>,
    pub recovery_result: Option<&'a str>,
    pub previous_service_ready: Option<bool>,
    pub warnings: Vec<String>,
}

fn directory() -> Result<PathBuf, UpdateError> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| UpdateError::InstallRejected("no desktop home".into()))?;
    Ok(std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".local/state"))
        .join("zerodeck/logs"))
}

fn reports_in(path: &Path) -> Result<Vec<PathBuf>, UpdateError> {
    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(UpdateError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| UpdateError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let file = entry.file_name();
        let Some((time, id)) = file
            .to_str()
            .and_then(|s| s.strip_prefix("install-"))
            .and_then(|s| s.strip_suffix(".log"))
            .and_then(|s| s.split_once('-'))
        else {
            continue;
        };
        if time.parse::<u128>().is_ok()
            && uuid::Uuid::parse_str(id).is_ok()
            && entry.file_type().is_ok_and(|t| t.is_file())
        {
            paths.push(entry.path());
        }
    }
    paths.sort_unstable();
    Ok(paths)
}

fn sanitize(value: &str) -> String {
    value
        .chars()
        .filter(|character| !character.is_control())
        .take(200)
        .collect()
}

fn record_in(
    dir: &Path,
    operation: &str,
    result: InstallResult,
    elapsed: Duration,
    details: &ReportDetails<'_>,
) -> Result<PathBuf, UpdateError> {
    fs::create_dir_all(dir).map_err(|source| UpdateError::Io {
        path: dir.to_path_buf(),
        source,
    })?;
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let id = uuid::Uuid::new_v4();
    let path = dir.join(format!("install-{time}-{id}.log"));
    let mut report = serde_json::Map::new();
    report.insert("schema".into(), 1.into());
    report.insert("operation_id".into(), id.to_string().into());
    report.insert("installer".into(), env!("CARGO_PKG_VERSION").into());
    report.insert("operation".into(), sanitize(operation).into());
    report.insert("result".into(), serde_json::to_value(result)?);
    report.insert(
        "completed_at_ms".into(),
        u64::try_from(time).unwrap_or(u64::MAX).into(),
    );
    report.insert(
        "duration_ms".into(),
        u64::try_from(elapsed.as_millis())
            .unwrap_or(u64::MAX)
            .into(),
    );
    if let Some(stage) = details.stage {
        report.insert("stage".into(), sanitize(stage).into());
    }
    if let Some(code) = details.error_code {
        report.insert("error_code".into(), sanitize(code).into());
    }
    let mut target = serde_json::Map::new();
    if let Some(version) = details.version {
        target.insert("version".into(), sanitize(version).into());
    }
    if let Some(build_id) = details.build_id {
        target.insert("build_id".into(), sanitize(build_id).into());
    }
    if let Some(generation) = details.generation {
        target.insert("generation".into(), sanitize(generation).into());
    }
    if !target.is_empty() {
        report.insert("target".into(), target.into());
    }
    if let Some(recovery) = details.recovery_result {
        let mut value = serde_json::Map::new();
        value.insert("result".into(), sanitize(recovery).into());
        if let Some(previous_service_ready) = details.previous_service_ready {
            value.insert(
                "previous_service_ready".into(),
                previous_service_ready.into(),
            );
        }
        report.insert("recovery".into(), value.into());
    }
    report.insert(
        "warnings".into(),
        details
            .warnings
            .iter()
            .map(|warning| sanitize(warning))
            .collect::<Vec<_>>()
            .into(),
    );
    let bytes = serde_json::to_vec(&report)?;
    zerodeck_platform::atomic_write_mode(&path, &bytes, 0o600)?;
    for old in reports_in(dir)?.into_iter().rev().skip(10) {
        if let Err(error) = fs::remove_file(&old)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!(
                "zerodeck-install: could not prune old install report {}: {error}",
                old.display()
            );
        }
    }
    Ok(path)
}

fn latest_in(dir: &Path) -> Result<serde_json::Value, UpdateError> {
    let path = reports_in(dir)?
        .pop()
        .ok_or_else(|| UpdateError::InstallRejected("no installation report".into()))?;
    let bytes = fs::read(&path).map_err(|source| UpdateError::Io { path, source })?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// Save a single sanitized report as the invoking desktop user.
pub fn record(
    operation: &str,
    result: InstallResult,
    elapsed: Duration,
    details: &ReportDetails<'_>,
) -> Result<PathBuf, UpdateError> {
    record_in(&directory()?, operation, result, elapsed, details)
}

/// Read the newest desktop report.
pub fn latest() -> Result<serde_json::Value, UpdateError> {
    latest_in(&directory()?)
}

#[cfg(test)]
mod tests {
    use super::{InstallResult, ReportDetails, latest_in, record_in, reports_in};
    use std::time::Duration;
    use uuid::Uuid;

    #[test]
    fn structured_report_has_typed_result_target_recovery_and_bounded_retention() {
        let directory =
            std::env::temp_dir().join(format!("zerodeck-install-log-{}", Uuid::new_v4()));
        let mut details = ReportDetails {
            stage: Some("daemon_readiness"),
            error_code: Some("READINESS_TIMEOUT"),
            version: Some("0.1.9"),
            build_id: Some("build-a"),
            generation: Some("a"),
            recovery_result: Some("restored"),
            previous_service_ready: Some(true),
            warnings: vec!["cleanup pending".to_owned()],
        };
        let path = record_in(
            &directory,
            "install",
            InstallResult::Failure,
            Duration::from_millis(12),
            &details,
        )
        .expect("record");
        let report = latest_in(&directory).expect("latest");
        assert_eq!(report["schema"], 1);
        assert_eq!(report["result"], "failure");
        assert_eq!(report["stage"], "daemon_readiness");
        assert_eq!(report["error_code"], "READINESS_TIMEOUT");
        assert_eq!(report["target"]["version"], "0.1.9");
        assert_eq!(report["recovery"]["result"], "restored");
        assert_eq!(report["warnings"][0], "cleanup pending");
        assert!(path.is_file());

        details.warnings.clear();
        for _ in 0..12 {
            record_in(
                &directory,
                "install",
                InstallResult::Success,
                Duration::from_millis(1),
                &details,
            )
            .expect("record");
        }
        assert_eq!(reports_in(&directory).expect("reports").len(), 10);
        std::fs::remove_dir_all(directory).expect("cleanup");
    }

    #[test]
    fn missing_report_is_a_rejection_not_an_io_error() {
        let directory =
            std::env::temp_dir().join(format!("zerodeck-install-empty-{}", Uuid::new_v4()));
        let error = latest_in(&directory).expect_err("no report");
        assert!(matches!(
            error,
            crate::UpdateError::InstallRejected(ref reason) if reason.contains("no installation report")
        ));
    }
}
