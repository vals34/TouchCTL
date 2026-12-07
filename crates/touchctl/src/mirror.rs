//! One device window. The picker stays in the root viewport; each mirror is its own.

use crate::bar::{Tool, TOOLS};
use crate::host_keys::{egui_button, egui_key, produces_text};
use crate::shot::write_png;
use crate::video_gl::VideoRenderer;
use eframe::egui;
use eframe::egui_glow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;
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
use touchctl_core::geom::{window_to_frame, Point, Size, WindowFocus};
use touchctl_core::server::SCRCPY_SERVER_VERSION;
use touchctl_core::{
    Adb, DueAction, HostKey, InputEngine, KeyMap, LaunchRequest, Session, SessionEvent, VideoFrame,
};

/// Something the focused mirror already sent to itself, to replay on the group.
#[derive(Clone)]
pub enum Fan {
    Raw(Vec<u8>),
    Actions(Vec<DueAction>),
}

pub struct Shown {
    pub fans: Vec<Fan>,
    pub drops: Vec<egui::DroppedFileHandle>,
}

pub struct MirrorText<'a> {
    pub french: bool,
    pub connecting: &'a str,
    pub free_mouse: &'a str,
    pub game_mode: &'a str,
    pub group: &'a str,
}

pub struct Mirror {
    pub serial: String,
    pub title: String,
    session: Session,
    engine: InputEngine,
    renderer: Arc<Mutex<Option<VideoRenderer>>>,
    pub status: String,
    resized: bool,
    pending_size: Option<egui::Vec2>,
    cursor: Option<egui::Pos2>,
    grabbed: bool,
    pub grouped: bool,
    pub recording: bool,
    record_path: PathBuf,
    display_on: bool,
    clip_seq: u64,
    shot_n: u32,
    retained: Option<Arc<VideoFrame>>,
    want_shot: bool,
    pub closing: bool,
    connected: bool,
}

pub struct OpenMirror {
    pub serial: String,
    pub adb: Adb,
    pub max_size: u32,
    pub bit_rate: u32,
    pub max_fps: u32,
    pub stay_awake: bool,
    pub keymap: Option<KeyMap>,
    pub record: bool,
    pub record_template: String,
    pub wake: Arc<dyn Fn() + Send + Sync>,
}

impl Mirror {
    pub fn open(args: OpenMirror) -> Result<Self, String> {
        let record_path = recording_file(&args.record_template, &args.serial);
        let mut engine = InputEngine::new(args.keymap);
        engine.set_focus(false, Instant::now());
        let request = LaunchRequest {
            serial: args.serial.clone(),
            max_size: args.max_size,
            bit_rate: args.bit_rate,
            max_fps: args.max_fps,
            stay_awake: args.stay_awake,
            server_version: SCRCPY_SERVER_VERSION.into(),
            server_jar: SCRCPY_SERVER.to_vec(),
            wake: args.wake,
        };
        let session = Session::spawn(args.adb, request).map_err(|err| format!("{err:#}"))?;
        let mut recording = args.record;
        let mut status = String::new();
        if recording {
            if let Err(err) = session.set_recording(Some(&record_path)) {
                recording = false;
                status = format!("{err:#}");
            }
        }
        Ok(Self {
            title: format!("TouchCTL — {}", args.serial),
            serial: args.serial,
            session,
            engine,
            renderer: Arc::new(Mutex::new(None)),
            status,
            resized: false,
            pending_size: None,
            cursor: None,
            grabbed: false,
            grouped: false,
            recording,
            record_path,
            display_on: true,
            clip_seq: 1,
            shot_n: 0,
            retained: None,
            want_shot: false,
            closing: false,
            connected: false,
        })
    }

    pub fn viewport_id(&self) -> egui::ViewportId {
        egui::ViewportId::from_hash_of(("touchctl-mirror", self.serial.as_str()))
    }

    pub fn builder(&mut self, top: bool, bare: bool) -> egui::ViewportBuilder {
        let level = if top {
            egui::WindowLevel::AlwaysOnTop
        } else {
            egui::WindowLevel::Normal
        };
        let mut builder = egui::ViewportBuilder::default()
            .with_title(&self.title)
            .with_min_inner_size([400.0, 280.0])
            .with_window_level(level)
            .with_decorations(!bare);
        if let Some(size) = self.pending_size.take() {
            builder = builder.with_inner_size(size);
        }
        builder
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        for event in self.session.poll() {
            match event {
                // Server chatter stays off the video. Capture, recording, input
                // errors and `Failed` are the only lines that fill `status`.
                SessionEvent::Log(line) => eprintln!("{line}"),
                SessionEvent::Connected { device_name } => {
                    self.connected = true;
                    self.title = format!("TouchCTL — {device_name}");
                    if self.status.is_empty() {
                        self.status.clear();
                    }
                }
                SessionEvent::FrameSize { width, height } => {
                    self.engine
                        .set_frame(Size { width, height }, Instant::now());
                    if !self.resized && width > 0 && height > 0 {
                        self.resized = true;
                        let (w, h) = fit_window(width, height);
                        self.pending_size = Some(egui::vec2(w, h));
                    }
                }
                SessionEvent::Clipboard(text) => {
                    ctx.copy_text(text.clone());
                    self.status = format!("clipboard ({} bytes)", text.len());
                }
                SessionEvent::Failed(msg) => {
                    self.closing = true;
                    if !msg.is_empty() {
                        self.status = msg;
                    }
                }
                SessionEvent::Stopped => self.closing = true,
            }
        }
    }

    pub fn shutdown(&mut self) {
        let _ = self.session.set_recording(None);
        self.session.shutdown();
        self.engine.set_focus(false, Instant::now());
        self.grabbed = false;
    }

    pub fn set_keymap(&mut self, keymap: Option<KeyMap>) {
        self.engine.set_keymap(keymap, Instant::now());
    }

    pub fn frame_size(&self) -> Size {
        self.engine.frame_size()
    }

    pub fn send_control(&self, bytes: &[u8]) {
        let _ = self.session.send_control(bytes);
    }

    /// Draw this window. Returned fans were already sent here and should be replayed
    /// on the other grouped mirrors. Drops belong to this device.
    pub fn show(&mut self, ui: &mut egui::Ui, text: &MirrorText) -> Shown {
        let drops = ui.input(|input| input.raw.dropped_files.clone());
        if ui.input(|i| i.viewport().close_requested()) {
            self.closing = true;
        }
        let focused = ui.input(|i| i.viewport().focused.unwrap_or(true));
        let keyboard = WindowFocus { focused }.accepts_keyboard();
        self.engine.set_focus(keyboard, Instant::now());
        self.sync_cursor(ui.ctx());
        if self.closing {
            self.paint_shutdown(ui);
            return Shown {
                fans: Vec::new(),
                drops,
            };
        }
        if keyboard && !self.engine.game_mode() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.closing = true;
            self.sync_cursor(ui.ctx());
            self.paint_shutdown(ui);
            return Shown {
                fans: Vec::new(),
                drops,
            };
        }
        let mut fans = Vec::new();
        // `ui.horizontal` starts the row at `interact_size.y` (~20 px). A portrait
        // frame letterboxed into that strip is a ~20×45 thumbnail at the top.
        // A side panel keeps the toolbar at ~56 px and gives the video the rest.
        let bar = egui::Panel::left(("touchctl-bar", self.serial.as_str()))
            .exact_size(56.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::NONE);
        bar.show(ui, |ui| {
            self.paint_bar(ui, text.french, &mut fans);
        });
        let video = egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let rect = ui.max_rect();
                ui.allocate_rect(rect, egui::Sense::hover());
                self.paint_video(ui, rect);
                self.feed_input(ui, rect, &mut fans);
                self.flush_input(ui.ctx(), &mut fans);
                self.paint_mode(ui, rect, text);
                rect
            });
        if !self.connected {
            ui.painter().text(
                video.inner.center(),
                egui::Align2::CENTER_CENTER,
                text.connecting,
                egui::FontId::proportional(16.0),
                egui::Color32::WHITE,
            );
        }
        Shown { fans, drops }
    }

    fn paint_shutdown(&mut self, ui: &mut egui::Ui) {
        let renderer = Arc::clone(&self.renderer);
        let callback = egui::PaintCallback {
            rect: ui.max_rect(),
            callback: Arc::new(egui_glow::CallbackFn::new(move |_info, painter| {
                if let Some(renderer) = renderer.lock().expect("gl").as_mut() {
                    renderer.destroy(painter.gl());
                }
                *renderer.lock().expect("gl") = None;
            })),
        };
        ui.painter().add(callback);
    }

    fn paint_video(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
        let frame = self.session.take_frame().map(Arc::new);
        if let Some(frame) = frame.as_ref() {
            self.retained = Some(Arc::clone(frame));
        }
        if self.want_shot {
            self.want_shot = false;
            if let Some(frame) = &self.retained {
                self.shot_n = self.shot_n.saturating_add(1);
                let path = shot_path(&self.serial, self.shot_n);
                self.status = match write_png(&path, frame) {
                    Ok(()) => path.display().to_string(),
                    Err(err) => err,
                };
            }
        }
        let renderer = Arc::clone(&self.renderer);
        let callback = egui::PaintCallback {
            rect,
            callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
                let mut slot = renderer.lock().expect("gl");
                if slot.is_none() {
                    *slot = Some(VideoRenderer::new(painter.gl()));
                }
                // Physical pixels of this callback. Clicks stay in egui points.
                let viewport = info.viewport_in_pixels();
                if let Some(renderer) = slot.as_mut() {
                    renderer.paint(
                        painter.gl(),
                        viewport.width_px,
                        viewport.height_px,
                        frame.as_deref(),
                    );
                }
            })),
        };
        ui.painter().add(callback);
    }

    fn paint_bar(&mut self, ui: &mut egui::Ui, french: bool, fans: &mut Vec<Fan>) {
        let recording = self.recording;
        let display_on = self.display_on;
        let grouped = self.grouped;
        let mut clicked = None;
        ui.vertical(|ui| {
            ui.set_min_width(56.0);
            ui.set_max_width(56.0);
            egui::ScrollArea::vertical().show(ui, |ui| {
                for button in TOOLS {
                    let tip = if french { button.tip_fr } else { button.tip_en };
                    let on = match button.tool {
                        Tool::Group => grouped,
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
            if let Some(fan) = self.tool(tool) {
                fans.push(fan);
            }
        }
    }

    fn tool(&mut self, tool: Tool) -> Option<Fan> {
        let now = Instant::now();
        let raw = |bytes: Vec<u8>, mirror: &mut Mirror| -> Option<Fan> {
            mirror.send(&bytes);
            mirror.share_raw(bytes)
        };
        match tool {
            Tool::Group => {
                self.grouped = !self.grouped;
                None
            }
            Tool::Notify => raw(encode_expand_notification_panel(), self),
            Tool::Settings => raw(encode_expand_settings_panel(), self),
            Tool::Collapse => raw(encode_collapse_panels(), self),
            Tool::Rotate => raw(encode_rotate_device(), self),
            Tool::ScreenOn => {
                self.display_on = true;
                raw(encode_set_display_power(true), self)
            }
            Tool::ScreenOff => {
                self.display_on = false;
                raw(encode_set_display_power(false), self)
            }
            Tool::Power => {
                self.engine.tap_key(AKEYCODE_POWER, now);
                None
            }
            Tool::VolUp => {
                self.engine.tap_key(AKEYCODE_VOLUME_UP, now);
                None
            }
            Tool::VolDown => {
                self.engine.tap_key(AKEYCODE_VOLUME_DOWN, now);
                None
            }
            Tool::Apps => {
                self.engine.tap_key(AKEYCODE_APP_SWITCH, now);
                None
            }
            Tool::Menu => {
                self.engine.tap_key(AKEYCODE_MENU, now);
                None
            }
            Tool::Home => {
                self.engine.tap_key(AKEYCODE_HOME, now);
                None
            }
            Tool::Back => {
                self.engine.tap_key(AKEYCODE_BACK, now);
                None
            }
            Tool::Shot => {
                self.want_shot = true;
                None
            }
            Tool::Record => {
                self.toggle_record();
                None
            }
            Tool::Clip => {
                self.send(&encode_get_clipboard(1));
                None
            }
        }
    }

    fn share_raw(&self, bytes: Vec<u8>) -> Option<Fan> {
        if self.grouped {
            Some(Fan::Raw(bytes))
        } else {
            None
        }
    }

    fn toggle_record(&mut self) {
        let next = !self.recording;
        if let Err(err) = self.session.set_recording(if next {
            Some(self.record_path.as_path())
        } else {
            None
        }) {
            self.recording = false;
            self.status = format!("{err:#}");
            return;
        }
        self.recording = next;
        if next {
            self.status = self.record_path.display().to_string();
        }
    }

    fn send(&mut self, bytes: &[u8]) {
        if let Err(err) = self.session.send_control(bytes) {
            self.status = format!("{err:#}");
        }
    }

    fn feed_input(&mut self, ui: &egui::Ui, rect: egui::Rect, fans: &mut Vec<Fan>) {
        let now = Instant::now();
        // Points, the same space as pointer positions (HiDPI-safe). The GL
        // viewport above is `viewport_in_pixels`, not this size.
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
                        self.send(&encode_get_clipboard(1));
                    }
                }
                egui::Event::Paste(text) => {
                    if !self.engine.game_mode() && !text.is_empty() {
                        self.clip_seq = self.clip_seq.saturating_add(1);
                        let bytes = encode_set_clipboard(self.clip_seq, true, &text);
                        self.send(&bytes);
                        if let Some(fan) = self.share_raw(bytes) {
                            fans.push(fan);
                        }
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

    fn flush_input(&mut self, ctx: &egui::Context, fans: &mut Vec<Fan>) {
        let now = Instant::now();
        let actions = self.engine.poll(now);
        for action in &actions {
            let bytes = encode_action(action);
            if let Err(err) = self.session.send_control(&bytes) {
                self.status = format!("input: {err:#}");
            }
        }
        if self.grouped && !actions.is_empty() {
            fans.push(Fan::Actions(actions));
        }
        self.sync_cursor(ctx);
        if let Some(when) = self.engine.next_wake() {
            ctx.request_repaint_after(when.saturating_duration_since(now));
        }
    }

    fn sync_cursor(&mut self, ctx: &egui::Context) {
        let want = self.engine.cursor_grabbed() && self.connected && !self.closing;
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

    fn paint_mode(&self, ui: &egui::Ui, rect: egui::Rect, text: &MirrorText<'_>) {
        let label = if self.engine.game_mode() {
            Some(text.game_mode)
        } else if self.engine.keymap_loaded() {
            Some(text.free_mouse)
        } else if self.grouped {
            Some(text.group)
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
}

pub fn replay(fan: &Fan, to: Size) -> Vec<Vec<u8>> {
    match fan {
        Fan::Raw(bytes) => vec![bytes.clone()],
        Fan::Actions(actions) => actions
            .iter()
            .filter_map(|action| retarget(action, to))
            .map(|action| encode_action(&action))
            .collect(),
    }
}

fn retarget(action: &DueAction, to: Size) -> Option<DueAction> {
    match action {
        DueAction::Key { .. } | DueAction::Text(_) => Some(action.clone()),
        DueAction::Touch {
            phase,
            pointer_id,
            at,
            screen,
        } => scale_point(*at, *screen, to).map(|at| DueAction::Touch {
            phase: *phase,
            pointer_id: *pointer_id,
            at,
            screen: to,
        }),
        DueAction::Scroll { at, h, v, screen } => {
            scale_point(*at, *screen, to).map(|at| DueAction::Scroll {
                at,
                h: *h,
                v: *v,
                screen: to,
            })
        }
    }
}

fn scale_point(at: Point, from: Size, to: Size) -> Option<Point> {
    if from.width == 0 || from.height == 0 || to.width == 0 || to.height == 0 {
        return None;
    }
    Some(Point {
        x: (at.x as f32 * to.width as f32 / from.width as f32).round() as i32,
        y: (at.y as f32 * to.height as f32 / from.height as f32).round() as i32,
    })
}

pub fn recording_file(template: &str, serial: &str) -> PathBuf {
    let template = template.trim();
    let template = if template.is_empty() {
        "touchctl.h264"
    } else {
        template
    };
    let path = Path::new(template);
    let stem = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("touchctl");
    let ext = path
        .extension()
        .and_then(|name| name.to_str())
        .unwrap_or("h264");
    path.with_file_name(format!("{stem}-{}.{ext}", serial_tag(serial)))
}

fn serial_tag(serial: &str) -> String {
    let mut out = String::new();
    for ch in serial.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "device".into()
    } else {
        out
    }
}

fn shot_path(serial: &str, n: u32) -> PathBuf {
    PathBuf::from(format!("touchctl-{}-{n}.png", serial_tag(serial)))
}

fn fit_window(width: u32, height: u32) -> (f32, f32) {
    let scale = (1280.0 / width as f32).min(800.0 / height as f32).min(1.0);
    (
        (width as f32 * scale).max(320.0) + 60.0,
        (height as f32 * scale).max(240.0),
    )
}

fn map_pointer(pos: egui::Pos2, rect: egui::Rect, view: Size, frame: Size) -> Option<Point> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use touchctl_core::geom::TouchPhase;

    #[test]
    fn recording_names_include_the_serial() {
        assert_eq!(
            recording_file("touchctl.h264", "emulator-5554"),
            PathBuf::from("touchctl-emulator-5554.h264")
        );
        assert_eq!(
            recording_file("clips/a.h264", "192.168.1.5:5555"),
            PathBuf::from("clips/a-192_168_1_5_5555.h264")
        );
    }

    #[test]
    fn grouped_touch_scales_to_the_other_frame() {
        let action = DueAction::Touch {
            phase: TouchPhase::Move,
            pointer_id: 64,
            at: Point { x: 100, y: 50 },
            screen: Size {
                width: 200,
                height: 100,
            },
        };
        let scaled = retarget(
            &action,
            Size {
                width: 600,
                height: 300,
            },
        )
        .expect("scaled");
        match scaled {
            DueAction::Touch { at, screen, .. } => {
                assert_eq!(at, Point { x: 300, y: 150 });
                assert_eq!(
                    screen,
                    Size {
                        width: 600,
                        height: 300
                    }
                );
            }
            _ => panic!("touch"),
        }
        let out = replay(
            &Fan::Actions(vec![action]),
            Size {
                width: 600,
                height: 300,
            },
        );
        assert_eq!(out.len(), 1);
        let key = DueAction::Key {
            down: true,
            keycode: 3,
        };
        let keys = replay(
            &Fan::Actions(vec![key]),
            Size {
                width: 0,
                height: 0,
            },
        );
        assert_eq!(keys.len(), 1);
        let skipped = replay(
            &Fan::Actions(vec![DueAction::Touch {
                phase: TouchPhase::Down,
                pointer_id: 1,
                at: Point { x: 1, y: 1 },
                screen: Size {
                    width: 10,
                    height: 10,
                },
            }]),
            Size {
                width: 0,
                height: 0,
            },
        );
        assert!(skipped.is_empty());
    }
}
