//! Build the manual and managed release archives from one immutable runtime image.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use flate2::Compression;

use crate::Error;
use crate::util::{TempDir, copy_file, make_dir, sha256_file, write_bytes};

/// Packaging mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageMode {
    /// Manual diagnostic archive only.
    Manual,
    /// Managed generation archive only.
    Managed,
    /// Both archives and the installer assets.
    All,
}

impl PackageMode {
    /// Parses the CLI value.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "manual" => Some(Self::Manual),
            "managed" => Some(Self::Managed),
            "all" => Some(Self::All),
            _ => None,
        }
    }
}

/// Inputs for one package operation.
#[derive(Debug, Clone)]
pub struct PackageOptions {
    /// Packaging mode.
    pub mode: PackageMode,
    /// Release tag.
    pub tag: String,
    /// Runtime image.
    pub image: String,
    /// Output directory.
    pub outdir: PathBuf,
    /// Repository root.
    pub root: PathBuf,
}

/// Files produced by packaging.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageOutcome {
    /// Produced asset paths.
    pub assets: Vec<PathBuf>,
}

/// Packages the release assets without mutating the source tree.
#[allow(clippy::too_many_lines)]
pub fn package(options: &PackageOptions) -> Result<PackageOutcome, Error> {
    let version = workspace_version(&options.root)?;
    if let Some(tag_version) = options.tag.strip_prefix('v')
        && tag_version != version
    {
        return Err(Error::Package(format!(
            "tag {} does not match workspace version {version}",
            options.tag
        )));
    }
    let build_id = std::env::var("ZERODECK_BUILD_ID").unwrap_or_else(|_| "dev".to_owned());
    if build_id.trim().is_empty() {
        return Err(Error::Package(
            "ZERODECK_BUILD_ID must not be empty".to_owned(),
        ));
    }
    if options.tag.starts_with('v') && build_id == "dev" {
        return Err(Error::Package(
            "a real release build must set ZERODECK_BUILD_ID explicitly".to_owned(),
        ));
    }
    let arch = docker_arch(&options.image)?;
    let arch_name = match arch.as_str() {
        "amd64" => "x86_64",
        "arm64" => "aarch64",
        other => {
            return Err(Error::Package(format!(
                "unsupported image architecture: {other}"
            )));
        }
    };
    if options.mode == PackageMode::Managed && arch_name != "x86_64" {
        return Err(Error::Package(format!(
            "managed generations are only supported for linux-x86_64, found {arch_name}"
        )));
    }
    make_dir(&options.outdir)?;
    let work = TempDir::new("zerodeck-package")?;
    let mut assets = Vec::new();
    let manual_stage = work.path().join("manual");
    let mut stage_manual = None;
    if matches!(options.mode, PackageMode::Manual | PackageMode::All) {
        let stage = manual_stage.join(format!("zerodeck-{}-linux-{arch_name}", options.tag));
        stage_manual_tree(
            &options.root,
            &options.image,
            &stage,
            work.path(),
            &options.tag,
        )?;
        stage_manual = Some(stage);
    }
    let mut stage_managed = None;
    if options.mode == PackageMode::Managed {
        if arch_name == "x86_64" {
            let stage = work.path().join("managed");
            stage_managed_tree(&options.image, &stage, work.path())?;
            stage_managed = Some(stage);
        } else {
            eprintln!(
                "warning: skipping the managed archive on {arch_name}; targets are linux-x86_64"
            );
        }
    } else if options.mode == PackageMode::All
        && let Some(manual) = &stage_manual
        && arch_name == "x86_64"
    {
        let stage = work.path().join("managed");
        make_dir(&stage)?;
        copy_file(&manual.join("bin/zerodeckd"), &stage.join("bin/zerodeckd"))?;
        copy_tree(&manual.join("python"), &stage.join("python"))?;
        copy_tree(&manual.join("frontend"), &stage.join("frontend"))?;
        stage_managed = Some(stage);
    }

    if let Some(stage) = &stage_manual {
        write_release_json(stage, &build_id, &version)?;
        let archive = options
            .outdir
            .join(crate::assets::manual(&options.tag, arch_name));
        make_archive(&manual_stage, "", &archive)?;
        assets.push(archive);
    }
    if let Some(stage) = &stage_managed {
        write_release_json(stage, &build_id, &version)?;
        let archive = options
            .outdir
            .join(crate::assets::managed(&options.tag, arch_name));
        make_archive(stage, "", &archive)?;
        assets.push(archive);
    }
    if let Some(manual) = &stage_manual {
        let installer = options.outdir.join(crate::assets::INSTALL);
        let uninstall = options.outdir.join(crate::assets::UNINSTALL);
        let launcher = options.outdir.join(crate::assets::LAUNCHER);
        let helper = options.outdir.join(crate::assets::installer(arch_name));
        let recover = options.outdir.join(crate::assets::recover(arch_name));
        copy_file(&manual.join("install.sh"), &installer)?;
        copy_file(&manual.join("uninstall.sh"), &uninstall)?;
        copy_file(&manual.join("ZeroDeck-Install.desktop"), &launcher)?;
        copy_file(&manual.join("bin/zerodeck-install"), &helper)?;
        set_mode(&helper, 0o755)?;
        set_mode(&installer, 0o755)?;
        set_mode(&uninstall, 0o755)?;
        set_mode(&launcher, 0o644)?;
        copy_file(&manual.join("bin/zerodeck-recover"), &recover)?;
        set_mode(&recover, 0o755)?;
        assets.push(installer.clone());
        assets.push(uninstall);
        assets.push(helper.clone());
        assets.push(recover);
        assets.push(launcher);
        let digest = sha256_file(&installer)?;
        write_bytes(
            &options.outdir.join(crate::assets::INSTALL_CHECKSUM),
            format!("{digest}  install.sh\n").as_bytes(),
        )?;
        assets.push(options.outdir.join(crate::assets::INSTALL_CHECKSUM));
    }
    if assets.is_empty() {
        return Err(Error::Package("no release asset was produced".to_owned()));
    }
    let mut sums = String::new();
    for asset in &assets {
        let name = asset
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let digest = sha256_file(asset)?;
        let _ = writeln!(sums, "{digest}  {name}");
    }
    write_bytes(&options.outdir.join(crate::assets::SUMS), sums.as_bytes())?;
    Ok(PackageOutcome { assets })
}

#[allow(clippy::too_many_lines)]
fn stage_manual_tree(
    root: &Path,
    image: &str,
    stage: &Path,
    work: &Path,
    tag: &str,
) -> Result<(), Error> {
    for directory in [
        "bin",
        "python",
        "frontend",
        "systemd",
        "polkit",
        "docs/guides",
    ] {
        make_dir(&stage.join(directory))?;
    }
    let container = docker_create(image)?;
    let cleanup = || {
        let _ = Command::new("docker")
            .args(["rm", "-f", &container])
            .output();
    };
    let result: Result<(), Error> = (|| {
        for (source, destination) in [
            ("/usr/local/bin/zerodeckd", "bin/zerodeckd"),
            ("/usr/local/lib/zerodeck/bin/zerodeckctl", "bin/zerodeckctl"),
            (
                "/usr/local/lib/zerodeck/bin/zerodeck-install",
                "bin/zerodeck-install",
            ),
            (
                "/usr/local/lib/zerodeck/bin/zerodeck-recover",
                "bin/zerodeck-recover",
            ),
            ("/usr/local/bin/zerodeck", "bin/zerodeck"),
        ] {
            docker_cp(&container, source, &stage.join(destination))?;
        }
        docker_cp(&container, "/opt/zerodeck/python/.", &stage.join("python"))?;
        docker_cp(
            &container,
            "/opt/zerodeck/frontend/.",
            &stage.join("frontend"),
        )?;
        Ok(())
    })();
    cleanup();
    result?;
    for entry in fs::read_dir(root.join("deploy/systemd"))? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.ends_with(".service") || name.ends_with(".timer") {
            copy_file(&entry.path(), &stage.join("systemd").join(name.as_ref()))?;
        }
    }
    if let Ok(entries) = fs::read_dir(root.join("deploy/polkit")) {
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            copy_file(&entry.path(), &stage.join("polkit").join(&name))?;
        }
    }
    copy_file(
        &root.join("deploy/update/trusted-root.json"),
        &stage.join("trusted-root.json"),
    )?;
    let preview_root = root.join("deploy/update/preview-root.json");
    if preview_root.is_file() {
        copy_file(&preview_root, &stage.join("preview-root.json"))?;
    } else if let Ok(key) = std::env::var("ZERODECK_PREVIEW_PUBLIC_KEY") {
        let key = key.trim();
        if !key.is_empty() {
            let valid = key.len() == 64
                && key
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
            if !valid {
                return Err(Error::Package(
                    "ZERODECK_PREVIEW_PUBLIC_KEY must be a 64-character lowercase hex key"
                        .to_owned(),
                ));
            }
            write_bytes(
                &stage.join("preview-root.json"),
                format!("{{\"schema\":1,\"keys\":[\"{key}\"]}}\n").as_bytes(),
            )?;
        }
    }
    copy_file(
        &root.join("deploy/update/ARCHIVE-README.md.in"),
        &stage.join("README.md"),
    )?;
    copy_file(
        &root.join("deploy/update/ARCHIVE-DOCS-README.md.in"),
        &stage.join("docs/README.md"),
    )?;
    copy_file(
        &root.join("docs/guides/steamdeck.md"),
        &stage.join("docs/guides/steamdeck.md"),
    )?;
    copy_file(
        &root.join("deploy/update/RELEASE.md"),
        &stage.join("docs/RELEASE.md"),
    )?;
    copy_file(
        &root.join("docs/architecture/performance-budget.md"),
        &stage.join("docs/PERFORMANCE.md"),
    )?;
    copy_file(&root.join("LICENSE"), &stage.join("LICENSE"))?;
    let trusted: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("deploy/update/trusted-root.json"))?)?;
    let keys = trusted
        .get("keys")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| Error::Package("trusted-root.json has no keys".to_owned()))?
        .iter()
        .filter_map(serde_json::Value::as_str)
        .collect::<Vec<_>>()
        .join(" ");
    let installer_digest = sha256_file(&stage.join("bin/zerodeck-install"))?;
    let installer_source = fs::read_to_string(root.join("deploy/update/install.sh"))?;
    let installer = installer_source
        .replace("__ZERODECK_TRUSTED_KEYS__", &keys)
        .replace("__ZERODECK_TAG__", tag)
        .replace("__ZERODECK_INSTALLER_SHA256__", &installer_digest);
    write_bytes(&stage.join("install.sh"), installer.as_bytes())?;
    copy_file(
        &root.join("deploy/update/uninstall.sh"),
        &stage.join("uninstall.sh"),
    )?;
    let launcher_source =
        fs::read_to_string(root.join("deploy/update/ZeroDeck-Install.desktop.in"))?;
    write_bytes(
        &stage.join("ZeroDeck-Install.desktop"),
        launcher_source.replace("__ZERODECK_TAG__", tag).as_bytes(),
    )?;
    for file in [
        "bin/zerodeckd",
        "bin/zerodeckctl",
        "bin/zerodeck-install",
        "bin/zerodeck-recover",
        "bin/zerodeck",
        "install.sh",
        "uninstall.sh",
    ] {
        set_mode(&stage.join(file), 0o755)?;
    }
    verify_frontend(&stage.join("frontend"), work)?;
    for required in [
        "README.md",
        "LICENSE",
        "docs/README.md",
        "docs/guides/steamdeck.md",
        "docs/RELEASE.md",
        "docs/PERFORMANCE.md",
        "install.sh",
        "uninstall.sh",
        "ZeroDeck-Install.desktop",
    ] {
        let path = stage.join(required);
        if fs::metadata(&path)?.len() == 0 {
            return Err(Error::Package(format!(
                "manual archive is missing {required}"
            )));
        }
    }
    Ok(())
}

fn stage_managed_tree(image: &str, stage: &Path, work: &Path) -> Result<(), Error> {
    make_dir(&stage.join("bin"))?;
    let container = docker_create(image)?;
    let cleanup = || {
        let _ = Command::new("docker")
            .args(["rm", "-f", &container])
            .output();
    };
    let result: Result<(), Error> = (|| {
        docker_cp(
            &container,
            "/usr/local/bin/zerodeckd",
            &stage.join("bin/zerodeckd"),
        )?;
        docker_cp(&container, "/opt/zerodeck/python/.", &stage.join("python"))?;
        docker_cp(
            &container,
            "/opt/zerodeck/frontend/.",
            &stage.join("frontend"),
        )?;
        Ok(())
    })();
    cleanup();
    result?;
    set_mode(&stage.join("bin/zerodeckd"), 0o755)?;
    verify_frontend(&stage.join("frontend"), work)
}

fn verify_frontend(directory: &Path, work: &Path) -> Result<(), Error> {
    for file in ["index.js", "bootstrap.js", "fallback.js"] {
        let path = directory.join(file);
        let metadata = fs::metadata(&path).map_err(|source| Error::Io {
            path: path.clone(),
            source,
        })?;
        if metadata.len() == 0 {
            return Err(Error::Package(format!(
                "frontend bundle is missing or empty: {file}"
            )));
        }
        let syntax = work.join(format!("frontend-{file}.mjs"));
        copy_file(&path, &syntax)?;
        let status = Command::new("node")
            .args(["--check", &syntax.display().to_string()])
            .status()
            .map_err(|source| Error::Command {
                program: "node".to_owned(),
                source,
            })?;
        if !status.success() {
            return Err(Error::Package(format!(
                "frontend bundle does not parse as an ES module: {file}"
            )));
        }
    }
    Ok(())
}

fn write_release_json(stage: &Path, build_id: &str, version: &str) -> Result<(), Error> {
    let document = serde_json::json!({
        "schema": 1,
        "build_id": build_id,
        "version": version,
        "data_schema": 1,
    });
    let path = stage.join("release.json");
    crate::util::write_json(&path, &document)?;
    set_mode(&path, 0o644)
}

fn make_archive(directory: &Path, prefix: &str, destination: &Path) -> Result<(), Error> {
    let file = File::create(destination).map_err(|source| Error::Io {
        path: destination.to_path_buf(),
        source,
    })?;
    let encoder = flate2::GzBuilder::new()
        .mtime(0)
        .write(file, Compression::best());
    let mut builder = tar::Builder::new(encoder);
    builder.mode(tar::HeaderMode::Deterministic);
    append_tree(&mut builder, directory, Path::new(""), prefix)?;
    let encoder = builder.into_inner().map_err(|source| Error::Io {
        path: destination.to_path_buf(),
        source: std::io::Error::other(source.to_string()),
    })?;
    let mut file = encoder.finish().map_err(|source| Error::Io {
        path: destination.to_path_buf(),
        source,
    })?;
    file.flush().map_err(|source| Error::Io {
        path: destination.to_path_buf(),
        source,
    })?;
    Ok(())
}

fn append_tree<W: Write>(
    builder: &mut tar::Builder<W>,
    base: &Path,
    relative: &Path,
    prefix: &str,
) -> Result<(), Error> {
    let directory = base.join(relative);
    let mut entries: Vec<_> = fs::read_dir(&directory)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<_, _>>()?;
    entries.sort();
    for path in entries {
        let name = relative.join(path.file_name().expect("entry name"));
        let archive_name = if prefix.is_empty() {
            name.to_string_lossy().replace('\\', "/")
        } else {
            format!("{prefix}/{}", name.to_string_lossy().replace('\\', "/"))
        };
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.is_dir() {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Directory);
            header.set_mode(0o755);
            header.set_uid(0);
            header.set_gid(0);
            header.set_mtime(0);
            header.set_size(0);
            header.set_cksum();
            builder.append_data(&mut header, format!("{archive_name}/"), std::io::empty())?;
            append_tree(builder, base, &name, prefix)?;
        } else if metadata.is_file() {
            let mut file = File::open(&path)?;
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Regular);
            header.set_mode(mode(&metadata));
            header.set_uid(0);
            header.set_gid(0);
            header.set_mtime(0);
            header.set_size(metadata.len());
            header.set_cksum();
            builder.append_data(&mut header, archive_name, &mut file)?;
        }
    }
    Ok(())
}

fn docker_create(image: &str) -> Result<String, Error> {
    let output = Command::new("docker")
        .args(["create", image])
        .output()
        .map_err(|source| Error::Command {
            program: "docker".to_owned(),
            source,
        })?;
    if !output.status.success() {
        return Err(Error::Package(format!(
            "docker create failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn docker_cp(container: &str, source: &str, destination: &Path) -> Result<(), Error> {
    if source.ends_with("/.") {
        make_dir(destination)?;
    } else if let Some(parent) = destination.parent() {
        make_dir(parent)?;
    }
    let output = Command::new("docker")
        .args([
            "cp",
            &format!("{container}:{source}"),
            &destination.display().to_string(),
        ])
        .output()
        .map_err(|source| Error::Command {
            program: "docker".to_owned(),
            source,
        })?;
    if !output.status.success() {
        return Err(Error::Package(format!(
            "docker cp {source} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(())
}

fn docker_arch(image: &str) -> Result<String, Error> {
    let output = Command::new("docker")
        .args(["image", "inspect", "--format", "{{.Architecture}}", image])
        .output()
        .map_err(|source| Error::Command {
            program: "docker".to_owned(),
            source,
        })?;
    if !output.status.success() {
        return Err(Error::Package(format!(
            "docker image inspect failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), Error> {
    make_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            copy_tree(&path, &target)?;
        } else {
            copy_file(&path, &target)?;
        }
    }
    Ok(())
}

fn workspace_version(root: &Path) -> Result<String, Error> {
    let text = fs::read_to_string(root.join("Cargo.toml")).map_err(|source| Error::Io {
        path: root.join("Cargo.toml"),
        source,
    })?;
    let mut in_package = false;
    for line in text.lines() {
        let line = line.trim();
        if line == "[workspace.package]" {
            in_package = true;
            continue;
        }
        if in_package && line.starts_with('[') {
            break;
        }
        if in_package
            && line.starts_with("version")
            && let Some(value) = line.split('"').nth(1)
        {
            return Ok(value.to_owned());
        }
    }
    Err(Error::Package(
        "cannot read a SemVer workspace version from Cargo.toml".to_owned(),
    ))
}

fn mode(metadata: &fs::Metadata) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        metadata.permissions().mode() & 0o777
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        0o644
    }
}

fn set_mode(path: &Path, mode: u32) -> Result<(), Error> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::PackageMode;

    #[test]
    fn parses_packaging_modes() {
        assert_eq!(PackageMode::parse("manual"), Some(PackageMode::Manual));
        assert_eq!(PackageMode::parse("managed"), Some(PackageMode::Managed));
        assert_eq!(PackageMode::parse("all"), Some(PackageMode::All));
        assert_eq!(PackageMode::parse("other"), None);
    }
}
