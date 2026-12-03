//! Bounded install-manifest verification for the Steam Deck installer.
//!
//! This binary is shipped as an immutable release asset and verified by `install.sh` before it is
//! executed. It never downloads, extracts or mutates.

#![forbid(unsafe_code)]
#![cfg(unix)]

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use clap::{Parser, Subcommand};
use semver::Version;
use zerodeck_updater::{
    Channel, InstallManifest, InstallPlan, UpdateError, plan_install, verify_install_manifest_files,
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
}

fn main() {
    if let Err(error) = run(Cli::parse()) {
        eprintln!("zerodeck-install: {error}");
        std::process::exit(1);
    }
}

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
    }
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
