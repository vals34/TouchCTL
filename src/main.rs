//! TouchCTL — Wrapper around scrcpy for low-latency gaming with key mapping.
//!
//! This version launches scrcpy with optimized flags and manages mapping profiles.
//! Actual touch injection can be extended later via scrcpy control socket or adb.

use anyhow::{Context, Result};
use clap::Parser;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[derive(Parser, Debug)]
#[command(name = "touchctl", about = "TouchCTL wrapper — low latency Android gaming with keyboard/mouse")]
struct Cli {
    /// Skip first-run setup
    #[arg(long)]
    skip_setup: bool,

    /// Mapping profile JSON path
    #[arg(long)]
    profile: Option<PathBuf>,

    /// Max size (e.g. 1280)
    #[arg(long, default_value = "1280")]
    max_size: String,

    /// Bitrate in Mbps (e.g. 8)
    #[arg(long, default_value = "8")]
    bitrate: String,

    /// Max FPS
    #[arg(long, default_value = "60")]
    max_fps: String,

    /// Stay awake
    #[arg(long)]
    stay_awake: bool,

    /// No audio
    #[arg(long, default_value = "true")]
    no_audio: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct MappingProfile {
    name: String,
    bindings: Vec<KeyBinding>,
}

#[derive(Debug, Serialize, Deserialize)]
struct KeyBinding {
    key: String,
    x: f32,
    y: f32,
    action: String,
}

fn config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("touchctl")
}

fn config_exists() -> bool {
    config_dir().exists()
}

fn first_run_setup() -> Result<()> {
    println!("=== TouchCTL First-run Setup ===");
    println!("Checking dependencies...");

    let adb_ok = Command::new("adb").arg("version").output().is_ok();
    let scrcpy_ok = Command::new("scrcpy").arg("--version").output().is_ok();

    println!("ADB: {}", if adb_ok { "OK" } else { "MISSING — install it" });
    println!("scrcpy: {}", if scrcpy_ok { "OK" } else { "MISSING — install it" });

    if !adb_ok || !scrcpy_ok {
        println!("\nInstall missing tools and re-run.");
        return Ok(());
    }

    let devices = Command::new("adb").arg("devices").output()?;
    let devices_out = String::from_utf8_lossy(&devices.stdout);
    println!("\nConnected devices:\n{}", devices_out);

    let profile = MappingProfile {
        name: "freefire_default".into(),
        bindings: vec![
            KeyBinding { key: "w".into(), x: 0.20, y: 0.75, action: "hold".into() },
            KeyBinding { key: "a".into(), x: 0.15, y: 0.80, action: "hold".into() },
            KeyBinding { key: "s".into(), x: 0.20, y: 0.85, action: "hold".into() },
            KeyBinding { key: "d".into(), x: 0.25, y: 0.80, action: "hold".into() },
            KeyBinding { key: "space".into(), x: 0.85, y: 0.75, action: "tap".into() },
            KeyBinding { key: "mouse_left".into(), x: 0.70, y: 0.50, action: "aim".into() },
        ],
    };

    let dir = config_dir();
    fs::create_dir_all(&dir)?;
    let path = dir.join("freefire_default.json");
    fs::write(&path, serde_json::to_string_pretty(&profile)?)?;
    println!("\nDefault profile created: {}", path.display());
    println!("Edit the JSON to adjust touch positions (0.0–1.0 relative).");
    Ok(())
}

fn load_profile(path: &PathBuf) -> Result<MappingProfile> {
    let data = fs::read_to_string(path).context("Failed to read profile")?;
    Ok(serde_json::from_str(&data)?)
}

fn launch_scrcpy(cli: &Cli) -> Result<()> {
    let mut cmd = Command::new("scrcpy");
    cmd.arg(format!("--max-size={}", cli.max_size))
       .arg(format!("--video-bit-rate={}M", cli.bitrate))
       .arg(format!("--max-fps={}", cli.max_fps))
       .arg("--no-audio")
       .arg("--stay-awake")
       .arg("--disable-screensaver")
       .arg("--window-title=TouchCTL");

    println!("Launching scrcpy with low-latency options...");
    println!("Command: {:?}", cmd);

    let status = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .context("Failed to start scrcpy. Is it installed and in PATH?")?;

    if !status.success() {
        anyhow::bail!("scrcpy exited with error");
    }
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    if !cli.skip_setup && !config_exists() {
        first_run_setup()?;
    }

    let profile_path = cli.profile.clone().unwrap_or_else(|| {
        config_dir().join("freefire_default.json")
    });

    if profile_path.exists() {
        match load_profile(&profile_path) {
            Ok(p) => {
                println!("Loaded profile: {} ({} bindings)", p.name, p.bindings.len());
                println!("Mapping is currently config-only. Touch injection via control socket is planned.");
            }
            Err(e) => eprintln!("Warning: could not load profile: {}", e),
        }
    } else {
        println!("No profile found. Run without --skip-setup to create one.");
    }

    launch_scrcpy(&cli)?;
    Ok(())
}
