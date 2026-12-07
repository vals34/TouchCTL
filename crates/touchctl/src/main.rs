//! TouchCTL window. adb and scrcpy-server 5.0.1 are embedded in touchctl-core.

mod bar;
mod host_keys;
mod mirror;
mod shot;
mod ui;
mod video_gl;

use clap::Parser;
use eframe::egui;
use std::io::{self, Write};
use std::path::PathBuf;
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
    /// Print Apache-2.0, the Platform-Tools NOTICE, and exit
    #[arg(long)]
    licenses: bool,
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
    /// QtScrcpy keymap JSON. `~` switches free mouse and game mode.
    #[arg(long)]
    keymap: Option<PathBuf>,
}

fn main() -> eframe::Result {
    let _ = touchctl_core::adb::embedded::embedded_anchor();
    let cli = Cli::parse();
    if cli.licenses {
        let mut out = io::stdout().lock();
        if let Err(err) = out.write_all(touchctl_core::adb::licenses_text().as_bytes()) {
            if err.kind() != io::ErrorKind::BrokenPipe {
                eprintln!("{err}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let config = RunConfig {
        serial: cli.serial,
        max_size: cli.max_size,
        bit_rate: cli.bit_rate,
        max_fps: cli.max_fps,
        stay_awake: cli.stay_awake,
        keymap: cli.keymap.filter(|path| !ui::keymap_path_blank(path)),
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
