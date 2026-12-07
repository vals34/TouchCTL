//! Device list and video surface. Input is the window's own events only.

use crate::read_server_jar;
use crate::video_gl::VideoRenderer;
use eframe::egui;
use eframe::egui_glow;
use glow::HasContext;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use touchctl_core::geom::WindowFocus;
use touchctl_core::server::SCRCPY_SERVER_VERSION;
use touchctl_core::{Adb, Device, DeviceState, LaunchRequest, Session, SessionEvent, Transport};

pub struct RunConfig {
    pub serial: Option<String>,
    pub server: Option<PathBuf>,
    pub max_size: u32,
    pub bit_rate: u32,
    pub max_fps: u32,
    pub stay_awake: bool,
}

enum Phase {
    Picker,
    Connecting,
    Mirroring,
}

enum Bg {
    Devices(Result<Vec<Device>, String>),
    Note(Result<String, String>),
}

struct Copy {
    refresh: &'static str,
    start: &'static str,
    wifi: &'static str,
    ip: &'static str,
    port: &'static str,
    tcpip: &'static str,
    connect: &'static str,
    disconnect: &'static str,
    no_adb: &'static str,
    hint: &'static str,
    connecting: &'static str,
    esc: &'static str,
    empty: &'static str,
    busy: &'static str,
}

pub struct TouchApp {
    config: RunConfig,
    copy: Copy,
    adb: Option<Adb>,
    devices: Vec<Device>,
    selected: Option<usize>,
    wifi_ip: String,
    wifi_port: String,
    status: String,
    logs: Vec<String>,
    phase: Phase,
    session: Option<Session>,
    renderer: Arc<Mutex<VideoRenderer>>,
    gl_label: String,
    bg: Option<mpsc::Receiver<Bg>>,
    autostart: bool,
    did_refresh: bool,
    resized: bool,
}

impl TouchApp {
    pub fn new(cc: &eframe::CreationContext<'_>, config: RunConfig) -> anyhow::Result<Self> {
        let gl =
            cc.gl.as_ref().cloned().ok_or_else(|| {
                anyhow::anyhow!("OpenGL context missing (glow renderer required)")
            })?;
        let gl_label = unsafe {
            format!(
                "{} | {}",
                gl.get_parameter_string(glow::VERSION),
                gl.get_parameter_string(glow::RENDERER)
            )
        };
        eprintln!("OpenGL {gl_label}");
        let renderer = Arc::new(Mutex::new(VideoRenderer::new(gl.as_ref())));
        let copy = copy_for(&std::env::var("LC_ALL").unwrap_or_else(|_| {
            std::env::var("LC_MESSAGES")
                .unwrap_or_else(|_| std::env::var("LANG").unwrap_or_default())
        }));
        let adb = Adb::find().ok();
        let status = if adb.is_none() {
            copy.no_adb.to_string()
        } else if let Some(err) = renderer.lock().expect("gl").error() {
            err.to_string()
        } else {
            String::new()
        };
        Ok(Self {
            config,
            copy,
            adb,
            devices: Vec::new(),
            selected: None,
            wifi_ip: String::new(),
            wifi_port: "5555".into(),
            status,
            logs: Vec::new(),
            phase: Phase::Picker,
            session: None,
            renderer,
            gl_label,
            bg: None,
            autostart: true,
            did_refresh: false,
            resized: false,
        })
    }

    fn spawn_bg(&mut self, job: impl FnOnce() -> Bg + Send + 'static) {
        if self.bg.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(job());
        });
        self.bg = Some(rx);
    }

    fn refresh(&mut self) {
        let Some(adb) = self.adb.clone() else {
            self.status = self.copy.no_adb.into();
            return;
        };
        self.spawn_bg(move || Bg::Devices(adb.devices().map_err(|err| format!("{err:#}"))));
    }

    fn start_selected(&mut self, ctx: &egui::Context) {
        let Some(device) = self.selected.and_then(|i| self.devices.get(i)).cloned() else {
            return;
        };
        if !device.ready() {
            return;
        }
        self.start_serial(ctx, device.serial);
    }

    fn start_serial(&mut self, ctx: &egui::Context, serial: String) {
        let Some(adb) = self.adb.clone() else {
            self.status = self.copy.no_adb.into();
            return;
        };
        let jar = match read_server_jar(self.config.server.as_deref()) {
            Ok(bytes) => bytes,
            Err(err) => {
                self.status = format!("{err:#}");
                return;
            }
        };
        let wake_ctx = ctx.clone();
        let request = LaunchRequest {
            serial,
            max_size: self.config.max_size,
            bit_rate: self.config.bit_rate,
            max_fps: self.config.max_fps,
            stay_awake: self.config.stay_awake,
            server_version: SCRCPY_SERVER_VERSION.into(),
            server_jar: jar,
            wake: Arc::new(move || wake_ctx.request_repaint()),
        };
        match Session::spawn(adb, request) {
            Ok(session) => {
                self.logs.clear();
                self.resized = false;
                self.phase = Phase::Connecting;
                self.session = Some(session);
                self.status = self.copy.connecting.into();
            }
            Err(err) => self.status = format!("{err:#}"),
        }
    }

    fn stop(&mut self) {
        if let Some(mut session) = self.session.take() {
            session.shutdown();
        }
        self.phase = Phase::Picker;
    }

    fn poll_bg(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.bg else { return };
        let Ok(done) = rx.try_recv() else { return };
        self.bg = None;
        match done {
            Bg::Devices(Ok(list)) => {
                self.devices = list;
                if self.selected.is_some_and(|i| i >= self.devices.len()) {
                    self.selected = None;
                }
                if self.autostart {
                    self.autostart = false;
                    if let Some(serial) = self.config.serial.clone() {
                        if let Some(index) = self
                            .devices
                            .iter()
                            .position(|d| d.serial == serial && d.ready())
                        {
                            self.selected = Some(index);
                            self.start_serial(ctx, serial);
                        }
                    }
                }
            }
            Bg::Devices(Err(err)) => self.status = err,
            Bg::Note(Ok(msg)) => {
                self.status = msg;
                self.refresh();
            }
            Bg::Note(Err(err)) => self.status = err,
        }
    }

    fn poll_session(&mut self, ctx: &egui::Context) {
        let Some(session) = &self.session else { return };
        let events = session.poll();
        let mut stop = None;
        for event in events {
            match event {
                SessionEvent::Log(line) => push_log(&mut self.logs, line),
                SessionEvent::Connected { device_name } => {
                    self.phase = Phase::Mirroring;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!(
                        "TouchCTL — {device_name}"
                    )));
                    self.status.clear();
                }
                SessionEvent::FrameSize { width, height } => {
                    if !self.resized && width > 0 && height > 0 {
                        self.resized = true;
                        let (w, h) = fit_window(width, height);
                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
                    }
                }
                SessionEvent::Clipboard(text) => {
                    push_log(&mut self.logs, format!("clipboard ({} bytes)", text.len()));
                }
                SessionEvent::Failed(msg) => stop = Some(msg),
                SessionEvent::Stopped => stop = Some(String::new()),
            }
        }
        if let Some(msg) = stop {
            self.stop();
            if !msg.is_empty() {
                self.status = msg;
            }
        }
    }

    fn wifi_connect(&mut self, enable_tcpip: bool) {
        let Some(adb) = self.adb.clone() else {
            self.status = self.copy.no_adb.into();
            return;
        };
        let serial = self
            .selected
            .and_then(|i| self.devices.get(i))
            .filter(|d| d.ready() && d.transport != Transport::Tcp)
            .map(|d| d.serial.clone());
        let mut ip = self.wifi_ip.trim().to_string();
        let port: u16 = self.wifi_port.trim().parse().unwrap_or(5555);
        self.spawn_bg(move || {
            if enable_tcpip {
                let Some(serial) = serial else {
                    return Bg::Note(Err("select a USB device first".into()));
                };
                if ip.is_empty() {
                    match adb.wlan_ipv4(&serial) {
                        Ok(Some(found)) => ip = found,
                        Ok(None) => {
                            return Bg::Note(Err("no Wi-Fi address; type the IP".into()));
                        }
                        Err(err) => return Bg::Note(Err(format!("{err:#}"))),
                    }
                }
                if let Err(err) = adb.tcpip(&serial, port) {
                    return Bg::Note(Err(format!("{err:#}")));
                }
                std::thread::sleep(Duration::from_secs(1));
            }
            if ip.is_empty() {
                return Bg::Note(Err("missing IP".into()));
            }
            let addr = format!("{ip}:{port}");
            match adb.connect(&addr) {
                Ok(()) => Bg::Note(Ok(addr)),
                Err(err) => Bg::Note(Err(format!("{err:#}"))),
            }
        });
    }
}

impl eframe::App for TouchApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.did_refresh && self.bg.is_none() && self.adb.is_some() {
            self.did_refresh = true;
            self.refresh();
        }
        self.poll_bg(ctx);
        self.poll_session(ctx);
        if self.session.is_some() {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // winit delivers keys only to the focused window. WindowFocus records that contract.
        let focused = ui.input(|i| i.viewport().focused.unwrap_or(true));
        let keyboard = WindowFocus { focused }.accepts_keyboard();
        if keyboard && ui.input(|i| i.key_pressed(egui::Key::Escape)) && self.session.is_some() {
            self.stop();
        }
        let mirroring = matches!(self.phase, Phase::Mirroring);
        if mirroring {
            self.paint_video(ui);
            return;
        }
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("TouchCTL");
            ui.label(match &self.phase {
                Phase::Connecting => self.copy.connecting,
                _ => self.copy.hint,
            });
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(self.bg.is_none(), egui::Button::new(self.copy.refresh))
                    .clicked()
                {
                    self.refresh();
                }
                if ui
                    .add_enabled(
                        self.bg.is_none() && self.session.is_none(),
                        egui::Button::new(self.copy.start),
                    )
                    .clicked()
                {
                    let ctx = ui.ctx().clone();
                    self.start_selected(&ctx);
                }
            });
            egui::ScrollArea::vertical()
                .max_height(220.0)
                .show(ui, |ui| {
                    if self.devices.is_empty() {
                        ui.label(self.copy.empty);
                    }
                    let mut launch = None;
                    for (index, device) in self.devices.iter().enumerate() {
                        let label = device_label(device);
                        let response = ui.selectable_label(self.selected == Some(index), label);
                        if response.double_clicked() && device.ready() {
                            launch = Some(device.serial.clone());
                            self.selected = Some(index);
                        } else if response.clicked() {
                            self.selected = Some(index);
                        }
                    }
                    if let Some(serial) = launch {
                        let ctx = ui.ctx().clone();
                        self.start_serial(&ctx, serial);
                    }
                });
            ui.separator();
            ui.label(self.copy.wifi);
            ui.horizontal(|ui| {
                ui.label(self.copy.ip);
                ui.add(egui::TextEdit::singleline(&mut self.wifi_ip).desired_width(160.0));
                ui.label(self.copy.port);
                ui.add(egui::TextEdit::singleline(&mut self.wifi_port).desired_width(60.0));
            });
            ui.horizontal(|ui| {
                let busy = self.bg.is_some();
                if ui
                    .add_enabled(!busy, egui::Button::new(self.copy.tcpip))
                    .clicked()
                {
                    self.wifi_connect(true);
                }
                if ui
                    .add_enabled(!busy, egui::Button::new(self.copy.connect))
                    .clicked()
                {
                    self.wifi_connect(false);
                }
                if ui
                    .add_enabled(!busy, egui::Button::new(self.copy.disconnect))
                    .clicked()
                {
                    self.disconnect_selected();
                }
            });
            if self.bg.is_some() {
                ui.label(self.copy.busy);
            }
            if !self.status.is_empty() {
                ui.colored_label(egui::Color32::from_rgb(180, 50, 40), &self.status);
            }
            if !self.logs.is_empty() {
                egui::ScrollArea::vertical()
                    .max_height(140.0)
                    .show(ui, |ui| {
                        for line in &self.logs {
                            ui.label(line);
                        }
                    });
            }
            ui.separator();
            ui.weak(format!(
                "scrcpy {SCRCPY_SERVER_VERSION} · {} · max {} · {} bit/s · {} fps{}",
                self.gl_label,
                self.config.max_size,
                self.config.bit_rate,
                self.config.max_fps,
                if self.config.stay_awake {
                    " · stay awake"
                } else {
                    ""
                }
            ));
            ui.weak(self.copy.esc);
        });
    }

    fn on_exit(&mut self, gl: Option<&glow::Context>) {
        self.stop();
        if let Some(gl) = gl {
            self.renderer.lock().expect("gl").destroy(gl);
        }
    }
}

impl TouchApp {
    fn paint_video(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
        let frame = self
            .session
            .as_ref()
            .and_then(|session| session.take_frame());
        let renderer = Arc::clone(&self.renderer);
        let callback = egui::PaintCallback {
            rect,
            callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                let viewport = info.viewport_in_pixels();
                renderer.lock().expect("gl").paint(
                    painter.gl(),
                    viewport.width_px,
                    viewport.height_px,
                    frame.as_ref(),
                );
            })),
        };
        ui.painter().add(callback);
    }

    fn disconnect_selected(&mut self) {
        let Some(adb) = self.adb.clone() else { return };
        let Some(serial) = self
            .selected
            .and_then(|i| self.devices.get(i))
            .filter(|d| d.transport == Transport::Tcp)
            .map(|d| d.serial.clone())
        else {
            return;
        };
        self.spawn_bg(move || match adb.disconnect(&serial) {
            Ok(()) => Bg::Note(Ok(serial)),
            Err(err) => Bg::Note(Err(format!("{err:#}"))),
        });
    }
}

fn device_label(device: &Device) -> String {
    let kind = match device.transport {
        Transport::Usb => "USB",
        Transport::Tcp => "Wi-Fi",
        Transport::Emulator => "emulator",
        Transport::Unknown => "?",
    };
    let state = match &device.state {
        DeviceState::Device => "",
        DeviceState::Unauthorized => " unauthorized",
        DeviceState::Offline => " offline",
        DeviceState::Other(other) => other.as_str(),
    };
    let model = device.model.as_deref().unwrap_or("");
    format!("{}  {}  {kind}{state}", device.serial, model)
}

fn push_log(logs: &mut Vec<String>, line: String) {
    logs.push(line);
    if logs.len() > 200 {
        let drop_n = logs.len() - 200;
        logs.drain(..drop_n);
    }
}

fn fit_window(width: u32, height: u32) -> (f32, f32) {
    let scale = (1280.0 / width as f32).min(800.0 / height as f32).min(1.0);
    (
        (width as f32 * scale).max(320.0),
        (height as f32 * scale).max(240.0),
    )
}

fn copy_for(lang: &str) -> Copy {
    let fr = lang.to_ascii_lowercase().starts_with("fr");
    if fr {
        Copy {
            refresh: "Actualiser",
            start: "Démarrer",
            wifi: "Wi-Fi",
            ip: "Adresse IP",
            port: "Port",
            tcpip: "Activer TCP/IP (USB)",
            connect: "Connecter",
            disconnect: "Déconnecter",
            no_adb: "adb est introuvable dans le PATH (platform-tools).",
            hint: "Choisis un appareil, puis Démarre. Le fichier scrcpy-server 5.0.1 se passe avec --server.",
            connecting: "Connexion…",
            esc: "Échap ferme le miroir. Le clavier n’est pris que dans cette fenêtre.",
            empty: "Aucun appareil.",
            busy: "Patiente…",
        }
    } else {
        Copy {
            refresh: "Refresh",
            start: "Start",
            wifi: "Wi-Fi",
            ip: "IP address",
            port: "Port",
            tcpip: "Enable TCP/IP (USB)",
            connect: "Connect",
            disconnect: "Disconnect",
            no_adb: "adb was not found in PATH (platform-tools).",
            hint: "Pick a device, then Start. Point --server at the official scrcpy-server 5.0.1 file.",
            connecting: "Connecting…",
            esc: "Esc closes the mirror. Keys are taken only while this window is focused.",
            empty: "No devices.",
            busy: "Please wait…",
        }
    }
}
