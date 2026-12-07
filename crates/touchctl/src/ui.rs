//! Device list and video surface. Input is the window's own events only.

use crate::mirror::{replay, Mirror, MirrorText, OpenMirror};
use crate::video_gl::VideoRenderer;
use eframe::egui;
use glow::HasContext;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use touchctl_core::server::SCRCPY_SERVER_VERSION;
use touchctl_core::{Adb, Device, DeviceState, KeyMap, Transport};

pub struct RunConfig {
    pub serial: Option<String>,
    pub max_size: u32,
    pub bit_rate: u32,
    pub max_fps: u32,
    pub stay_awake: bool,
    pub keymap: Option<PathBuf>,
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
    keymap: &'static str,
    load: &'static str,
    free_mouse: &'static str,
    game_mode: &'static str,
    bit_rate: &'static str,
    max_size: &'static str,
    fps: &'static str,
    stay: &'static str,
    top: &'static str,
    bare: &'static str,
    record: &'static str,
    drop_hint: &'static str,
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
    mirrors: Vec<Mirror>,
    renderer: Arc<Mutex<VideoRenderer>>,
    gl_label: String,
    bg: Option<mpsc::Receiver<Bg>>,
    autostart: bool,
    did_refresh: bool,
    keymap: Option<KeyMap>,
    keymap_path: String,
    keymap_note: String,
    french: bool,
    always_on_top: bool,
    frameless: bool,
    chrome: (bool, bool),
    record_path: String,
    /// Record the next window that starts. Each window then has its own file.
    recording: bool,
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
        let mut status = if adb.is_none() {
            copy.no_adb.to_string()
        } else if let Some(err) = renderer.lock().expect("gl").error() {
            err.to_string()
        } else {
            String::new()
        };
        let french = copy.refresh == "Actualiser";
        let keymap_path = config
            .keymap
            .as_ref()
            .filter(|path| !keymap_path_blank(path))
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let mut keymap = None;
        let mut keymap_note = no_keymap_note(french).to_string();
        if let Some(path) = config
            .keymap
            .as_ref()
            .filter(|path| !keymap_path_blank(path))
        {
            match load_keymap_file(path) {
                Ok(map) => {
                    keymap = Some(map);
                    keymap_note = path.display().to_string();
                }
                Err(err) => {
                    keymap_note = err.clone();
                    if status.is_empty() {
                        status = err;
                    }
                }
            }
        }
        Ok(Self {
            config,
            copy,
            adb,
            devices: Vec::new(),
            selected: None,
            wifi_ip: String::new(),
            wifi_port: "5555".into(),
            status,
            mirrors: Vec::new(),
            renderer,
            gl_label,
            bg: None,
            autostart: true,
            did_refresh: false,
            keymap,
            keymap_path,
            keymap_note,
            french,
            always_on_top: false,
            frameless: false,
            chrome: (false, false),
            record_path: "touchctl.h264".into(),
            recording: false,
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
        if self.mirrors.iter().any(|mirror| mirror.serial == serial) {
            self.status = if self.french {
                format!("{serial} est déjà ouvert.")
            } else {
                format!("{serial} is already open.")
            };
            return;
        }
        let Some(adb) = self.adb.clone() else {
            self.status = self.copy.no_adb.into();
            return;
        };
        let wake_ctx = ctx.clone();
        match Mirror::open(OpenMirror {
            serial: serial.clone(),
            adb,
            max_size: self.config.max_size,
            bit_rate: self.config.bit_rate,
            max_fps: self.config.max_fps,
            stay_awake: self.config.stay_awake,
            keymap: self.keymap.clone(),
            record: self.recording,
            record_template: self.record_path.clone(),
            wake: Arc::new(move || wake_ctx.request_repaint()),
        }) {
            Ok(mirror) => {
                if !mirror.status.is_empty() {
                    self.status = mirror.status.clone();
                } else {
                    self.status.clear();
                }
                self.mirrors.push(mirror);
            }
            Err(err) => self.status = err,
        }
    }

    fn stop_all(&mut self) {
        for mirror in &mut self.mirrors {
            mirror.shutdown();
        }
        self.mirrors.clear();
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
        let mut failed = Vec::new();
        for mirror in &mut self.mirrors {
            let before = mirror.status.clone();
            mirror.poll(ctx);
            if mirror.closing && mirror.status != before && !mirror.status.is_empty() {
                failed.push(mirror.status.clone());
            }
        }
        if let Some(msg) = failed.last() {
            self.status = msg.clone();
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
        if !self.mirrors.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Keys belong to the mirror window that has focus, not to this picker.
        self.take_drops(ui, None);
        self.apply_chrome(ui.ctx());
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("TouchCTL");
            ui.label(self.copy.hint);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(self.bg.is_none(), egui::Button::new(self.copy.refresh))
                    .clicked()
                {
                    self.refresh();
                }
                if ui
                    .add_enabled(self.bg.is_none(), egui::Button::new(self.copy.start))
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
                        let open = self
                            .mirrors
                            .iter()
                            .any(|mirror| mirror.serial == device.serial);
                        let label = if open {
                            format!("{}  ·  open", device_label(device))
                        } else {
                            device_label(device)
                        };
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
            ui.horizontal(|ui| {
                ui.label(self.copy.bit_rate);
                ui.add(
                    egui::DragValue::new(&mut self.config.bit_rate)
                        .speed(100_000.0)
                        .range(100_000..=50_000_000),
                );
                ui.label(self.copy.max_size);
                ui.add(egui::DragValue::new(&mut self.config.max_size).range(0..=4096));
                ui.label(self.copy.fps);
                ui.add(egui::DragValue::new(&mut self.config.max_fps).range(0..=240));
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.config.stay_awake, self.copy.stay);
                ui.checkbox(&mut self.always_on_top, self.copy.top);
                ui.checkbox(&mut self.frameless, self.copy.bare);
                ui.checkbox(&mut self.recording, self.copy.record);
                ui.add(egui::TextEdit::singleline(&mut self.record_path).desired_width(180.0));
            });
            ui.weak(self.copy.drop_hint);
            ui.separator();
            ui.label(self.copy.keymap);
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.keymap_path).desired_width(320.0));
                if ui.button(self.copy.load).clicked() {
                    self.load_keymap();
                }
            });
            if !self.keymap_note.is_empty() {
                ui.weak(&self.keymap_note);
            }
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
        self.show_mirrors(ui.ctx());
    }

    fn on_exit(&mut self, gl: Option<&glow::Context>) {
        self.stop_all();
        if let Some(gl) = gl {
            self.renderer.lock().expect("gl").destroy(gl);
        }
    }
}

impl TouchApp {
    fn apply_chrome(&mut self, ctx: &egui::Context) {
        let next = (self.always_on_top, self.frameless);
        if next == self.chrome {
            return;
        }
        self.chrome = next;
        let level = if self.always_on_top {
            egui::WindowLevel::AlwaysOnTop
        } else {
            egui::WindowLevel::Normal
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
        ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(!self.frameless));
    }

    fn show_mirrors(&mut self, ctx: &egui::Context) {
        let text = MirrorText {
            french: self.french,
            connecting: self.copy.connecting,
            free_mouse: self.copy.free_mouse,
            game_mode: self.copy.game_mode,
            group: if self.french { "Groupe" } else { "Group" },
        };
        let mut drops = Vec::new();
        let count = self.mirrors.len();
        for index in 0..count {
            let id = self.mirrors[index].viewport_id();
            let builder = self.mirrors[index].builder(self.always_on_top, self.frameless);
            let shown = ctx.show_viewport_immediate(id, builder, |ui, _class| {
                self.mirrors[index].show(ui, &text)
            });
            if self.mirrors[index].grouped {
                let fans = shown.fans;
                for other in 0..count {
                    if other == index || !self.mirrors[other].grouped {
                        continue;
                    }
                    let to = self.mirrors[other].frame_size();
                    for fan in &fans {
                        for bytes in replay(fan, to) {
                            self.mirrors[other].send_control(&bytes);
                        }
                    }
                }
            }
            if !shown.drops.is_empty() {
                drops.push((self.mirrors[index].serial.clone(), shown.drops));
            }
        }
        let closing: Vec<usize> = self
            .mirrors
            .iter()
            .enumerate()
            .filter(|(_, mirror)| mirror.closing)
            .map(|(index, _)| index)
            .collect();
        for index in closing.into_iter().rev() {
            let mut mirror = self.mirrors.remove(index);
            if !mirror.status.is_empty() {
                self.status = mirror.status.clone();
            }
            mirror.shutdown();
        }
        for (serial, files) in drops {
            self.push_dropped(&serial, files);
        }
    }

    fn take_drops(&mut self, ui: &egui::Ui, serial: Option<String>) {
        let files = ui.input(|input| input.raw.dropped_files.clone());
        if files.is_empty() {
            return;
        }
        let Some(serial) = serial.or_else(|| self.drop_serial()) else {
            self.status = if self.french {
                "Choisis un appareil prêt avant de déposer un fichier.".into()
            } else {
                "Select a ready device before dropping a file.".into()
            };
            return;
        };
        let Some(adb) = self.adb.clone() else {
            self.status = self.copy.no_adb.into();
            return;
        };
        if self.bg.is_some() {
            self.status = self.copy.busy.into();
            return;
        }
        let french = self.french;
        self.push_files(adb, serial, files, french);
    }

    fn push_dropped(&mut self, serial: &str, files: Vec<egui::DroppedFileHandle>) {
        if files.is_empty() {
            return;
        }
        let Some(adb) = self.adb.clone() else {
            self.status = self.copy.no_adb.into();
            return;
        };
        if self.bg.is_some() {
            self.status = self.copy.busy.into();
            return;
        }
        self.push_files(adb, serial.to_string(), files, self.french);
    }

    fn push_files(
        &mut self,
        adb: Adb,
        serial: String,
        files: Vec<egui::DroppedFileHandle>,
        french: bool,
    ) {
        self.spawn_bg(move || {
            let mut notes = Vec::new();
            for file in files {
                let name = safe_name(file.path());
                let bytes = match file.bytes() {
                    Ok(bytes) => bytes,
                    Err(err) => {
                        notes.push(err);
                        continue;
                    }
                };
                let remote = format!("/sdcard/Download/{name}");
                if let Err(err) = adb.push_bytes(&serial, &bytes, &remote) {
                    notes.push(format!("{name}: {err:#}"));
                    continue;
                }
                if name.to_ascii_lowercase().ends_with(".apk") {
                    let cmd = format!("pm install -r '{remote}'");
                    match adb.shell_output(&serial, &cmd) {
                        Ok(text) => notes.push(format!("{name}: {}", text.trim())),
                        Err(err) => notes.push(format!("{name}: {err:#}")),
                    }
                } else if french {
                    notes.push(format!("{name} copié vers {remote}"));
                } else {
                    notes.push(format!("{name} copied to {remote}"));
                }
            }
            Bg::Note(Ok(notes.join(" · ")))
        });
    }

    fn drop_serial(&self) -> Option<String> {
        self.selected
            .and_then(|index| self.devices.get(index))
            .filter(|device| device.ready())
            .map(|device| device.serial.clone())
    }

    fn load_keymap(&mut self) {
        let raw = self.keymap_path.trim();
        if raw.is_empty() {
            self.keymap = None;
            for mirror in &mut self.mirrors {
                mirror.set_keymap(None);
            }
            if self.status == self.keymap_note {
                self.status.clear();
            }
            self.keymap_note = no_keymap_note(self.french).to_string();
            return;
        }
        let path = PathBuf::from(raw);
        match load_keymap_file(&path) {
            Ok(map) => {
                for mirror in &mut self.mirrors {
                    mirror.set_keymap(Some(map.clone()));
                }
                self.keymap = Some(map);
                self.keymap_note = path.display().to_string();
                self.status.clear();
            }
            Err(err) => {
                self.keymap_note = err.clone();
                self.status = err;
            }
        }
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

/// Empty and whitespace-only paths are not files. Callers must not open them.
pub(crate) fn keymap_path_blank(path: &std::path::Path) -> bool {
    path.as_os_str().is_empty() || path.to_str().is_some_and(|text| text.trim().is_empty())
}

fn no_keymap_note(french: bool) -> &'static str {
    if french {
        "aucune keymap"
    } else {
        "no keymap"
    }
}

fn load_keymap_file(path: &std::path::Path) -> Result<KeyMap, String> {
    if keymap_path_blank(path) {
        return Err(no_keymap_note(false).to_string());
    }
    let text = std::fs::read_to_string(path).map_err(|err| format!("{}: {err}", path.display()))?;
    KeyMap::parse(&text)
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

fn safe_name(path: &std::path::Path) -> String {
    let raw = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("drop.bin");
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '.' || ch == '-' || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    out = out.trim_matches('.').to_string();
    if out.is_empty() {
        "drop.bin".into()
    } else {
        out
    }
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
            no_adb: "Le serveur adb embarqué n’a pas pu démarrer.",
            hint: "Choisis un appareil, puis Démarre. adb et scrcpy-server 5.0.1 sont dans ce binaire.",
            connecting: "Connexion…",
            esc: "Chaque appareil a sa fenêtre. Échap la ferme hors mode jeu. Grp partage la saisie. Le clavier n’est pris que par la fenêtre au focus.",
            empty: "Aucun appareil.",
            busy: "Patiente…",
            keymap: "Keymap QtScrcpy (JSON)",
            load: "Charger",
            free_mouse: "Souris libre  ·  ~ mode jeu",
            game_mode: "Mode jeu  ·  ~ souris libre",
            bit_rate: "Débit",
            max_size: "Taille max",
            fps: "Images/s",
            stay: "Rester éveillé",
            top: "Toujours devant",
            bare: "Sans cadre",
            record: "Enregistrer",
            drop_hint: "Déposer un fichier ou un APK l’envoie dans /sdcard/Download (adb embarqué).",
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
            no_adb: "The embedded adb server could not be started.",
            hint: "Pick a device, then Start. adb and scrcpy-server 5.0.1 are inside this binary.",
            connecting: "Connecting…",
            esc: "Each device has its own window. Esc closes it outside game mode. Grp shares input. Keys are taken only by the focused window.",
            empty: "No devices.",
            busy: "Please wait…",
            keymap: "QtScrcpy keymap (JSON)",
            load: "Load",
            free_mouse: "Free mouse  ·  ~ game mode",
            game_mode: "Game mode  ·  ~ free mouse",
            bit_rate: "Bitrate",
            max_size: "Max size",
            fps: "FPS",
            stay: "Stay awake",
            top: "Always on top",
            bare: "Frameless",
            record: "Record",
            drop_hint: "Drop a file or an APK to send it to /sdcard/Download (embedded adb).",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{keymap_path_blank, load_keymap_file, no_keymap_note, safe_name};
    use std::path::Path;

    #[test]
    fn dropped_name_stays_a_single_path_segment() {
        assert_eq!(safe_name(Path::new("/tmp/App-1.apk")), "App-1.apk");
        assert_eq!(safe_name(Path::new("a b/../x?.apk")), "x_.apk");
        assert_eq!(safe_name(Path::new("..")), "drop.bin");
    }

    #[test]
    fn blank_keymap_is_not_opened() {
        assert!(keymap_path_blank(Path::new("")));
        assert!(keymap_path_blank(Path::new("   ")));
        assert!(!keymap_path_blank(Path::new("keymap/example.json")));
        assert_eq!(no_keymap_note(true), "aucune keymap");
        assert_eq!(no_keymap_note(false), "no keymap");
        let err = load_keymap_file(Path::new("")).expect_err("blank");
        assert_eq!(err, "no keymap");
        assert!(!err.contains("No such file"));
    }

    #[test]
    fn missing_keymap_error_keeps_the_path() {
        let err = load_keymap_file(Path::new("missing-keymap.json")).expect_err("missing");
        assert!(err.starts_with("missing-keymap.json:"), "{err}");
        assert!(
            err.contains("No such file") || err.contains("os error 2"),
            "{err}"
        );
    }
}
