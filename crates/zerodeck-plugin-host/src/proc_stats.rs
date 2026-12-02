//! Per-worker resource sampling.
//!
//! Linux reads the worker's `/proc` entries; other platforms report the process identity without
//! metrics, and the panel simply omits them.

/// A resource sample for one supervised worker process.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorkerResources {
    /// Worker process id.
    pub pid: u32,
    /// Resident set size in bytes, when the platform exposes it.
    pub rss_bytes: Option<u64>,
    /// Cumulative CPU time in seconds, when the platform exposes it.
    pub cpu_seconds: Option<f64>,
}

/// Samples one worker; never fails, missing metrics are `None`.
#[must_use]
pub fn sample(pid: u32) -> WorkerResources {
    #[cfg(target_os = "linux")]
    {
        WorkerResources {
            pid,
            rss_bytes: std::fs::read_to_string(format!("/proc/{pid}/status"))
                .ok()
                .and_then(|text| parse_status(&text)),
            cpu_seconds: std::fs::read_to_string(format!("/proc/{pid}/stat"))
                .ok()
                .and_then(|text| parse_stat(&text)),
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        WorkerResources {
            pid,
            rss_bytes: None,
            cpu_seconds: None,
        }
    }
}

/// Parses `VmRSS` (KiB) out of `/proc/<pid>/status`.
#[cfg(target_os = "linux")]
fn parse_status(text: &str) -> Option<u64> {
    text.lines().find_map(|line| {
        let rest = line.strip_prefix("VmRSS:")?;
        let kib: u64 = rest.split_whitespace().next()?.parse().ok()?;
        kib.checked_mul(1024)
    })
}

/// Parses cumulative CPU time out of `/proc/<pid>/stat`.
///
/// The command name may contain spaces and parentheses, so the fields resume after the last `)`.
/// Field 14 (`utime`) is the 12th token there and field 15 (`stime`) the next; both are in
/// `USER_HZ` ticks, 100 on Linux.
#[cfg(target_os = "linux")]
#[allow(
    clippy::cast_precision_loss,
    reason = "CPU ticks stay far below 2^52 for a real worker"
)]
fn parse_stat(text: &str) -> Option<f64> {
    let rest = text.rsplit_once(')')?.1;
    let mut fields = rest.split_whitespace();
    let utime: u64 = fields.nth(11)?.parse().ok()?;
    let stime: u64 = fields.next()?.parse().ok()?;
    Some((utime.saturating_add(stime)) as f64 / 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn parses_vm_rss_from_status() {
        let status = "Name:\tzerodeck_py_host\nState:\tS (sleeping)\nVmRSS:\t   2048 kB\n";
        assert_eq!(parse_status(status), Some(2 * 1024 * 1024));
        assert_eq!(parse_status("Name:\tno memory line\n"), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn parses_cpu_ticks_after_a_parenthesised_command_name() {
        let stat = "4242 (worker (plugin) name) S 1 2 3 4 5 6 7 8 9 10 250 50 0 0\n";
        assert_eq!(parse_stat(stat), Some(3.0));
        assert_eq!(parse_stat("garbage"), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn samples_a_live_process() {
        let resources = sample(std::process::id());
        assert_eq!(resources.pid, std::process::id());
        assert!(resources.rss_bytes.is_some_and(|bytes| bytes > 0));
        assert!(resources.cpu_seconds.is_some());
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn reports_identity_without_metrics_off_linux() {
        let resources = sample(std::process::id());
        assert_eq!(resources.pid, std::process::id());
        assert_eq!(resources.rss_bytes, None);
        assert_eq!(resources.cpu_seconds, None);
    }
}
