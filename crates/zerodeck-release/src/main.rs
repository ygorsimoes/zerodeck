//! `zerodeck-release` entry point. Development and CI only.

#![forbid(unsafe_code)]

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use clap::{Parser, Subcommand};
use zerodeck_release::{Predicate, PredicateInput, Profile};

#[derive(Debug, Parser)]
#[command(
    name = "zerodeck-release",
    version,
    about = "ZeroDeck release, channel, qualification and preview tooling"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Build the signed-predicate input for one exact release.
    Qualify {
        /// Directory holding the exact release assets.
        #[arg(long)]
        dist: PathBuf,
        /// Release tag, for example v0.2.0.
        #[arg(long)]
        tag: String,
        /// Qualification profile.
        #[arg(long, value_parser = ["pr", "full"])]
        profile: String,
        /// Source commit.
        #[arg(long)]
        source_sha: String,
        /// Source ref, normally refs/tags/<tag>.
        #[arg(long)]
        source_ref: String,
        /// GitHub release or draft id.
        #[arg(long, default_value = "")]
        release_id: String,
        /// GitHub Actions workflow run id.
        #[arg(long)]
        run_id: u64,
        /// GitHub Actions workflow run attempt.
        #[arg(long, default_value_t = 1)]
        run_attempt: u32,
        /// Scenario that passed; repeat for each scenario.
        #[arg(long, required = true)]
        scenario: Vec<String>,
        /// Completion time in Unix seconds (default: now).
        #[arg(long)]
        completed_at: Option<u64>,
        /// Predicate output file.
        #[arg(long)]
        output: PathBuf,
    },
}

fn main() {
    if let Err(error) = run(Cli::parse()) {
        eprintln!("zerodeck-release: {error}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    match cli.command {
        Command::Qualify {
            dist,
            tag,
            profile,
            source_sha,
            source_ref,
            release_id,
            run_id,
            run_attempt,
            scenario,
            completed_at,
            output,
        } => {
            let profile = Profile::parse(&profile)
                .ok_or_else(|| zerodeck_release::Error::InvalidProfile(profile.clone()))?;
            let predicate = Predicate::build(PredicateInput {
                dist,
                tag,
                profile,
                source_sha,
                source_ref,
                release_id,
                run_id,
                run_attempt,
                scenarios: scenario,
                completed_at: completed_at.unwrap_or_else(now),
            })?;
            fs::write(&output, predicate.to_json()?).map_err(|source| {
                zerodeck_release::Error::WritePredicate {
                    path: output.clone(),
                    source,
                }
            })?;
            println!("wrote {}", output.display());
        }
    }
    Ok(())
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}
