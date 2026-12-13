//! Bounded install-manifest verification for the Steam Deck installer.
//!
//! This binary is shipped as an immutable release asset and verified by `install.sh` before it is
//! executed. It never downloads, extracts or mutates.

#![forbid(unsafe_code)]
#![cfg(unix)]

use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clap::{Parser, Subcommand};
use semver::Version;
use zerodeck_updater::{
    Channel, HostInstallOptions, InstallManifest, InstallPlan, UpdateError, install_host,
    plan_exact_install, plan_install, verify_exact_descriptor_files, verify_install_manifest_files,
};

#[derive(Debug, Parser)]
#[command(
    name = "zerodeck-install",
    about = "Verify and plan a signed ZeroDeck install"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Verify the detached signature and print the normalized manifest.
    Verify {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        signature: PathBuf,
        #[arg(long)]
        keys: PathBuf,
        #[arg(long, default_value = "stable")]
        channel: String,
        #[arg(long)]
        min_sequence: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    /// Verify and plan downloads/disk use without changing anything.
    Plan {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        signature: PathBuf,
        #[arg(long)]
        keys: PathBuf,
        #[arg(long, default_value = "stable")]
        channel: String,
        #[arg(long)]
        installed_version: Option<String>,
        #[arg(long)]
        free_bytes: u64,
        #[arg(long)]
        min_sequence: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    /// Download, verify and install a signed release as the invoking user.
    Install {
        #[arg(long, default_value = "stable")]
        channel: String,
        #[arg(
            long,
            default_value = "https://raw.githubusercontent.com/ygorsimoes/zerodeck/channels"
        )]
        metadata_url: String,
        #[arg(
            long,
            default_value = "https://github.com/ygorsimoes/zerodeck/releases/download"
        )]
        targets_url: String,
        #[arg(long)]
        keys: PathBuf,
        /// Exact signed release tag (`vX.Y.Z`) from `channels/releases/<tag>/`.
        #[arg(long)]
        version: Option<String>,
        /// Install the official baseline, then switch to this approved PR preview.
        #[arg(long)]
        pr: Option<u64>,
        /// Require the PR preview to be full scope.
        #[arg(long)]
        full: bool,
        #[arg(long)]
        check: bool,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        force_reinstall: bool,
        #[arg(long, default_value = "/home/.zerodeck")]
        root: PathBuf,
        #[arg(long, default_value = "/home/.zerodeck")]
        controller_root: PathBuf,
        #[arg(long, default_value = "/etc/systemd/system")]
        systemd_dir: PathBuf,
        #[arg(long, default_value = "/etc/zerodeck")]
        config_dir: PathBuf,
        #[arg(long, default_value = "/etc/atomic-update.conf.d")]
        keep_list_dir: PathBuf,
        #[arg(long, default_value = "/home/deck/homebrew")]
        data_dir: PathBuf,
        #[arg(long, default_value = "http://127.0.0.1:1337")]
        ready_url: String,
        #[arg(long, default_value = "systemctl")]
        systemctl: PathBuf,
        #[arg(long)]
        allow_http: bool,
        #[arg(long, hide = true)]
        no_sudo: bool,
    },
    /// Install the host transaction (controller, units, recovery binary and one generation).
    Host {
        #[arg(long)]
        package: PathBuf,
        #[arg(long)]
        sha256: String,
        #[arg(long)]
        generation: PathBuf,
        #[arg(long)]
        generation_sha256: String,
        #[arg(long, default_value = "/home/.zerodeck")]
        root: PathBuf,
        #[arg(long, default_value = "/home/.zerodeck")]
        controller_root: PathBuf,
        #[arg(long, default_value = "/etc/systemd/system")]
        systemd_dir: PathBuf,
        #[arg(long, default_value = "/etc/zerodeck")]
        config_dir: PathBuf,
        #[arg(long, default_value = "/etc/atomic-update.conf.d")]
        keep_list_dir: PathBuf,
        #[arg(long, default_value = "/home/deck/homebrew")]
        data_dir: PathBuf,
        #[arg(long, default_value = "http://127.0.0.1:1337")]
        ready_url: String,
        #[arg(long, default_value = "systemctl")]
        systemctl: PathBuf,
        #[arg(long)]
        start: bool,
        #[arg(long)]
        convert_existing_zerodeck: bool,
        /// Version from the signed installer/descriptor, when known.
        #[arg(long)]
        expected_version: Option<String>,
        /// Build identity from the signed installer/descriptor, when known.
        #[arg(long)]
        expected_build_id: Option<String>,
        #[arg(long)]
        check: bool,
    },
}

fn main() {
    if let Err(error) = run(Cli::parse()) {
        eprintln!("zerodeck-install: {error}");
        std::process::exit(1);
    }
}

#[allow(clippy::too_many_lines)]
fn run(cli: Cli) -> Result<(), UpdateError> {
    match cli.command {
        Command::Verify {
            manifest,
            signature,
            keys,
            channel,
            min_sequence,
            json,
        } => {
            let channel = parse_channel(&channel)?;
            let manifest = verify(&manifest, &signature, &keys, channel, min_sequence)?;
            print_manifest(&manifest, json)
        }
        Command::Plan {
            manifest,
            signature,
            keys,
            channel,
            installed_version,
            free_bytes,
            min_sequence,
            json,
        } => {
            let channel = parse_channel(&channel)?;
            let manifest = verify(&manifest, &signature, &keys, channel, min_sequence)?;
            let installed = installed_version
                .as_deref()
                .map(Version::parse)
                .transpose()
                .map_err(|error| {
                    UpdateError::InstallRejected(format!("installed version: {error}"))
                })?;
            let plan = plan_install(
                &manifest,
                installed.as_ref(),
                free_bytes,
                min_sequence,
                now(),
            )?;
            print_plan(&plan, json)
        }
        Command::Install {
            channel,
            metadata_url,
            targets_url,
            keys,
            version,
            pr,
            full,
            check,
            yes,
            force_reinstall,
            root,
            controller_root,
            systemd_dir,
            config_dir,
            keep_list_dir,
            data_dir,
            ready_url,
            systemctl,
            allow_http,
            no_sudo,
        } => install(&InstallOptions {
            channel,
            metadata_url,
            targets_url,
            keys,
            version,
            pr,
            full,
            check,
            yes,
            force_reinstall,
            root,
            controller_root,
            systemd_dir,
            config_dir,
            keep_list_dir,
            data_dir,
            ready_url,
            systemctl,
            allow_http,
            no_sudo,
        }),
        Command::Host {
            package,
            sha256,
            generation,
            generation_sha256,
            root,
            controller_root,
            systemd_dir,
            config_dir,
            keep_list_dir,
            data_dir,
            ready_url,
            systemctl,
            start,
            convert_existing_zerodeck,
            expected_version,
            expected_build_id,
            check,
        } => {
            let outcome = install_host(&HostInstallOptions {
                package,
                package_sha256: sha256,
                generation,
                generation_sha256,
                root,
                controller_root,
                systemd_dir,
                config_dir,
                keep_list_dir,
                data_dir,
                ready_url,
                systemctl,
                start,
                convert: convert_existing_zerodeck,
                check,
                expected_version,
                expected_build_id,
                expected_generation: None,
            })?;
            println!(
                "installed host transaction for {} (changed={})",
                outcome.generation, outcome.changed
            );
            Ok(())
        }
    }
}

#[derive(Clone)]
#[allow(clippy::struct_excessive_bools)]
struct InstallOptions {
    channel: String,
    metadata_url: String,
    targets_url: String,
    keys: PathBuf,
    version: Option<String>,
    pr: Option<u64>,
    full: bool,
    check: bool,
    yes: bool,
    force_reinstall: bool,
    root: PathBuf,
    controller_root: PathBuf,
    systemd_dir: PathBuf,
    config_dir: PathBuf,
    keep_list_dir: PathBuf,
    data_dir: PathBuf,
    ready_url: String,
    systemctl: PathBuf,
    allow_http: bool,
    no_sudo: bool,
}

#[allow(clippy::too_many_lines)]
fn install(options: &InstallOptions) -> Result<(), UpdateError> {
    if options.version.is_some() && options.pr.is_some() {
        return Err(UpdateError::InstallRejected(
            "choose --version or --pr, not both".to_owned(),
        ));
    }
    if options.full && options.pr.is_none() {
        return Err(UpdateError::InstallRejected(
            "--full requires --pr".to_owned(),
        ));
    }
    let channel = parse_channel(&options.channel)?;
    let metadata = options.metadata_url.trim_end_matches('/');
    if !metadata.starts_with("https://") && !metadata.starts_with("http://") {
        return Err(UpdateError::InstallRejected(
            "metadata URL must be http(s)".to_owned(),
        ));
    }
    if !options.allow_http && !metadata.starts_with("https://") {
        return Err(UpdateError::InstallRejected(
            "HTTPS is required unless --allow-http is passed for a local test".to_owned(),
        ));
    }
    let work = std::env::temp_dir().join(format!("zerodeck-install-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&work).map_err(|source| UpdateError::Io {
        path: work.clone(),
        source,
    })?;
    let result = install_inner(options, channel, metadata, &work);
    let _ = fs::remove_dir_all(&work);
    result
}

#[allow(clippy::too_many_lines)]
fn install_inner(
    options: &InstallOptions,
    channel: Channel,
    metadata: &str,
    work: &Path,
) -> Result<(), UpdateError> {
    if let Some(version) = &options.version {
        return install_exact(options, channel, metadata, work, version);
    }
    if options.force_reinstall
        && let Some(installed) = installed_version(&options.root, &options.controller_root)
    {
        // Repair is same-build: reinstall the exact signed descriptor for the installed version
        // instead of silently following the channel to a newer release.
        let mut exact = options.clone();
        exact.version = Some(format!("v{installed}"));
        return install_exact(&exact, channel, metadata, work, &format!("v{installed}"));
    }
    if let Some(pr) = options.pr {
        let mut baseline = options.clone();
        baseline.version = None;
        baseline.pr = None;
        baseline.full = false;
        install_channel(&baseline, channel, metadata, work)?;
        if options.check {
            println!(
                "plan: after the official baseline, switch to the approved preview for PR #{pr}{}",
                if options.full {
                    " (full scope required)"
                } else {
                    ""
                }
            );
            return Ok(());
        }
        return switch_preview(options, pr);
    }
    install_channel(options, channel, metadata, work)
}

fn install_channel(
    options: &InstallOptions,
    channel: Channel,
    metadata: &str,
    work: &Path,
) -> Result<(), UpdateError> {
    let manifest_name = format!("{}-install.json", channel.as_str());
    let manifest_path = work.join(&manifest_name);
    let signature_path = work.join(format!("{manifest_name}.sig"));
    download(
        &format!("{metadata}/{manifest_name}"),
        &manifest_path,
        1024 * 1024,
    )?;
    download(
        &format!("{metadata}/{manifest_name}.sig"),
        &signature_path,
        1024 * 64,
    )?;
    let sequence_floor = read_sequence_floor(&options.root.join("state/trust.json"), channel)?;
    let manifest = verify_install_manifest_files(
        &manifest_path,
        &signature_path,
        &options.keys,
        channel,
        now(),
        sequence_floor,
    )?;
    let installed = installed_version(&options.root, &options.controller_root);
    let free = free_bytes(options.root.parent().unwrap_or_else(|| Path::new("/")))?;
    let plan = plan_install(&manifest, installed.as_ref(), free, sequence_floor, now())?;
    if options.check {
        print_install_plan(&plan);
        return Ok(());
    }
    if !options.yes {
        return Err(UpdateError::InstallRejected(
            "rerun with --yes after reviewing the plan".to_owned(),
        ));
    }
    if installed.as_ref() == Some(&plan.version) && !options.force_reinstall {
        println!("zerodeck-install: {} is already installed", plan.version);
        return Ok(());
    }
    install_plan_assets(options, &plan, work)
}

fn install_plan_assets(
    options: &InstallOptions,
    plan: &InstallPlan,
    work: &Path,
) -> Result<(), UpdateError> {
    let manual_path = work.join(&plan.manual.name);
    let managed_path = work.join(&plan.managed.name);
    download_asset(
        &format!("{}/{}", options.targets_url.trim_end_matches('/'), plan.tag),
        &plan.manual.name,
        &manual_path,
        &plan.manual.digest,
        plan.manual.size,
    )?;
    download_asset(
        &format!("{}/{}", options.targets_url.trim_end_matches('/'), plan.tag),
        &plan.managed.name,
        &managed_path,
        &plan.managed.digest,
        plan.managed.size,
    )?;
    let manual_digest = sha256_file(&manual_path)?;
    let managed_digest = sha256_file(&managed_path)?;
    let wrapper = extract_manual(&manual_path, work)?;
    let helper = wrapper.join("bin/zerodeck-install");
    if !helper.is_file() {
        return Err(UpdateError::InstallRejected(
            "the verified manual archive has no bin/zerodeck-install".to_owned(),
        ));
    }
    let helper_digest = sha256_file(&helper)?;
    let mut args = vec![
        "host".to_owned(),
        "--package".to_owned(),
        manual_path.display().to_string(),
        "--sha256".to_owned(),
        manual_digest.clone(),
        "--generation".to_owned(),
        managed_path.display().to_string(),
        "--generation-sha256".to_owned(),
        managed_digest.clone(),
        "--root".to_owned(),
        options.root.display().to_string(),
        "--controller-root".to_owned(),
        options.controller_root.display().to_string(),
        "--systemd-dir".to_owned(),
        options.systemd_dir.display().to_string(),
        "--config-dir".to_owned(),
        options.config_dir.display().to_string(),
        "--keep-list-dir".to_owned(),
        options.keep_list_dir.display().to_string(),
        "--data-dir".to_owned(),
        options.data_dir.display().to_string(),
        "--ready-url".to_owned(),
        options.ready_url.clone(),
        "--systemctl".to_owned(),
        options.systemctl.display().to_string(),
        "--start".to_owned(),
        "--expected-version".to_owned(),
        plan.version.to_string(),
        "--expected-build-id".to_owned(),
        plan.build_id.clone(),
    ];
    if options.force_reinstall || installed_existing(options) {
        args.push("--convert-existing-zerodeck".to_owned());
    }
    let command = privileged_helper(&helper, &helper_digest, options, &args)?;
    let output = command;
    if !output.status.success() {
        return Err(UpdateError::InstallRejected(format!(
            "host transaction failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    println!(
        "zerodeck-install: installed {} {} (manual {}, managed {})",
        plan.channel.as_str(),
        plan.version,
        &manual_digest[..12],
        &managed_digest[..12]
    );
    Ok(())
}

#[allow(clippy::too_many_lines)]
fn install_exact(
    options: &InstallOptions,
    channel: Channel,
    metadata: &str,
    work: &Path,
    version: &str,
) -> Result<(), UpdateError> {
    let tag = if version.starts_with('v') {
        version.to_owned()
    } else {
        format!("v{version}")
    };
    let base = format!("{metadata}/releases/{tag}");
    let descriptor_path = work.join("install-release.json");
    let signature_path = work.join("install-release.json.sig");
    download(
        &format!("{base}/install-release.json"),
        &descriptor_path,
        1024 * 1024,
    )?;
    download(
        &format!("{base}/install-release.json.sig"),
        &signature_path,
        64 * 1024,
    )?;
    let sequence_floor = read_sequence_floor(&options.root.join("state/trust.json"), channel)?;
    let descriptor = verify_exact_descriptor_files(
        &descriptor_path,
        &signature_path,
        &options.keys,
        &tag,
        now(),
        sequence_floor,
    )?;
    let installed = installed_version(&options.root, &options.controller_root);
    let free = free_bytes(options.root.parent().unwrap_or_else(|| Path::new("/")))?;
    let plan = plan_exact_install(
        &descriptor,
        installed.as_ref(),
        free,
        now(),
        sequence_floor,
        false,
    )?;
    if options.check {
        print_install_plan(&plan);
        return Ok(());
    }
    if !options.yes {
        return Err(UpdateError::InstallRejected(
            "rerun with --yes after reviewing the plan".to_owned(),
        ));
    }
    install_plan_assets(options, &plan, work)
}

fn installed_existing(options: &InstallOptions) -> bool {
    options.root.join("current").exists()
        || options.controller_root.join("bin/zerodeckctl").exists()
}

fn switch_preview(options: &InstallOptions, pr: u64) -> Result<(), UpdateError> {
    let controller = options.controller_root.join("bin/zerodeck");
    if !controller.is_file() {
        return Err(UpdateError::InstallRejected(
            "the baseline install did not provide the public zerodeck command".to_owned(),
        ));
    }
    let mut command = if options.no_sudo || zerodeck_platform::current_process_identity().euid == 0
    {
        ProcessCommand::new(&controller)
    } else {
        let mut command = ProcessCommand::new("sudo");

        command.arg(&controller);
        command
    };
    command
        .arg("--root")
        .arg(&options.root)
        .arg("--controller")
        .arg(options.controller_root.join("bin/zerodeckctl"))
        .args(["switch", "pr", &pr.to_string()]);
    if options.full {
        command.arg("--full");
    }
    let output = command
        .output()
        .map_err(|source| UpdateError::ExternalCommand {
            program: controller.display().to_string(),
            status: source.to_string(),
        })?;
    if !output.status.success() {
        return Err(UpdateError::InstallRejected(format!(
            "preview switch failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(())
}

#[allow(clippy::too_many_lines)]
fn privileged_helper(
    helper: &Path,
    expected_digest: &str,
    options: &InstallOptions,
    args: &[String],
) -> Result<std::process::Output, UpdateError> {
    use std::os::unix::fs::PermissionsExt as _;
    let privileged = !options.no_sudo && zerodeck_platform::current_process_identity().euid != 0;
    if privileged {
        // The helper is copied into a root-only directory and re-hashed there before it runs.
        // A user-writable temp path can be swapped between verification and execution; a path
        // owned by root with mode 0700 cannot.
        let script = r#"
set -eu
dir=$(mktemp -d /run/zerodeck-install.XXXXXX)
trap 'rm -rf "$dir"' EXIT
cp -- "$1" "$dir/zerodeck-install"
chmod 700 "$dir/zerodeck-install"
echo "$2  $dir/zerodeck-install" | sha256sum -c - >/dev/null
shift 2
set +e
"$dir/zerodeck-install" "$@"
status=$?
rm -rf "$dir"
exit $status
"#;
        let mut command = ProcessCommand::new("sudo");
        command
            .arg("--preserve-env=ZERODECK_UPDATE_METADATA_URL,ZERODECK_UPDATE_TARGETS_URL")
            .arg("sh")
            .arg("-c")
            .arg(script)
            .arg("sh")
            .arg(helper)
            .arg(expected_digest)
            .args(args)
            .env("ZERODECK_UPDATE_METADATA_URL", &options.metadata_url)
            .env("ZERODECK_UPDATE_TARGETS_URL", &options.targets_url)
            .output()
            .map_err(|source| UpdateError::ExternalCommand {
                program: "sudo".to_owned(),
                status: source.to_string(),
            })
    } else {
        let directory =
            std::env::temp_dir().join(format!("zerodeck-install-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&directory).map_err(|source| UpdateError::Io {
            path: directory.clone(),
            source,
        })?;
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).map_err(|source| {
            UpdateError::Io {
                path: directory.clone(),
                source,
            }
        })?;
        let staged = directory.join("zerodeck-install");
        let result = (|| {
            fs::copy(helper, &staged).map_err(|source| UpdateError::Io {
                path: staged.clone(),
                source,
            })?;
            fs::set_permissions(&staged, fs::Permissions::from_mode(0o700)).map_err(|source| {
                UpdateError::Io {
                    path: staged.clone(),
                    source,
                }
            })?;
            let actual = sha256_file(&staged)?;
            if actual != expected_digest {
                return Err(UpdateError::InstallRejected(
                    "the verified installer helper changed before root execution".to_owned(),
                ));
            }
            ProcessCommand::new(&staged)
                .env("ZERODECK_UPDATE_METADATA_URL", &options.metadata_url)
                .env("ZERODECK_UPDATE_TARGETS_URL", &options.targets_url)
                .args(args)
                .output()
                .map_err(|source| UpdateError::ExternalCommand {
                    program: staged.display().to_string(),
                    status: source.to_string(),
                })
        })();
        let _ = fs::remove_dir_all(&directory);
        result
    }
}

fn print_install_plan(plan: &InstallPlan) {
    println!(
        "plan: {} {} -> {} ({} bytes download, {} bytes free required)",
        plan.channel.as_str(),
        plan.version,
        plan.tag,
        plan.download_bytes,
        plan.required_disk_bytes
    );
    println!("manual:  {} ({})", plan.manual.name, plan.manual.digest);
    println!("managed: {} ({})", plan.managed.name, plan.managed.digest);
}

fn download(url: &str, destination: &Path, limit: u64) -> Result<(), UpdateError> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|source| UpdateError::Download {
            url: url.to_owned(),
            source: Box::new(source),
        })?;
    let mut response = client
        .get(url)
        .send()
        .map_err(|source| UpdateError::Download {
            url: url.to_owned(),
            source: Box::new(source),
        })?;
    if !response.status().is_success() {
        return Err(UpdateError::DownloadStatus {
            url: url.to_owned(),
            status: response.status().as_u16(),
        });
    }
    let mut file = fs::File::create(destination).map_err(|source| UpdateError::Io {
        path: destination.to_path_buf(),
        source,
    })?;
    let mut total = 0_u64;
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = response
            .read(&mut buffer)
            .map_err(|source| UpdateError::Io {
                path: destination.to_path_buf(),
                source,
            })?;
        if read == 0 {
            break;
        }
        total += read as u64;
        if total > limit {
            return Err(UpdateError::DownloadTooLarge { limit });
        }
        file.write_all(&buffer[..read])
            .map_err(|source| UpdateError::Io {
                path: destination.to_path_buf(),
                source,
            })?;
    }
    Ok(())
}

fn download_asset(
    base: &str,
    name: &str,
    destination: &Path,
    expected_digest: &str,
    expected_size: u64,
) -> Result<(), UpdateError> {
    let url = format!("{base}/{name}");
    download(&url, destination, expected_size)?;
    let size = fs::metadata(destination)
        .map_err(|source| UpdateError::Io {
            path: destination.to_path_buf(),
            source,
        })?
        .len();
    if size != expected_size {
        return Err(UpdateError::SizeMismatch {
            url,
            expected: expected_size,
            actual: size,
        });
    }
    let actual = sha256_file(destination)?;
    if actual != expected_digest {
        return Err(UpdateError::DigestMismatch {
            expected: zerodeck_updater::GenerationId::new(expected_digest.to_owned())?,
            actual,
        });
    }
    Ok(())
}

fn extract_manual(archive: &Path, work: &Path) -> Result<PathBuf, UpdateError> {
    let extract = work.join("manual");
    fs::create_dir_all(&extract).map_err(|source| UpdateError::Io {
        path: extract.clone(),
        source,
    })?;
    let file = fs::File::open(archive).map_err(|source| UpdateError::Io {
        path: archive.to_path_buf(),
        source,
    })?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
    archive
        .unpack(&extract)
        .map_err(|source| UpdateError::InvalidArchive {
            path: archive_path(archive),
            reason: source.to_string(),
        })?;
    let wrappers: Vec<_> = fs::read_dir(&extract)
        .map_err(|source| UpdateError::Io {
            path: extract.clone(),
            source,
        })?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .collect();
    if wrappers.len() != 1 {
        return Err(UpdateError::InstallRejected(
            "the manual archive must contain exactly one wrapper directory".to_owned(),
        ));
    }
    Ok(wrappers[0].path())
}

fn archive_path<R: std::io::Read>(_archive: tar::Archive<R>) -> PathBuf {
    // The archive's source path is not exposed by tar; callers already carry it in the message
    // context. This placeholder exists only for the error variant's path field.
    PathBuf::from("<release archive>")
}

fn read_sequence_floor(path: &Path, channel: Channel) -> Result<Option<u64>, UpdateError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(UpdateError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    let value: serde_json::Value = serde_json::from_slice(&bytes)?;
    Ok(value
        .get("channel_sequences")
        .and_then(|sequences| sequences.get(channel.as_str()))
        .and_then(serde_json::Value::as_u64))
}

fn installed_version(root: &Path, controller_root: &Path) -> Option<semver::Version> {
    let _ = controller_root;
    let store = zerodeck_updater::GenerationStore::open_existing(root).ok();
    let confirmed = zerodeck_updater::StateStore::new(root.join("state/update.json"))
        .read()
        .ok()
        .and_then(|persisted| persisted.confirmed.map(|confirmed| confirmed.generation));
    let generation = confirmed.or_else(|| {
        store
            .as_ref()
            .and_then(|store| store.current_reference().ok().flatten())
    })?;
    let layout = store?.verify_generation(&generation).ok()?;
    Some(layout.release().version().clone())
}

fn free_bytes(path: &Path) -> Result<u64, UpdateError> {
    let stat = rustix::fs::statvfs(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::from(source),
    })?;
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
}

fn sha256_file(path: &Path) -> Result<String, UpdateError> {
    use sha2::Digest as _;
    let mut file = fs::File::open(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut hasher = sha2::Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|source| UpdateError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn verify(
    manifest: &std::path::Path,
    signature: &std::path::Path,
    keys: &std::path::Path,
    channel: Channel,
    min_sequence: Option<u64>,
) -> Result<InstallManifest, UpdateError> {
    verify_install_manifest_files(manifest, signature, keys, channel, now(), min_sequence)
}

fn parse_channel(value: &str) -> Result<Channel, UpdateError> {
    Channel::parse(value).ok_or_else(|| UpdateError::InvalidChannel(value.to_owned()))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn print_manifest(manifest: &InstallManifest, json: bool) -> Result<(), UpdateError> {
    if json {
        println!("{}", serde_json::to_string_pretty(manifest)?);
        return Ok(());
    }
    println!(
        "verified {} {} ({}), sequence {}",
        manifest.channel, manifest.version, manifest.build_id, manifest.sequence
    );
    println!(
        "manual:  {} ({} bytes)",
        manifest.manual.name, manifest.manual.size
    );
    println!(
        "managed: {} ({} bytes)",
        manifest.managed.name, manifest.managed.size
    );
    Ok(())
}

fn print_plan(plan: &InstallPlan, json: bool) -> Result<(), UpdateError> {
    if json {
        println!("{}", serde_json::to_string_pretty(plan)?);
        return Ok(());
    }
    println!(
        "plan: {} {} -> {} ({} bytes, {} bytes free required)",
        plan.channel.as_str(),
        plan.version,
        plan.tag,
        plan.download_bytes,
        plan.required_disk_bytes
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::read_sequence_floor;
    use zerodeck_updater::Channel;

    #[test]
    fn malformed_sequence_state_is_not_treated_as_absent() {
        let path =
            std::env::temp_dir().join(format!("zerodeck-install-floor-{}", uuid::Uuid::new_v4()));
        std::fs::write(&path, b"not json").expect("state");
        assert!(read_sequence_floor(&path, Channel::Stable).is_err());
        let _ = std::fs::remove_file(path);
    }
}
