//! Bounded desktop installation reports. Never copy command lines, URLs or child output.
use crate::UpdateError;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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

fn reports() -> Result<Vec<PathBuf>, UpdateError> {
    let path = directory()?;
    let mut paths = Vec::new();
    for entry in fs::read_dir(&path).map_err(|source| UpdateError::Io {
        path: path.clone(),
        source,
    })? {
        let entry = entry.map_err(|source| UpdateError::Io {
            path: path.clone(),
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

/// Save a single sanitized report as the invoking desktop user.
pub fn record(operation: &str, success: bool, elapsed: Duration) -> Result<PathBuf, UpdateError> {
    let dir = directory()?;
    fs::create_dir_all(&dir).map_err(|source| UpdateError::Io {
        path: dir.clone(),
        source,
    })?;
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let id = uuid::Uuid::new_v4();
    let path = dir.join(format!("install-{time}-{id}.log"));
    let report = serde_json::json!({"operation_id":id,"installer":env!("CARGO_PKG_VERSION"),"operation":operation,"completed_at_ms":time,"duration_ms":elapsed.as_millis(),"success":success});
    zerodeck_platform::atomic_write_mode(&path, report.to_string().as_bytes(), 0o600)?;
    for old in reports()?.into_iter().rev().skip(10) {
        fs::remove_file(&old).map_err(|source| UpdateError::Io { path: old, source })?;
    }
    Ok(path)
}

/// Read the newest desktop report.
pub fn latest() -> Result<serde_json::Value, UpdateError> {
    let path = reports()?
        .pop()
        .ok_or_else(|| UpdateError::InstallRejected("no installation report".into()))?;
    let bytes = fs::read(&path).map_err(|source| UpdateError::Io { path, source })?;
    Ok(serde_json::from_slice(&bytes)?)
}
