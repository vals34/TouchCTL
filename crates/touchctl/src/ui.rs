//! Device list and video surface. Input is the window's own events only.

use crate::bar::{Tool, TOOLS};
use crate::host_keys::{egui_button, egui_key, produces_text};
use crate::shot::write_png;
use crate::video_gl::VideoRenderer;
use eframe::egui;
use eframe::egui_glow;
use glow::HasContext;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use touchctl_core::adb::SCRCPY_SERVER;
use touchctl_core::binding::{
    AKEYCODE_APP_SWITCH, AKEYCODE_BACK, AKEYCODE_HOME, AKEYCODE_MENU, AKEYCODE_POWER,
    AKEYCODE_VOLUME_DOWN, AKEYCODE_VOLUME_UP,
};
use touchctl_core::control::{
    encode_collapse_panels, encode_expand_notification_panel, encode_expand_settings_panel,
    encode_get_clipboard, encode_keycode, encode_rotate_device, encode_scroll,
    encode_set_clipboard, encode_set_display_power, encode_text, encode_touch,
};
use touchctl_core::geom::{window_to_frame, Size, WindowFocus};
use touchctl_core::server::SCRCPY_SERVER_VERSION;
use touchctl_core::{
    Adb, Device, DeviceState, DueAction, HostKey, InputEngine, KeyMap, LaunchRequest, Session,
    SessionEvent, Transport, VideoFrame,
};

pub struct RunConfig {
    pub serial: Option<String>,
    pub max_size: u32,
    pub bit_rate: u32,
    pub max_fps: u32,
    pub stay_awake: bool,
    pub keymap: Option<PathBuf>,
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
    logs: Vec<String>,
    phase: Phase,
    session: Option<Session>,
    renderer: Arc<Mutex<VideoRenderer>>,
    gl_label: String,
    bg: Option<mpsc::Receiver<Bg>>,
    autostart: bool,
    did_refresh: bool,
    resized: bool,
    engine: InputEngine,
    keymap_path: String,
    keymap_note: String,
    cursor: Option<egui::Pos2>,
    grabbed: bool,
    french: bool,
    always_on_top: bool,
    frameless: bool,
    chrome: (bool, bool),
    record_path: String,
    recording: bool,
    display_on: bool,
    clip_seq: u64,
    shot_n: u32,
    active_serial: Option<String>,
    retained: Option<Arc<VideoFrame>>,
    want_shot: bool,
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
        let keymap_path = config
            .keymap
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let mut engine = InputEngine::new(None);
        let mut keymap_note = String::new();
        if let Some(path) = &config.keymap {
            match load_keymap_file(path) {
                Ok(map) => {
                    engine.set_keymap(Some(map), Instant::now());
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
        let french = copy.refresh == "Actualiser";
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
            engine,
            keymap_path,
            keymap_note,
            cursor: None,
            grabbed: false,
            french,
            always_on_top: false,
            frameless: false,
            chrome: (false, false),
            record_path: "touchctl.h264".into(),
            recording: false,
            display_on: true,
            clip_seq: 1,
            shot_n: 0,
            active_serial: None,
            retained: None,
            want_shot: false,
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
        self.active_serial = Some(serial.clone());
        let wake_ctx = ctx.clone();
        let request = LaunchRequest {
            serial,
            max_size: self.config.max_size,
            bit_rate: self.config.bit_rate,
            max_fps: self.config.max_fps,
            stay_awake: self.config.stay_awake,
            server_version: SCRCPY_SERVER_VERSION.into(),
            server_jar: SCRCPY_SERVER.to_vec(),
            wake: Arc::new(move || wake_ctx.request_repaint()),
        };
        match Session::spawn(adb, request) {
            Ok(session) => {
                let mut note = self.copy.connecting.to_string();
                if self.recording {
                    match self.record_target() {
                        Ok(path) => {
                            if let Err(err) = session.set_recording(Some(&path)) {
                                self.recording = false;
                                note = format!("{err:#}");
                            }
                        }
                        Err(err) => {
                            self.recording = false;
                            note = err;
                        }
                    }
                }
                self.logs.clear();
                self.resized = false;
                self.retained = None;
                self.phase = Phase::Connecting;
                self.session = Some(session);
                self.status = note;
            }
            Err(err) => self.status = format!("{err:#}"),
        }
    }

    fn stop(&mut self) {
        if let Some(session) = &self.session {
            let _ = session.set_recording(None);
        }
        self.recording = false;
        if let Some(mut session) = self.session.take() {
            session.shutdown();
        }
        self.engine.set_focus(false, Instant::now());
        self.grabbed = false;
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
                    self.engine
                        .set_frame(Size { width, height }, Instant::now());
                    if !self.resized && width > 0 && height > 0 {
                        self.resized = true;
                        let (w, h) = fit_window(width, height);
                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
                    }
                }
                SessionEvent::Clipboard(text) => {
                    ctx.copy_text(text.clone());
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
        self.engine.set_focus(keyboard, Instant::now());
        self.sync_cursor(ui.ctx());
        if keyboard
            && !self.engine.game_mode()
            && ui.input(|i| i.key_pressed(egui::Key::Escape))
            && self.session.is_some()
        {
            self.stop();
            self.sync_cursor(ui.ctx());
        }
        self.take_drops(ui);
        self.apply_chrome(ui.ctx());
        let mirroring = matches!(self.phase, Phase::Mirroring);
        if mirroring {
            ui.horizontal(|ui| {
                self.paint_bar(ui);
                let rect = ui.available_rect_before_wrap();
                ui.allocate_rect(rect, egui::Sense::hover());
                self.paint_video(ui, rect);
                self.feed_input(ui, rect);
                self.flush_input(ui.ctx());
                self.paint_mode(ui, rect);
            });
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
    fn paint_video(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
        let frame = self
            .session
            .as_ref()
            .and_then(|session| session.take_frame())
            .map(Arc::new);
        if let Some(frame) = frame.as_ref() {
            self.retained = Some(Arc::clone(frame));
        }
        if self.want_shot {
            self.want_shot = false;
            if let Some(frame) = &self.retained {
                self.shot_n = self.shot_n.saturating_add(1);
                let path = std::path::PathBuf::from(format!("touchctl-{}.png", self.shot_n));
                match write_png(&path, frame) {
                    Ok(()) => self.status = path.display().to_string(),
                    Err(err) => self.status = err,
                }
            }
        }
        let renderer = Arc::clone(&self.renderer);
        let callback = egui::PaintCallback {
            rect,
            callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                let viewport = info.viewport_in_pixels();
                renderer.lock().expect("gl").paint(
                    painter.gl(),
                    viewport.width_px,
                    viewport.height_px,
                    frame.as_deref(),
                );
            })),
        };
        ui.painter().add(callback);
    }

    fn feed_input(&mut self, ui: &egui::Ui, rect: egui::Rect) {
        let now = Instant::now();
        let view = Size {
            width: rect.width().round().max(0.0) as u32,
            height: rect.height().round().max(0.0) as u32,
        };
        self.engine.set_show(view);
        let frame = self.engine.frame_size();
        let events: Vec<egui::Event> = ui.input(|input| input.events.clone());
        for event in events {
            match event {
                egui::Event::Text(text) => {
                    if self.engine.is_switch(HostKey::QuoteLeft) && (text == "`" || text == "~") {
                        continue;
                    }
                    self.engine.text(&text, now);
                }
                egui::Event::Key {
                    key,
                    pressed,
                    repeat,
                    modifiers,
                    ..
                } => {
                    if repeat {
                        continue;
                    }
                    let host = egui_key(key);
                    let switch = host.is_some_and(|key| self.engine.is_switch(key));
                    if !self.engine.game_mode()
                        && produces_text(key)
                        && !modifiers.command
                        && !modifiers.alt
                        && !switch
                    {
                        continue;
                    }
                    if let Some(host) = host {
                        self.engine.key(host, pressed, now);
                    }
                }
                egui::Event::PointerMoved(pos) => self.cursor = Some(pos),
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    ..
                } => {
                    self.cursor = Some(pos);
                    if !rect.contains(pos) {
                        continue;
                    }
                    if let Some(mouse) = egui_button(button) {
                        let at = map_pointer(pos, rect, view, frame);
                        self.engine.mouse_button(mouse, pressed, at, now);
                    }
                }
                egui::Event::MouseMoved(delta) => {
                    self.engine.mouse_delta(delta.x, delta.y, now);
                }
                egui::Event::Copy => {
                    if !self.engine.game_mode() {
                        self.send_raw(&encode_get_clipboard(1));
                    }
                }
                egui::Event::Paste(text) => {
                    if !self.engine.game_mode() && !text.is_empty() {
                        self.clip_seq = self.clip_seq.saturating_add(1);
                        self.send_raw(&encode_set_clipboard(self.clip_seq, true, &text));
                    }
                }
                egui::Event::MouseWheel { unit, delta, .. } => {
                    let scale = match unit {
                        egui::MouseWheelUnit::Line => 1.0,
                        egui::MouseWheelUnit::Point => 1.0 / 40.0,
                        egui::MouseWheelUnit::Page => 4.0,
                    };
                    let pos = self.cursor.unwrap_or(rect.center());
                    if !rect.contains(pos) {
                        continue;
                    }
                    if let Some(at) = map_pointer(pos, rect, view, frame) {
                        self.engine
                            .mouse_wheel(at, delta.x * scale, delta.y * scale, now);
                    }
                }
                _ => {}
            }
        }
    }

    fn flush_input(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let actions = self.engine.poll(now);
        if let Some(session) = &self.session {
            for action in actions {
                let bytes = encode_action(&action);
                if let Err(err) = session.send_control(&bytes) {
                    push_log(&mut self.logs, format!("input: {err:#}"));
                }
            }
        }
        self.sync_cursor(ctx);
        if let Some(when) = self.engine.next_wake() {
            ctx.request_repaint_after(when.saturating_duration_since(now));
        }
    }

    fn sync_cursor(&mut self, ctx: &egui::Context) {
        let want = self.engine.cursor_grabbed() && matches!(self.phase, Phase::Mirroring);
        if want == self.grabbed {
            return;
        }
        self.grabbed = want;
        ctx.send_viewport_cmd(egui::ViewportCommand::CursorGrab(if want {
            egui::CursorGrab::Locked
        } else {
            egui::CursorGrab::None
        }));
        ctx.send_viewport_cmd(egui::ViewportCommand::CursorVisible(!want));
    }

    fn paint_mode(&self, ui: &egui::Ui, rect: egui::Rect) {
        let label = if self.engine.game_mode() {
            Some(self.copy.game_mode)
        } else if self.engine.keymap_loaded() {
            Some(self.copy.free_mouse)
        } else {
            None
        };
        if let Some(label) = label {
            ui.painter().text(
                rect.left_top() + egui::vec2(8.0, 6.0),
                egui::Align2::LEFT_TOP,
                label,
                egui::FontId::proportional(13.0),
                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 210),
            );
        }
        if !self.status.is_empty() {
            ui.painter().text(
                rect.left_bottom() + egui::vec2(8.0, -8.0),
                egui::Align2::LEFT_BOTTOM,
                &self.status,
                egui::FontId::proportional(13.0),
                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 210),
            );
        }
    }

    fn paint_bar(&mut self, ui: &mut egui::Ui) {
        let french = self.french;
        let recording = self.recording;
        let display_on = self.display_on;
        let mut clicked = None;
        ui.vertical(|ui| {
            ui.set_min_width(56.0);
            ui.set_max_width(56.0);
            egui::ScrollArea::vertical().show(ui, |ui| {
                for button in TOOLS {
                    let tip = if french { button.tip_fr } else { button.tip_en };
                    let on = match button.tool {
                        Tool::Record => recording,
                        Tool::ScreenOn => display_on,
                        Tool::ScreenOff => !display_on,
                        _ => false,
                    };
                    let response = ui
                        .add_sized([52.0, 28.0], egui::Button::new(button.label).selected(on))
                        .on_hover_text(tip);
                    if response.clicked() {
                        clicked = Some(button.tool);
                    }
                }
            });
        });
        if let Some(tool) = clicked {
            self.tool(tool);
        }
    }

    fn tool(&mut self, tool: Tool) {
        let now = Instant::now();
        match tool {
            Tool::Notify => self.send_raw(&encode_expand_notification_panel()),
            Tool::Settings => self.send_raw(&encode_expand_settings_panel()),
            Tool::Collapse => self.send_raw(&encode_collapse_panels()),
            Tool::Rotate => self.send_raw(&encode_rotate_device()),
            Tool::ScreenOn => {
                self.display_on = true;
                self.send_raw(&encode_set_display_power(true));
            }
            Tool::ScreenOff => {
                self.display_on = false;
                self.send_raw(&encode_set_display_power(false));
            }
            Tool::Power => self.engine.tap_key(AKEYCODE_POWER, now),
            Tool::VolUp => self.engine.tap_key(AKEYCODE_VOLUME_UP, now),
            Tool::VolDown => self.engine.tap_key(AKEYCODE_VOLUME_DOWN, now),
            Tool::Apps => self.engine.tap_key(AKEYCODE_APP_SWITCH, now),
            Tool::Menu => self.engine.tap_key(AKEYCODE_MENU, now),
            Tool::Home => self.engine.tap_key(AKEYCODE_HOME, now),
            Tool::Back => self.engine.tap_key(AKEYCODE_BACK, now),
            Tool::Shot => self.want_shot = true,
            Tool::Record => self.toggle_record(),
            Tool::Clip => self.send_raw(&encode_get_clipboard(1)),
        }
    }

    fn record_target(&self) -> Result<PathBuf, String> {
        let path = self.record_path.trim();
        if path.is_empty() {
            Err(if self.french {
                "Chemin d’enregistrement vide.".into()
            } else {
                "Recording path is empty.".into()
            })
        } else {
            Ok(PathBuf::from(path))
        }
    }

    fn toggle_record(&mut self) {
        let next = !self.recording;
        let path = if next {
            match self.record_target() {
                Ok(path) => path,
                Err(err) => {
                    self.recording = false;
                    self.status = err;
                    return;
                }
            }
        } else {
            PathBuf::new()
        };
        if let Some(session) = &self.session {
            let target = if next { Some(path.as_path()) } else { None };
            if let Err(err) = session.set_recording(target) {
                self.recording = false;
                self.status = format!("{err:#}");
                return;
            }
        }
        self.recording = next;
        if next {
            self.status = path.display().to_string();
        }
    }

    fn send_raw(&mut self, bytes: &[u8]) {
        if let Some(session) = &self.session {
            if let Err(err) = session.send_control(bytes) {
                self.status = format!("{err:#}");
            }
        }
    }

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

    fn take_drops(&mut self, ui: &egui::Ui) {
        let files = ui.input(|input| input.raw.dropped_files.clone());
        if files.is_empty() {
            return;
        }
        let Some(serial) = self.drop_serial() else {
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
        if let Some(serial) = &self.active_serial {
            if self.session.is_some() {
                return Some(serial.clone());
            }
        }
        self.selected
            .and_then(|index| self.devices.get(index))
            .filter(|device| device.ready())
            .map(|device| device.serial.clone())
    }

    fn load_keymap(&mut self) {
        let path = PathBuf::from(self.keymap_path.trim());
        match load_keymap_file(&path) {
            Ok(map) => {
                self.engine.set_keymap(Some(map), Instant::now());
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

fn load_keymap_file(path: &std::path::Path) -> Result<KeyMap, String> {
    let text = std::fs::read_to_string(path).map_err(|err| format!("{}: {err}", path.display()))?;
    KeyMap::parse(&text)
}

fn map_pointer(
    pos: egui::Pos2,
    rect: egui::Rect,
    view: Size,
    frame: Size,
) -> Option<touchctl_core::geom::Point> {
    window_to_frame(pos.x - rect.min.x, pos.y - rect.min.y, view, frame)
}

fn encode_action(action: &DueAction) -> Vec<u8> {
    match action {
        DueAction::Touch {
            phase,
            pointer_id,
            at,
            screen,
        } => encode_touch(
            *phase,
            *pointer_id,
            at.x,
            at.y,
            u16_dim(screen.width),
            u16_dim(screen.height),
            1.0,
            0,
            0,
        ),
        DueAction::Key { down, keycode } => encode_keycode(u8::from(!down), *keycode, 0, 0),
        DueAction::Text(text) => encode_text(text),
        DueAction::Scroll { at, h, v, screen } => encode_scroll(
            at.x,
            at.y,
            u16_dim(screen.width),
            u16_dim(screen.height),
            *h,
            *v,
            0,
        ),
    }
}

fn u16_dim(value: u32) -> u16 {
    value.min(u16::MAX as u32) as u16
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
        (width as f32 * scale).max(320.0) + 60.0,
        (height as f32 * scale).max(240.0),
    )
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
            esc: "Échap ferme le miroir hors mode jeu. ~ bascule la souris libre. Le clavier n’est pris que dans cette fenêtre.",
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
            esc: "Esc closes the mirror outside game mode. ~ toggles the free mouse. Keys are taken only while this window is focused.",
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
    use super::safe_name;
    use std::path::Path;

    #[test]
    fn dropped_name_stays_a_single_path_segment() {
        assert_eq!(safe_name(Path::new("/tmp/App-1.apk")), "App-1.apk");
        assert_eq!(safe_name(Path::new("a b/../x?.apk")), "x_.apk");
        assert_eq!(safe_name(Path::new("..")), "drop.bin");
    }
}
