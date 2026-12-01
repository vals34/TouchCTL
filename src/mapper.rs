//! Pointer state machine: tap, hold, WASD joystick, mouse-look aim.
//!
//! All positions in this module are 0–1 ratios. Pixel conversion happens
//! when the commands are encoded / sent.

use crate::coords::{px_to_ratio, to_pixels, Screen};
use crate::keys::JoyDir;
use crate::profile::{is_joystick_action, normalize_key, KeyBinding, MappingProfile};
use crate::protocol::{ACTION_DOWN, ACTION_MOVE, ACTION_UP, POINTER_AIM, POINTER_DYNAMIC_START, POINTER_JOYSTICK};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TouchCmd {
    pub action: u8,
    pub pointer_id: u64,
    pub x: i32,
    pub y: i32,
}

impl TouchCmd {
    pub fn down(id: u64, x: i32, y: i32) -> Self {
        Self { action: ACTION_DOWN, pointer_id: id, x, y }
    }
    pub fn up(id: u64, x: i32, y: i32) -> Self {
        Self { action: ACTION_UP, pointer_id: id, x, y }
    }
    pub fn mv(id: u64, x: i32, y: i32) -> Self {
        Self { action: ACTION_MOVE, pointer_id: id, x, y }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct JoyKeys {
    up: bool,
    down: bool,
    left: bool,
    right: bool,
}

impl JoyKeys {
    fn any(self) -> bool {
        self.up || self.down || self.left || self.right
    }

    fn set(&mut self, dir: JoyDir, down: bool) {
        match dir {
            JoyDir::Up => self.up = down,
            JoyDir::Down => self.down = down,
            JoyDir::Left => self.left = down,
            JoyDir::Right => self.right = down,
        }
    }
}

/// Digital WASD (or arrows) → unit vector in screen space (y grows down).
/// Combined directions are normalized so W+D is a true diagonal, not longer
/// than a cardinal.
pub fn joystick_vector(up: bool, down: bool, left: bool, right: bool) -> (f32, f32) {
    let mut dx = (i8::from(right) - i8::from(left)) as f32;
    let mut dy = (i8::from(down) - i8::from(up)) as f32;
    let len = (dx * dx + dy * dy).sqrt();
    if len > 0.0 {
        dx /= len;
        dy /= len;
    }
    (dx, dy)
}

/// Place the stick finger. `dx,dy` is a (possibly non-unit) offset in ratio
/// space relative to the centre. Inside the dead zone the finger stays on
/// the centre; outside it is clamped to `radius`.
pub fn joystick_target(
    cx: f32,
    cy: f32,
    radius: f32,
    deadzone: f32,
    dx: f32,
    dy: f32,
) -> (f32, f32) {
    let len = (dx * dx + dy * dy).sqrt();
    let dead = (deadzone * radius).abs();
    if len <= dead || radius <= 0.0 {
        return (cx, cy);
    }
    let scale = (len / radius).clamp(0.0, 1.0);
    (cx + dx / len * radius * scale, cy + dy / len * radius * scale)
}

pub struct Mapper {
    profile: MappingProfile,
    screen: Screen,
    joy: JoyKeys,
    joy_down: bool,
    joy_pos: (i32, i32),
    aim_down: bool,
    aim_pos: (i32, i32),
    last_mouse: Option<(i32, i32)>,
    /// Independent holds (and in-flight taps live only as issued commands).
    holds: HashMap<String, (u64, i32, i32)>,
    next_id: u64,
    /// Last log of an unknown action, so we only print it once per key.
    unknown_logged: HashMap<String, ()>,
}

impl Mapper {
    pub fn new(profile: MappingProfile, screen: Screen) -> Self {
        Self {
            profile,
            screen,
            joy: JoyKeys::default(),
            joy_down: false,
            joy_pos: (0, 0),
            aim_down: false,
            aim_pos: (0, 0),
            last_mouse: None,
            holds: HashMap::new(),
            next_id: POINTER_DYNAMIC_START,
            unknown_logged: HashMap::new(),
        }
    }

    fn px(&self, x: f32, y: f32) -> (i32, i32) {
        to_pixels(x, y, self.screen.width, self.screen.height)
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        if self.next_id > 1_000_000 {
            // Keep ids out of the reserved mouse range; wrap the dynamic pool.
            self.next_id = POINTER_DYNAMIC_START;
        }
        id
    }

    fn binding(&self, key: &str) -> Option<&KeyBinding> {
        let k = normalize_key(key);
        self.profile
            .bindings
            .iter()
            .find(|b| normalize_key(&b.key) == k)
    }

    pub fn on_press(&mut self, key: &str) -> Vec<TouchCmd> {
        let Some(binding) = self.binding(key).cloned() else {
            return Vec::new();
        };
        let action = binding.action.to_ascii_lowercase();
        match action.as_str() {
            "tap" => {
                let (x, y) = self.px(binding.x, binding.y);
                let id = self.alloc_id();
                // A tap is a down+up pulse. Real hold is the "hold" action.
                vec![TouchCmd::down(id, x, y), TouchCmd::up(id, x, y)]
            }
            "hold" => {
                if self.holds.contains_key(&normalize_key(key)) {
                    return Vec::new();
                }
                let (x, y) = self.px(binding.x, binding.y);
                let id = self.alloc_id();
                self.holds.insert(normalize_key(key), (id, x, y));
                vec![TouchCmd::down(id, x, y)]
            }
            "joystick" | "joy" => {
                let dir = crate::keys::parse_joy_dir(binding.dir.as_deref(), &binding.key);
                if let Some(dir) = dir {
                    self.joy.set(dir, true);
                    self.sync_joystick()
                } else {
                    eprintln!(
                        "joystick binding '{}' has no direction (set dir: up/down/left/right)",
                        binding.key
                    );
                    Vec::new()
                }
            }
            "aim" => self.start_aim(),
            other => {
                let k = normalize_key(key);
                if self.unknown_logged.insert(k, ()).is_none() {
                    eprintln!("action '{other}' is not implemented yet (key '{}')", binding.key);
                }
                Vec::new()
            }
        }
    }

    pub fn on_release(&mut self, key: &str) -> Vec<TouchCmd> {
        let Some(binding) = self.binding(key).cloned() else {
            return Vec::new();
        };
        let action = binding.action.to_ascii_lowercase();
        match action.as_str() {
            "hold" => {
                if let Some((id, x, y)) = self.holds.remove(&normalize_key(key)) {
                    vec![TouchCmd::up(id, x, y)]
                } else {
                    Vec::new()
                }
            }
            "joystick" | "joy" => {
                if let Some(dir) = crate::keys::parse_joy_dir(binding.dir.as_deref(), &binding.key)
                {
                    self.joy.set(dir, false);
                    self.sync_joystick()
                } else {
                    Vec::new()
                }
            }
            "aim" => self.end_aim(),
            _ => Vec::new(),
        }
    }

    /// Relative mouse-look: only produces MOVE events while the aim finger
    /// is down. `mouse_px` is the desktop cursor position in pixels.
    pub fn on_mouse_move(&mut self, mouse_px: (i32, i32)) -> Vec<TouchCmd> {
        let last = self.last_mouse.replace(mouse_px);
        if !self.aim_down {
            return Vec::new();
        }
        let Some(last) = last else {
            return Vec::new();
        };
        let dx = (mouse_px.0 - last.0) as f32 * self.profile.aim_sensitivity;
        let dy = (mouse_px.1 - last.1) as f32 * self.profile.aim_sensitivity;
        if dx == 0.0 && dy == 0.0 {
            return Vec::new();
        }
        let w = self.screen.width.max(1);
        let h = self.screen.height.max(1);
        let nx = (self.aim_pos.0 as f32 + dx).round() as i32;
        let ny = (self.aim_pos.1 as f32 + dy).round() as i32;
        let nx = nx.clamp(0, w as i32 - 1);
        let ny = ny.clamp(0, h as i32 - 1);
        if (nx, ny) == self.aim_pos {
            return Vec::new();
        }
        self.aim_pos = (nx, ny);
        vec![TouchCmd::mv(POINTER_AIM, nx, ny)]
    }

    fn start_aim(&mut self) -> Vec<TouchCmd> {
        if self.aim_down {
            return Vec::new();
        }
        let b = self
            .profile
            .bindings
            .iter()
            .find(|b| b.action.eq_ignore_ascii_case("aim"));
        let (x, y) = match b {
            Some(b) => self.px(b.x, b.y),
            None => self.px(0.7, 0.5),
        };
        self.aim_down = true;
        self.aim_pos = (x, y);
        vec![TouchCmd::down(POINTER_AIM, x, y)]
    }

    fn end_aim(&mut self) -> Vec<TouchCmd> {
        if !self.aim_down {
            return Vec::new();
        }
        self.aim_down = false;
        let (x, y) = self.aim_pos;
        vec![TouchCmd::up(POINTER_AIM, x, y)]
    }

    fn sync_joystick(&mut self) -> Vec<TouchCmd> {
        let (cx, cy) = self.profile.joystick_center();
        let radius = self.profile.joystick_radius;
        let dead = self.profile.joystick_deadzone;
        let (vx, vy) = joystick_vector(self.joy.up, self.joy.down, self.joy.left, self.joy.right);
        // Digital keys sit at full deflection (or the centre if none).
        let (tx, ty) = joystick_target(cx, cy, radius, dead, vx * radius, vy * radius);
        let (x, y) = self.px(tx, ty);

        if self.joy.any() {
            if !self.joy_down {
                self.joy_down = true;
                self.joy_pos = (x, y);
                vec![TouchCmd::down(POINTER_JOYSTICK, x, y)]
            } else if (x, y) != self.joy_pos {
                self.joy_pos = (x, y);
                vec![TouchCmd::mv(POINTER_JOYSTICK, x, y)]
            } else {
                Vec::new()
            }
        } else if self.joy_down {
            self.joy_down = false;
            let (x, y) = self.joy_pos;
            vec![TouchCmd::up(POINTER_JOYSTICK, x, y)]
        } else {
            Vec::new()
        }
    }

    /// Release every active finger (used on shutdown / Esc).
    pub fn release_all(&mut self) -> Vec<TouchCmd> {
        let mut out = Vec::new();
        if self.joy_down {
            self.joy = JoyKeys::default();
            out.extend(self.sync_joystick());
        }
        if self.aim_down {
            out.extend(self.end_aim());
        }
        let holds: Vec<_> = self.holds.drain().map(|(_, v)| v).collect();
        for (id, x, y) in holds {
            out.push(TouchCmd::up(id, x, y));
        }
        out
    }

    /// Human-readable description used by `--test`.
    pub fn describe_key(&self, key: &str) -> Option<String> {
        let b = self.binding(key)?;
        let (x, y) = self.px(b.x, b.y);
        let action = b.action.to_ascii_lowercase();
        let extra = if is_joystick_action(&action) {
            let (cx, cy) = self.profile.joystick_center();
            let (px, py) = self.px(cx, cy);
            format!(
                "  joystick centre ({:.3},{:.3}) = pixel ({px},{py}), radius {:.3}",
                cx, cy, self.profile.joystick_radius
            )
        } else if action == "aim" {
            format!("  aim sensitivity {}", self.profile.aim_sensitivity)
        } else {
            String::new()
        };
        Some(format!(
            "{} -> {} @ ({:.3},{:.3}) = pixel ({x},{y}) on {}x{} (rot {}){extra}",
            b.key,
            b.action,
            b.x,
            b.y,
            self.screen.width,
            self.screen.height,
            self.screen.rotation
        ))
    }

    /// Used by tests / docs: current aim position as a ratio.
    #[allow(dead_code)]
    pub fn aim_ratio(&self) -> Option<(f32, f32)> {
        if !self.aim_down {
            return None;
        }
        Some((
            px_to_ratio(self.aim_pos.0, self.screen.width),
            px_to_ratio(self.aim_pos.1, self.screen.height),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::KeyBinding;

    fn screen() -> Screen {
        Screen {
            width: 2400,
            height: 1080,
            rotation: 1,
        }
    }

    fn profile() -> MappingProfile {
        MappingProfile::default_freefire()
    }

    #[test]
    fn diagonal_is_normalized() {
        let (dx, dy) = joystick_vector(true, false, false, true); // W+D
        let len = (dx * dx + dy * dy).sqrt();
        assert!((len - 1.0).abs() < 1e-6);
        assert!(dx > 0.0 && dy < 0.0);
        let (z, _) = joystick_vector(true, true, false, false); // cancel
        assert_eq!(z, 0.0);
    }

    #[test]
    fn deadzone_keeps_centre() {
        let (x, y) = joystick_target(0.2, 0.8, 0.12, 0.15, 0.01, 0.0);
        assert!((x - 0.2).abs() < 1e-6 && (y - 0.8).abs() < 1e-6);
        let (x, y) = joystick_target(0.2, 0.8, 0.12, 0.15, 0.12, 0.0);
        assert!((x - 0.32).abs() < 1e-5 && (y - 0.8).abs() < 1e-6);
    }

    #[test]
    fn wasd_combines_then_releases() {
        let mut m = Mapper::new(profile(), screen());
        let cmds = m.on_press("w");
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].action, ACTION_DOWN);
        assert_eq!(cmds[0].pointer_id, POINTER_JOYSTICK);
        // W+D should MOVE to a new diagonal position, same pointer.
        let cmds = m.on_press("d");
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].action, ACTION_MOVE);
        assert_eq!(cmds[0].pointer_id, POINTER_JOYSTICK);
        // Release one: still held, maybe MOVE back to cardinal.
        let cmds = m.on_release("d");
        assert!(cmds.iter().all(|c| c.pointer_id == POINTER_JOYSTICK));
        // Release last: UP.
        let cmds = m.on_release("w");
        assert_eq!(cmds.len(), 1);
        assert_eq!(cmds[0].action, ACTION_UP);
    }

    #[test]
    fn tap_is_down_then_up() {
        let mut m = Mapper::new(profile(), screen());
        let cmds = m.on_press("space");
        assert_eq!(cmds.len(), 2);
        assert_eq!(cmds[0].action, ACTION_DOWN);
        assert_eq!(cmds[1].action, ACTION_UP);
        assert_eq!(cmds[0].pointer_id, cmds[1].pointer_id);
        let (x, y) = to_pixels(0.85, 0.75, 2400, 1080);
        assert_eq!((cmds[0].x, cmds[0].y), (x, y));
    }

    #[test]
    fn hold_tracks_down_and_up() {
        let mut p = profile();
        p.bindings.push(KeyBinding {
            key: "shift".into(),
            x: 0.9,
            y: 0.9,
            action: "hold".into(),
            dir: None,
        });
        let mut m = Mapper::new(p, screen());
        let down = m.on_press("shift");
        assert_eq!(down[0].action, ACTION_DOWN);
        let up = m.on_release("shift");
        assert_eq!(up[0].action, ACTION_UP);
        assert_eq!(down[0].pointer_id, up[0].pointer_id);
        assert_ne!(down[0].pointer_id, POINTER_JOYSTICK);
    }

    #[test]
    fn aim_relative_drag_applies_sensitivity() {
        let mut m = Mapper::new(profile(), screen());
        // sensitivity default is 2.0
        let start = m.on_press("mouse_left");
        assert_eq!(start[0].action, ACTION_DOWN);
        let origin = (start[0].x, start[0].y);
        m.last_mouse = Some((100, 100));
        let mv = m.on_mouse_move((110, 100)); // +10 px * 2.0 = +20
        assert_eq!(mv.len(), 1);
        assert_eq!(mv[0].action, ACTION_MOVE);
        assert_eq!(mv[0].x, origin.0 + 20);
        assert_eq!(mv[0].y, origin.1);
        assert!(m.aim_ratio().is_some());
        let up = m.on_release("mouse_left");
        assert_eq!(up[0].action, ACTION_UP);
        assert_eq!(up[0].pointer_id, POINTER_AIM);
        assert!(m.aim_ratio().is_none());
    }
}
