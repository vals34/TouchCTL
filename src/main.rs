//! TouchCTL — low-latency keyboard/mouse mapping for Android games.
//!
//! Launches scrcpy for the picture, then injects touches from a JSON
//! profile: taps, real holds, a combined WASD joystick, and mouse-look.
//! Prefers the scrcpy control socket (`INJECT_TOUCH_EVENT`); falls back
//! to `adb shell input` when no socket is available.

mod coords;
mod inject;
mod keys;
mod mapper;
mod profile;
mod protocol;

use anyhow::{Context, Result};
use clap::Parser;
use coords::{parse_screen_spec, query_screen, Screen};
use device_query::{DeviceQuery, DeviceState, Keycode};
use inject::{select_backend, Injector};
use keys::{bits_down, parse_input};
use mapper::Mapper;
use profile::{normalize_key, MappingProfile};
use std::collections::HashSet;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Parser, Debug)]
#[command(
    name = "touchctl",
    about = "TouchCTL — play Android games with a keyboard and mouse"
)]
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

    /// Keep the Android device awake while scrcpy runs
    #[arg(long)]
    stay_awake: bool,

    /// Enable scrcpy audio (audio is off by default for lower latency)
    #[arg(long)]
    audio: bool,

    /// Interactive mode: type a key name, print pixel coords, inject a pulse
    #[arg(long)]
    test: bool,

    /// Run the mapper without launching scrcpy
    #[arg(long)]
    no_scrcpy: bool,

    /// Leave scrcpy's own keyboard/mouse control enabled (off by default
    /// so mapped keys are not also typed into the device)
    #[arg(long)]
    scrcpy_control: bool,

    /// Force the adb `input` backend (skip the scrcpy control socket)
    #[arg(long)]
    adb_only: bool,

    /// Connect to an existing scrcpy control socket on 127.0.0.1:PORT
    #[arg(long)]
    control_port: Option<u16>,

    /// Skip the dummy-byte + device-name handshake on --control-port
    #[arg(long)]
    no_handshake: bool,

    /// Override screen size (e.g. 2400x1080), skip `adb shell wm size`
    #[arg(long)]
    screen: Option<String>,

    /// Override profile aim sensitivity (mouse pixels → touch pixels)
    #[arg(long)]
    aim_sensitivity: Option<f32>,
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

    println!(
        "ADB: {}",
        if adb_ok {
            "OK"
        } else {
            "MISSING — install Android platform-tools"
        }
    );
    println!(
        "scrcpy: {}",
        if scrcpy_ok {
            "OK"
        } else {
            "MISSING — install it (optional for --no-scrcpy / --test)"
        }
    );

    if adb_ok {
        if let Ok(devices) = Command::new("adb").arg("devices").output() {
            println!(
                "\nConnected devices:\n{}",
                String::from_utf8_lossy(&devices.stdout)
            );
        }
    } else {
        println!("\nYou can still create a profile and use --test --screen WxH later.");
    }

    let profile = MappingProfile::default_freefire();
    let dir = config_dir();
    fs::create_dir_all(&dir)?;
    let path = dir.join("freefire_default.json");
    fs::write(&path, serde_json::to_string_pretty(&profile)?)?;
    println!("\nDefault profile created: {}", path.display());
    println!("Edit the JSON to adjust touch positions (0.0–1.0 relative).");
    println!("WASD is a joystick, space is a tap, mouse_left is mouse-look.");
    Ok(())
}

fn resolve_profile(cli: &Cli) -> Result<(PathBuf, MappingProfile)> {
    let path = cli
        .profile
        .clone()
        .unwrap_or_else(|| config_dir().join("freefire_default.json"));
    if !path.exists() {
        anyhow::bail!(
            "No profile found at {}. Run without --skip-setup to create one, or pass --profile.",
            path.display()
        );
    }
    let mut profile = MappingProfile::load(&path)?;
    if let Some(s) = cli.aim_sensitivity {
        profile.aim_sensitivity = s;
    }
    println!(
        "Loaded profile: {} ({} bindings)",
        profile.name,
        profile.bindings.len()
    );
    Ok((path, profile))
}

fn resolve_screen(cli: &Cli) -> Result<Screen> {
    if let Some(spec) = &cli.screen {
        let (w, h) = parse_screen_spec(spec)?;
        println!("Using --screen {w}x{h}");
        return Ok(Screen::new(w, h, 0));
    }
    let screen = query_screen().context("reading device screen size via adb")?;
    println!(
        "Device screen {}x{} (rotation {})",
        screen.width, screen.height, screen.rotation
    );
    Ok(screen)
}

fn spawn_scrcpy(cli: &Cli) -> Result<Child> {
    let mut cmd = Command::new("scrcpy");
    cmd.arg(format!("--max-size={}", cli.max_size))
        .arg(format!("--video-bit-rate={}M", cli.bitrate))
        .arg(format!("--max-fps={}", cli.max_fps))
        .arg("--disable-screensaver")
        .arg("--window-title=TouchCTL");
    if !cli.audio {
        cmd.arg("--no-audio");
    }
    if cli.stay_awake {
        cmd.arg("--stay-awake");
    }
    // Default: disable scrcpy's own input so our mapper is the only source.
    if !cli.scrcpy_control {
        cmd.arg("--no-control");
    }

    println!("Launching scrcpy with low-latency options...");
    println!("Command: {cmd:?}");

    cmd.stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .context("Failed to start scrcpy. Is it installed and in PATH?")
}

fn run_test_mode(profile: MappingProfile, screen: Screen, injector: Option<Injector>) -> Result<()> {
    let mut mapper = Mapper::new(profile, screen);
    println!("=== TouchCTL test mode ===");
    println!("Type a key name from the profile (e.g. space, w, mouse_left) and press Enter.");
    println!("Coords are printed; a press+release is injected if a backend is available.");
    println!("Empty line or 'quit' exits.");
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    loop {
        print!("> ");
        stdout.flush()?;
        let mut line = String::new();
        if stdin.lock().read_line(&mut line)? == 0 {
            break;
        }
        let name = line.trim();
        if name.is_empty() || name.eq_ignore_ascii_case("quit") || name.eq_ignore_ascii_case("exit")
        {
            break;
        }
        match mapper.describe_key(name) {
            Some(desc) => println!("{desc}"),
            None => {
                println!("no binding for '{name}'");
                continue;
            }
        }
        let mut cmds = mapper.on_press(name);
        cmds.extend(mapper.on_release(name));
        if let Some(inj) = &injector {
            inj.send(cmds);
            println!("injected.");
        } else {
            println!("(no injection backend — coords only)");
        }
    }
    if let Some(inj) = injector {
        inj.send(mapper.release_all());
        inj.shutdown();
    }
    Ok(())
}

fn run_listener(
    profile: MappingProfile,
    screen: Screen,
    injector: Injector,
    mut scrcpy: Option<Child>,
) -> Result<()> {
    let device = DeviceState::checked_new().ok_or_else(|| {
        anyhow::anyhow!(
            "Could not connect to an X11 display. device_query only supports X11 on Linux \
             (not Wayland). On Wayland, run under Xwayland or use --test."
        )
    })?;

    let mut mapper = Mapper::new(profile.clone(), screen);
    let watched: Vec<(String, Vec<crate::keys::InputBit>)> = profile
        .bindings
        .iter()
        .filter_map(|b| {
            let bits = parse_input(&b.key)?;
            Some((normalize_key(&b.key), bits))
        })
        .collect();
    for b in &profile.bindings {
        if parse_input(&b.key).is_none() {
            eprintln!("unknown key name in profile: '{}'", b.key);
        }
    }

    let running = Arc::new(AtomicBool::new(true));
    let flag = running.clone();
    ctrlc::set_handler(move || {
        flag.store(false, Ordering::SeqCst);
    })
    .ok();

    println!("Mapper running. Esc or Ctrl+C to stop. Do not close this terminal.");
    let mut prev_down: HashSet<String> = HashSet::new();
    let mut prev_mouse = device.get_mouse().coords;

    while running.load(Ordering::SeqCst) {
        if let Some(child) = scrcpy.as_mut() {
            match child.try_wait() {
                Ok(Some(status)) => {
                    println!("scrcpy exited ({status})");
                    break;
                }
                Ok(None) => {}
                Err(e) => {
                    eprintln!("failed to poll scrcpy: {e}");
                    break;
                }
            }
        }

        let keys = device.get_keys();
        let mouse = device.get_mouse();

        if keys.contains(&Keycode::Escape) {
            println!("Esc pressed, stopping.");
            break;
        }

        let mut now_down: HashSet<String> = HashSet::new();
        for (name, bits) in &watched {
            if bits_down(bits, &keys, &mouse) {
                now_down.insert(name.clone());
            }
        }

        for name in now_down.difference(&prev_down) {
            injector.send(mapper.on_press(name));
        }
        for name in prev_down.difference(&now_down) {
            injector.send(mapper.on_release(name));
        }
        prev_down = now_down;

        if mouse.coords != prev_mouse {
            injector.send(mapper.on_mouse_move(mouse.coords));
            prev_mouse = mouse.coords;
        }

        std::thread::sleep(Duration::from_millis(8));
    }

    injector.send(mapper.release_all());
    injector.shutdown();
    if let Some(mut child) = scrcpy.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    if !cli.skip_setup && !config_exists() {
        first_run_setup()?;
    }

    let (_path, profile) = match resolve_profile(&cli) {
        Ok(v) => v,
        Err(e) if cli.test => {
            // --test can still show a useful error; don't launch scrcpy.
            return Err(e);
        }
        Err(e) => return Err(e),
    };

    let screen = match resolve_screen(&cli) {
        Ok(s) => s,
        Err(e) if cli.test && cli.screen.is_none() => {
            // Missing adb must be a clear error in --test, unless --screen was given.
            return Err(e);
        }
        Err(e) => return Err(e),
    };

    if cli.test {
        // Try to open a backend so a connected phone can be validated; if
        // adb is present but injection isn't wanted, coords still print.
        let injector = match select_backend(cli.control_port, cli.adb_only, !cli.no_handshake) {
            Ok((backend, label)) => {
                println!("Injection backend: {label}");
                Some(Injector::start(backend, screen))
            }
            Err(e) => {
                // Still allow coord-only testing when the user passed --screen
                // and the phone is missing.
                if cli.screen.is_some() {
                    eprintln!("no injection backend ({e}); printing coordinates only");
                    None
                } else {
                    return Err(e);
                }
            }
        };
        return run_test_mode(profile, screen, injector);
    }

    let (backend, label) = select_backend(cli.control_port, cli.adb_only, !cli.no_handshake)?;
    println!("Injection backend: {label}");
    let injector = Injector::start(backend, screen);

    let scrcpy = if cli.no_scrcpy {
        None
    } else {
        Some(spawn_scrcpy(&cli)?)
    };

    run_listener(profile, screen, injector, scrcpy)
}
