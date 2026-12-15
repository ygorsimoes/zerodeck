//! Canonical release asset names shared by packaging, publication and qualification.

/// Managed archive file name for `tag` on `arch`.
#[must_use]
pub fn managed(tag: &str, arch: &str) -> String {
    format!("zerodeck-{tag}-linux-{arch}.managed.tar.gz")
}

/// Manual archive file name for `tag` on `arch`.
#[must_use]
pub fn manual(tag: &str, arch: &str) -> String {
    format!("zerodeck-{tag}-linux-{arch}.tar.gz")
}

/// Rust installer helper file name on `arch`.
#[must_use]
pub fn installer(arch: &str) -> String {
    format!("zerodeck-install-linux-{arch}")
}

/// Independent recovery binary file name on `arch`.
#[must_use]
pub fn recover(arch: &str) -> String {
    format!("zerodeck-recover-linux-{arch}")
}

/// Canonical desktop launcher name.
pub const LAUNCHER: &str = "ZeroDeck-Install.desktop";
/// Canonical install script name.
pub const INSTALL: &str = "install.sh";
/// Canonical uninstall script name.
pub const UNINSTALL: &str = "uninstall.sh";
/// Canonical install-script digest file.
pub const INSTALL_CHECKSUM: &str = "install.sh.sha256";
/// Canonical checksum manifest name.
pub const SUMS: &str = "SHA256SUMS.txt";
/// Candidate manifest name.
pub const CANDIDATE: &str = "candidate.json";

/// Every asset published with a release on `arch`.
#[must_use]
pub fn release_assets(tag: &str, arch: &str) -> Vec<String> {
    vec![
        manual(tag, arch),
        managed(tag, arch),
        INSTALL.to_owned(),
        UNINSTALL.to_owned(),
        INSTALL_CHECKSUM.to_owned(),
        LAUNCHER.to_owned(),
        installer(arch),
        recover(arch),
        SUMS.to_owned(),
        CANDIDATE.to_owned(),
    ]
}

/// Assets covered by `SHA256SUMS.txt`.
#[must_use]
pub fn checksum_assets(tag: &str, arch: &str) -> Vec<String> {
    release_assets(tag, arch)
        .into_iter()
        .filter(|name| name != SUMS && name != CANDIDATE)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{managed, manual, release_assets};

    #[test]
    fn names_are_canonical() {
        assert_eq!(
            manual("v1.2.3", "x86_64"),
            "zerodeck-v1.2.3-linux-x86_64.tar.gz"
        );
        assert_eq!(
            managed("v1.2.3", "x86_64"),
            "zerodeck-v1.2.3-linux-x86_64.managed.tar.gz"
        );
        assert!(release_assets("v1.2.3", "x86_64").contains(&"candidate.json".to_owned()));
    }
}
