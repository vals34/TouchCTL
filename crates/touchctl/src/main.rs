//! TouchCTL window. adb and the scrcpy server jar stay outside this binary.

mod ui;
mod video_gl;

use anyhow::{bail, Context, Result};
use clap::Parser;
use eframe::egui;
use std::path::{Path, PathBuf};
use touchctl_core::server::{candidate_server_paths, SCRCPY_SERVER_VERSION};
use ui::RunConfig;

#[derive(Parser, Debug)]
#[command(
    name = "touchctl",
    about = "Mirror an Android device (scrcpy 5.0.1 protocol)"
)]
struct Cli {
    /// adb serial to open immediately
    #[arg(long)]
    serial: Option<String>,
    /// Path to the official scrcpy-server 5.0.1 file (not bundled)
    #[arg(long)]
    server: Option<PathBuf>,
    /// Longer side of the video, in pixels. 0 keeps the device size.
    #[arg(long, default_value_t = 1280)]
    max_size: u32,
    /// Video bitrate in bits per second
    #[arg(long, default_value_t = 8_000_000)]
    bit_rate: u32,
    /// Capture frame rate. 0 leaves the server default.
    #[arg(long, default_value_t = 60)]
    max_fps: u32,
    /// Ask the server to keep the device awake
    #[arg(long)]
    stay_awake: bool,
}

fn main() -> eframe::Result {
    let cli = Cli::parse();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let config = RunConfig {
        serial: cli.serial,
        server: cli.server,
        max_size: cli.max_size,
        bit_rate: cli.bit_rate,
        max_fps: cli.max_fps,
        stay_awake: cli.stay_awake,
    };
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("TouchCTL")
            .with_inner_size([980.0, 700.0])
            .with_min_inner_size([640.0, 420.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    options.glow_options.vsync = false;
    #[cfg(unix)]
    {
        use winit::platform::x11::EventLoopBuilderExtX11 as _;
        options.event_loop_builder = Some(Box::new(|builder| {
            builder.with_x11();
        }));
    }
    eframe::run_native(
        "TouchCTL",
        options,
        Box::new(move |cc| {
            let app = ui::TouchApp::new(cc, config).map_err(box_err)?;
            Ok(Box::new(app))
        }),
    )
}

fn box_err(err: anyhow::Error) -> Box<dyn std::error::Error + Send + Sync> {
    Box::new(std::io::Error::other(format!("{err:#}")))
}

pub fn read_server_jar(explicit: Option<&Path>) -> Result<Vec<u8>> {
    let cwd = std::env::current_dir().context("current directory")?;
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf));
    let env_path = std::env::var_os("TOUCHCTL_SCRCPY_SERVER").map(PathBuf::from);
    let paths = candidate_server_paths(explicit, env_path.as_deref(), exe_dir.as_deref(), &cwd);
    let mut notes = Vec::new();
    for path in &paths {
        match std::fs::read(path) {
            Ok(bytes) if bytes.starts_with(b"PK") && bytes.len() > 64 => return Ok(bytes),
            Ok(_) => notes.push(format!("{} is not a jar", path.display())),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                if explicit.is_some() {
                    notes.push(format!("{} not found", path.display()));
                }
            }
            Err(err) => notes.push(format!("{}: {err}", path.display())),
        }
    }
    bail!(
        "scrcpy-server {SCRCPY_SERVER_VERSION} not found. Pass --server PATH to the official file \
         (it is not embedded in TouchCTL).\n{}",
        notes.join("\n")
    )
}
