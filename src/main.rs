//! TouchCTL — Low-latency key mapping for Android games
//!
//! First-run setup + mapping configuration + scrcpy launcher.

use anyhow::Result;
use clap::Parser;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "touchctl", about = "TouchCTL — Play Android games with keyboard & mouse")]
struct Cli {
    /// Skip first-run setup
    #[arg(long)]
    skip_setup: bool,

    /// Path to mapping profile JSON
    #[arg(long)]
    profile: Option<PathBuf>,
}

#[derive(Debug, Serialize, Deserialize)]
struct MappingProfile {
    name: String,
    // Example: keys that map to absolute screen positions (0.0-1.0)
    bindings: Vec<KeyBinding>,
}

#[derive(Debug, Serialize, Deserialize)]
struct KeyBinding {
    key: String,
    x: f32,
    y: f32,
    action: String, // "tap", "hold", "swipe", "joystick", ...
}

fn first_run_setup() -> Result<()> {
    println!("=== TouchCTL First-run Setup ===");
    println!("1. Make sure ADB is installed and your phone is connected (USB debugging ON).");
    println!("2. Install scrcpy if not already present.");
    println!("3. We will create a default mapping profile for Free Fire / similar games.");
    println!();
    println!("Press Enter to continue…");
    let mut input = String::new();
    std::io::stdin().read_line(&mut input)?;

    // Create a sample profile
    let profile = MappingProfile {
        name: "freefire_default".into(),
        bindings: vec![
            KeyBinding { key: "w".into(), x: 0.2, y: 0.75, action: "hold".into() },
            KeyBinding { key: "a".into(), x: 0.15, y: 0.80, action: "hold".into() },
            KeyBinding { key: "s".into(), x: 0.2, y: 0.85, action: "hold".into() },
            KeyBinding { key: "d".into(), x: 0.25, y: 0.80, action: "hold".into() },
            KeyBinding { key: "space".into(), x: 0.85, y: 0.75, action: "tap".into() },
            KeyBinding { key: "mouse_left".into(), x: 0.7, y: 0.5, action: "aim".into() },
        ],
    };

    let config_dir = dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("touchctl");
    fs::create_dir_all(&config_dir)?;
    let profile_path = config_dir.join("freefire_default.json");
    fs::write(&profile_path, serde_json::to_string_pretty(&profile)?)?;
    println!("Default profile written to: {}", profile_path.display());

    println!("\nSetup complete. You can now launch with a profile.");
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    if !cli.skip_setup && !config_exists() {
        first_run_setup()?;
    }

    println!("TouchCTL ready.");
    println!("Next steps:");
    println!("  - Load a mapping profile");
    println!("  - Launch scrcpy with low-latency options");
    println!("  - Inject mapped touch events");

    // TODO: full implementation of scrcpy protocol client or wrapper
    // TODO: real-time input capture + touch injection
    // TODO: latency measurement & optimization

    Ok(())
}

fn config_exists() -> bool {
    dirs::config_dir()
        .map(|p| p.join("touchctl").exists())
        .unwrap_or(false)
}
