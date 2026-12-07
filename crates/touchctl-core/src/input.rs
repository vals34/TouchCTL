//! Window keyboard and mouse → scrcpy touches and keys.
//!
//! Free-mouse mode (QtScrcpy "normal"): the pointer is a touch, the right
//! button is Back, the middle button is Home, letters go out as text and
//! the other keys as Android keycodes. Game mode applies a QtScrcpy keymap.
//! `switchKey` (usually `Key_QuoteLeft`, the `~` key) toggles the two.
//!
//! The five v0.3.1 mistakes stay fixed here:
//! a tap's UP is at least [`MIN_TAP_GAP`] after DOWN; a steer wheel is a
//! circle in pixels (radius = ratio of the short side); aim capture recenters
//! instead of sticking to the border; [`InputEngine::set_frame`] follows every
//! session packet; events are ignored while the window is unfocused.

use crate::binding::{
    android_keycode, Binding, HostKey, MouseButton, AKEYCODE_APP_SWITCH, AKEYCODE_BACK,
    AKEYCODE_HOME,
};
use crate::geom::{
    aim_delta, joystick_disk, radius_px, schedule_tap, FrameGeometry, Point, Size, TouchPhase,
    MIN_TAP_GAP,
};
use crate::keymap::{KeyMap, MapNode, RelPos, SteerWheel};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// scrcpy's mouse pointer id (`UINT64_C(-1)`).
pub const POINTER_ID_MOUSE: u64 = u64::MAX;
const AIM_ID: u64 = 9;
const AIM_IDLE: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq)]
pub enum DueAction {
    Touch {
        phase: TouchPhase,
        pointer_id: u64,
        at: Point,
        screen: Size,
    },
    Key {
        down: bool,
        keycode: u32,
    },
    Text(String),
    Scroll {
        at: Point,
        h: f32,
        v: f32,
        screen: Size,
    },
}

#[derive(Clone)]
struct Queued {
    when: Instant,
    action: DueAction,
}

struct Hold {
    pointer_id: u64,
    at: Point,
}

struct SteerState {
    left: bool,
    right: bool,
    up: bool,
    down: bool,
    pointer: Option<u64>,
    pos: Point,
    wheel: Option<SteerWheel>,
}

struct AimState {
    pos: Point,
    touching: bool,
    small_eyes: bool,
    last: Instant,
}

/// Converts host events into control actions. Call [`InputEngine::poll`]
/// with the current time to take the ones that are due.
pub struct InputEngine {
    keymap: Option<KeyMap>,
    game_mode: bool,
    /// `switchMap` released the cursor without leaving game mode.
    aim_paused: bool,
    focused: bool,
    frame: FrameGeometry,
    show: Size,
    queue: Vec<Queued>,
    holds: HashMap<Binding, Hold>,
    steer: SteerState,
    aim: AimState,
    mouse_down: bool,
    next_pointer: u64,
    down_at: HashMap<u64, Instant>,
}

impl InputEngine {
    pub fn new(keymap: Option<KeyMap>) -> Self {
        let now = Instant::now();
        Self {
            keymap,
            game_mode: false,
            aim_paused: false,
            focused: true,
            frame: FrameGeometry::new(0, 0),
            show: Size {
                width: 0,
                height: 0,
            },
            queue: Vec::new(),
            holds: HashMap::new(),
            steer: SteerState {
                left: false,
                right: false,
                up: false,
                down: false,
                pointer: None,
                pos: Point { x: 0, y: 0 },
                wheel: None,
            },
            aim: AimState {
                pos: Point { x: 0, y: 0 },
                touching: false,
                small_eyes: false,
                last: now,
            },
            mouse_down: false,
            next_pointer: 64,
            down_at: HashMap::new(),
        }
    }

    pub fn set_keymap(&mut self, keymap: Option<KeyMap>, now: Instant) {
        self.release_all(now);
        self.game_mode = false;
        self.aim_paused = false;
        self.keymap = keymap;
    }

    pub fn game_mode(&self) -> bool {
        self.game_mode
    }

    pub fn frame_size(&self) -> Size {
        self.frame.size
    }

    pub fn keymap_loaded(&self) -> bool {
        self.keymap.is_some()
    }

    pub fn is_switch(&self, key: HostKey) -> bool {
        self.keymap
            .as_ref()
            .is_some_and(|map| map.switch_key == Binding::Key(key))
    }

    /// True while game-mode aim should hide and lock the cursor.
    pub fn cursor_grabbed(&self) -> bool {
        self.focused
            && self.game_mode
            && !self.aim_paused
            && self
                .keymap
                .as_ref()
                .is_some_and(|map| map.mouse_move.is_some())
    }

    pub fn set_focus(&mut self, focused: bool, now: Instant) {
        if self.focused && !focused {
            self.release_all(now);
        }
        self.focused = focused;
    }

    pub fn set_show(&mut self, size: Size) {
        self.show = size;
    }

    /// Live video size. A session packet replaces the previous one, including
    /// after a rotation, and a held stick is moved onto the new circle.
    pub fn set_frame(&mut self, size: Size, now: Instant) {
        let old = self.frame.size;
        if old == size {
            return;
        }
        self.frame.apply_session(size.width, size.height);
        if self.steer.pointer.is_some() {
            if let Some(wheel) = self.steer.wheel.clone() {
                let target = steer_point(&wheel, &self.steer, size);
                let id = self.steer.pointer.unwrap();
                self.cancel_moves(id);
                self.enqueue_touch(TouchPhase::Move, id, target, now);
                self.steer.pos = target;
            }
        }
        if self.aim.touching && old.width > 0 && old.height > 0 && size.width > 0 {
            let ratio = RelPos {
                x: self.aim.pos.x as f32 / old.width as f32,
                y: self.aim.pos.y as f32 / old.height as f32,
            };
            let at = rel_to_point(ratio, size);
            self.aim.pos = at;
            self.enqueue_touch(TouchPhase::Move, AIM_ID, at, now);
        }
    }

    pub fn key(&mut self, key: HostKey, pressed: bool, now: Instant) {
        self.binding(Binding::Key(key), pressed, None, now);
    }

    pub fn text(&mut self, text: &str, now: Instant) {
        if !self.focused || self.game_mode || text.is_empty() {
            return;
        }
        self.queue.push(Queued {
            when: now,
            action: DueAction::Text(text.to_string()),
        });
    }

    pub fn mouse_button(
        &mut self,
        button: MouseButton,
        pressed: bool,
        at: Option<Point>,
        now: Instant,
    ) {
        self.binding(Binding::Mouse(button), pressed, at, now);
    }

    pub fn mouse_wheel(&mut self, at: Point, h: f32, v: f32, now: Instant) {
        if !self.focused || self.game_mode || self.frame.size.width == 0 {
            return;
        }
        self.queue.push(Queued {
            when: now,
            action: DueAction::Scroll {
                at,
                h,
                v,
                screen: self.frame.size,
            },
        });
    }

    /// Relative look, in window pixels. Capture is on: the finger recenters
    /// at the border instead of sticking there.
    pub fn mouse_delta(&mut self, dx: f32, dy: f32, now: Instant) {
        if !self.cursor_grabbed() || (dx == 0.0 && dy == 0.0) {
            return;
        }
        let Some(map) = self.keymap.as_ref().and_then(|k| k.mouse_move.clone()) else {
            return;
        };
        let frame = self.frame.size;
        if frame.width == 0 || frame.height == 0 || self.show.width == 0 || self.show.height == 0 {
            return;
        }
        if !self.aim.touching {
            let origin = if self.aim.small_eyes {
                map.small_eyes.map(|(_, pos)| pos).unwrap_or(map.start)
            } else {
                map.start
            };
            let at = rel_to_point(origin, frame);
            self.enqueue_touch(TouchPhase::Down, AIM_ID, at, now);
            self.aim.pos = at;
            self.aim.touching = true;
        }
        let fdx = (dx / map.speed_x) * (frame.width as f32 / self.show.width as f32);
        let fdy = (dy / map.speed_y) * (frame.height as f32 / self.show.height as f32);
        let outcome = aim_delta(self.aim.pos, fdx, fdy, frame, true);
        self.aim.pos = outcome.position;
        self.aim.last = now;
        self.enqueue_touch(TouchPhase::Move, AIM_ID, outcome.position, now);
    }

    pub fn next_wake(&self) -> Option<Instant> {
        let queued = self.queue.iter().map(|item| item.when).min();
        let idle = if self.aim.touching && !self.aim.small_eyes {
            Some(self.aim.last + AIM_IDLE)
        } else {
            None
        };
        match (queued, idle) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }

    pub fn poll(&mut self, now: Instant) -> Vec<DueAction> {
        if self.aim.touching
            && !self.aim.small_eyes
            && now.saturating_duration_since(self.aim.last) >= AIM_IDLE
        {
            let at = self.aim.pos;
            self.aim.touching = false;
            self.enqueue_touch(TouchPhase::Up, AIM_ID, at, now);
        }
        let mut due = Vec::new();
        let mut later = Vec::new();
        for item in self.queue.drain(..) {
            if item.when <= now {
                due.push(item.action);
            } else {
                later.push(item);
            }
        }
        self.queue = later;
        due
    }

    fn binding(&mut self, binding: Binding, pressed: bool, at: Option<Point>, now: Instant) {
        if !self.focused {
            return;
        }
        if self
            .keymap
            .as_ref()
            .is_some_and(|map| map.switch_key == binding)
        {
            if pressed {
                self.toggle_game(now);
            }
            return;
        }
        if self.game_mode {
            if let Some((eyes, pos, start)) = self.eyes_binding() {
                if binding == eyes {
                    self.aim.small_eyes = pressed;
                    let origin = if pressed { pos } else { start };
                    self.restart_aim(origin, now);
                    return;
                }
            }
            if let Some(node) = self.lookup(binding) {
                self.apply(binding, &node, pressed, now);
                return;
            }
            if !matches!(binding, Binding::Mouse(_)) {
                return;
            }
        }
        match binding {
            Binding::Key(key) => self.host_key(key, pressed, now),
            Binding::Mouse(button) => self.free_mouse(button, pressed, at, now),
        }
    }

    fn apply(&mut self, binding: Binding, node: &MapNode, pressed: bool, now: Instant) {
        let frame = self.frame.size;
        match node {
            MapNode::Click {
                pos,
                switch_map,
                android_key,
            } => {
                let at = rel_to_point(*pos, frame);
                if pressed {
                    self.hold_down(binding, at, now);
                    self.android(*android_key, true, now);
                } else {
                    if *switch_map {
                        self.aim_paused = !self.aim_paused;
                        if self.aim_paused {
                            self.lift_aim(now);
                        }
                    }
                    self.hold_up(binding, now);
                    self.android(*android_key, false, now);
                }
            }
            MapNode::ClickTwice { pos, android_key } => {
                let at = rel_to_point(*pos, frame);
                if pressed {
                    self.schedule_tap(at, now);
                    self.android(*android_key, true, now);
                } else {
                    let when = self.after_pointer_gap(now);
                    self.schedule_tap(at, when);
                    self.android(*android_key, false, now);
                }
            }
            MapNode::ClickMulti { clicks } => {
                if !pressed {
                    return;
                }
                let mut accumulated = 0u32;
                let mut earliest = now;
                for click in clicks {
                    accumulated = accumulated.saturating_add(click.delay_ms);
                    let mut when = now + Duration::from_millis(u64::from(accumulated));
                    if when < earliest {
                        when = earliest;
                    }
                    self.schedule_tap(rel_to_point(click.pos, frame), when);
                    earliest = when + MIN_TAP_GAP;
                }
            }
            MapNode::Steer(wheel) => self.steer(wheel, binding, pressed, now),
            MapNode::Drag {
                start,
                end,
                start_delay_ms,
                speed,
            } => {
                if !pressed {
                    return;
                }
                self.drag(
                    rel_to_point(*start, frame),
                    rel_to_point(*end, frame),
                    *start_delay_ms,
                    *speed,
                    now,
                );
            }
            MapNode::AndroidKey { keycode } => self.android(*keycode, pressed, now),
        }
    }

    fn hold_down(&mut self, binding: Binding, at: Point, now: Instant) {
        if self.holds.contains_key(&binding) || self.frame.size.width == 0 {
            return;
        }
        let pointer_id = self.alloc_pointer();
        self.holds.insert(binding, Hold { pointer_id, at });
        self.enqueue_touch(TouchPhase::Down, pointer_id, at, now);
    }

    fn hold_up(&mut self, binding: Binding, now: Instant) {
        let Some(hold) = self.holds.remove(&binding) else {
            return;
        };
        self.enqueue_touch(TouchPhase::Up, hold.pointer_id, hold.at, now);
    }

    fn schedule_tap(&mut self, at: Point, when: Instant) {
        if self.frame.size.width == 0 {
            return;
        }
        let id = self.alloc_pointer();
        for touch in schedule_tap(id, at, when) {
            self.enqueue_touch(touch.phase, touch.pointer_id, touch.at, touch.when);
        }
    }

    fn drag(&mut self, start: Point, end: Point, delay_ms: u32, speed: f32, now: Instant) {
        if self.frame.size.width == 0 {
            return;
        }
        let id = self.alloc_pointer();
        let begin = now + Duration::from_millis(u64::from(delay_ms));
        self.enqueue_touch(TouchPhase::Down, id, start, begin);
        let dx = end.x - start.x;
        let dy = end.y - start.y;
        let dist = dx.abs().max(dy.abs()).max(1);
        let steps = (dist / 12).max(1);
        let gap_ms = (1.0 + (1.0 - speed.clamp(0.0, 1.0)) * 29.0).round() as u64;
        let gap = Duration::from_millis(gap_ms.max(1));
        let mut when = begin;
        for step in 1..=steps {
            when += gap;
            let at = Point {
                x: start.x + dx * step / steps,
                y: start.y + dy * step / steps,
            };
            self.enqueue_touch(TouchPhase::Move, id, at, when);
        }
        self.enqueue_touch(TouchPhase::Up, id, end, when + gap);
    }

    fn steer(&mut self, wheel: &SteerWheel, binding: Binding, pressed: bool, now: Instant) {
        let flag = match binding {
            b if b == wheel.left => &mut self.steer.left,
            b if b == wheel.right => &mut self.steer.right,
            b if b == wheel.up => &mut self.steer.up,
            b if b == wheel.down => &mut self.steer.down,
            _ => return,
        };
        if *flag == pressed {
            return;
        }
        *flag = pressed;
        let pressed_n = self.steer.left as i32
            + self.steer.right as i32
            + self.steer.up as i32
            + self.steer.down as i32;
        if pressed_n == 0 {
            if let Some(id) = self.steer.pointer.take() {
                self.cancel_moves(id);
                let at = self.steer.pos;
                self.enqueue_touch(TouchPhase::Up, id, at, now);
            }
            return;
        }
        let frame = self.frame.size;
        let target = steer_point(wheel, &self.steer, frame);
        self.steer.wheel = Some(wheel.clone());
        if self.steer.pointer.is_none() {
            let id = self.alloc_pointer();
            let center = rel_to_point(wheel.center, frame);
            self.steer.pointer = Some(id);
            self.steer.pos = target;
            self.enqueue_touch(TouchPhase::Down, id, center, now);
            self.glide(id, center, target, now);
            return;
        }
        let id = self.steer.pointer.unwrap();
        self.cancel_moves(id);
        let from = self.steer.pos;
        self.steer.pos = target;
        self.glide(id, from, target, now);
    }

    fn glide(&mut self, id: u64, from: Point, to: Point, now: Instant) {
        for step in 1..=4 {
            let at = Point {
                x: from.x + (to.x - from.x) * step / 4,
                y: from.y + (to.y - from.y) * step / 4,
            };
            self.enqueue_touch(
                TouchPhase::Move,
                id,
                at,
                now + Duration::from_millis(8 * u64::from(step as u16)),
            );
        }
    }

    fn restart_aim(&mut self, origin: RelPos, now: Instant) {
        let at = rel_to_point(origin, self.frame.size);
        let down_when = if self.aim.touching {
            let up_at = self.aim.pos;
            self.aim.touching = false;
            let when = self.lift_time(AIM_ID, now);
            self.enqueue_touch(TouchPhase::Up, AIM_ID, up_at, when);
            when + Duration::from_millis(1)
        } else {
            now
        };
        if self.frame.size.width == 0 {
            return;
        }
        self.enqueue_touch(TouchPhase::Down, AIM_ID, at, down_when);
        self.aim.pos = at;
        self.aim.touching = true;
        self.aim.last = down_when;
    }

    fn lift_aim(&mut self, now: Instant) {
        if !self.aim.touching {
            return;
        }
        let at = self.aim.pos;
        self.aim.touching = false;
        self.enqueue_touch(TouchPhase::Up, AIM_ID, at, now);
    }

    fn free_mouse(&mut self, button: MouseButton, pressed: bool, at: Option<Point>, now: Instant) {
        match button {
            MouseButton::Left => {
                let Some(at) = at else {
                    return;
                };
                if pressed {
                    if self.mouse_down || self.frame.size.width == 0 {
                        return;
                    }
                    self.mouse_down = true;
                    self.enqueue_touch(TouchPhase::Down, POINTER_ID_MOUSE, at, now);
                } else if self.mouse_down {
                    self.mouse_down = false;
                    self.enqueue_touch(TouchPhase::Up, POINTER_ID_MOUSE, at, now);
                }
            }
            MouseButton::Right => self.android(AKEYCODE_BACK, pressed, now),
            MouseButton::Middle => self.android(AKEYCODE_HOME, pressed, now),
            MouseButton::Back => self.android(AKEYCODE_APP_SWITCH, pressed, now),
            MouseButton::Forward => {}
        }
    }

    fn host_key(&mut self, key: HostKey, pressed: bool, now: Instant) {
        self.android(android_keycode(key), pressed, now);
    }

    /// A short Android key. The release waits [`MIN_TAP_GAP`], same rule as a tap.
    pub fn tap_key(&mut self, keycode: u32, now: Instant) {
        if !self.focused || keycode == 0 {
            return;
        }
        self.android(keycode, true, now);
        self.queue.push(Queued {
            when: now + MIN_TAP_GAP,
            action: DueAction::Key {
                down: false,
                keycode,
            },
        });
    }

    fn android(&mut self, keycode: u32, down: bool, now: Instant) {
        if keycode == 0 {
            return;
        }
        self.queue.push(Queued {
            when: now,
            action: DueAction::Key { down, keycode },
        });
    }

    fn toggle_game(&mut self, now: Instant) {
        self.release_all(now);
        self.game_mode = !self.game_mode;
        self.aim_paused = false;
        self.aim.small_eyes = false;
    }

    fn release_all(&mut self, now: Instant) {
        let holds: Vec<_> = self.holds.keys().copied().collect();
        for binding in holds {
            self.hold_up(binding, now);
        }
        if let Some(id) = self.steer.pointer.take() {
            self.cancel_moves(id);
            let at = self.steer.pos;
            self.enqueue_touch(TouchPhase::Up, id, at, now);
        }
        self.steer.left = false;
        self.steer.right = false;
        self.steer.up = false;
        self.steer.down = false;
        self.steer.wheel = None;
        self.lift_aim(now);
        if self.mouse_down {
            self.mouse_down = false;
            self.enqueue_touch(TouchPhase::Up, POINTER_ID_MOUSE, Point { x: 0, y: 0 }, now);
        }
    }

    fn enqueue_touch(&mut self, phase: TouchPhase, pointer_id: u64, at: Point, mut when: Instant) {
        let screen = self.frame.size;
        if screen.width == 0 || screen.height == 0 {
            return;
        }
        if phase == TouchPhase::Up {
            if let Some(down_at) = self.down_at.get(&pointer_id) {
                let earliest = *down_at + MIN_TAP_GAP;
                if when < earliest {
                    when = earliest;
                }
            }
        }
        if phase == TouchPhase::Down {
            self.down_at.insert(pointer_id, when);
        }
        self.queue.push(Queued {
            when,
            action: DueAction::Touch {
                phase,
                pointer_id,
                at,
                screen,
            },
        });
    }

    fn lift_time(&self, pointer_id: u64, now: Instant) -> Instant {
        match self.down_at.get(&pointer_id) {
            Some(down_at) => now.max(*down_at + MIN_TAP_GAP),
            None => now,
        }
    }

    fn after_pointer_gap(&self, now: Instant) -> Instant {
        self.down_at
            .values()
            .map(|down| *down + MIN_TAP_GAP)
            .filter(|t| *t > now)
            .max()
            .unwrap_or(now)
    }

    fn cancel_moves(&mut self, pointer_id: u64) {
        self.queue.retain(|item| {
            !matches!(
                item.action,
                DueAction::Touch {
                    phase: TouchPhase::Move,
                    pointer_id: id,
                    ..
                } if id == pointer_id
            )
        });
    }

    fn alloc_pointer(&mut self) -> u64 {
        let id = self.next_pointer;
        self.next_pointer = self.next_pointer.wrapping_add(1).max(64);
        id
    }

    fn lookup(&self, binding: Binding) -> Option<MapNode> {
        self.keymap.as_ref()?.node(binding).cloned()
    }

    fn eyes_binding(&self) -> Option<(Binding, RelPos, RelPos)> {
        let map = self.keymap.as_ref()?.mouse_move.as_ref()?;
        let (binding, pos) = map.small_eyes?;
        Some((binding, pos, map.start))
    }
}

fn rel_to_point(pos: RelPos, frame: Size) -> Point {
    if frame.width == 0 || frame.height == 0 {
        return Point { x: 0, y: 0 };
    }
    let max_x = frame.width as i32 - 1;
    let max_y = frame.height as i32 - 1;
    Point {
        x: (pos.x * frame.width as f32).round() as i32,
        y: (pos.y * frame.height as f32).round() as i32,
    }
    .clamp_to(max_x, max_y)
}

trait ClampPoint {
    fn clamp_to(self, max_x: i32, max_y: i32) -> Self;
}

impl ClampPoint for Point {
    fn clamp_to(self, max_x: i32, max_y: i32) -> Self {
        Point {
            x: self.x.clamp(0, max_x),
            y: self.y.clamp(0, max_y),
        }
    }
}

/// One radius, taken from the short side, then clamped to the disk.
fn steer_point(wheel: &SteerWheel, state: &SteerState, frame: Size) -> Point {
    let center = rel_to_point(wheel.center, frame);
    let mut ox = 0.0;
    let mut oy = 0.0;
    if state.left {
        ox -= wheel.left_offset;
    }
    if state.right {
        ox += wheel.right_offset;
    }
    if state.up {
        oy -= wheel.up_offset;
    }
    if state.down {
        oy += wheel.down_offset;
    }
    let max_off = wheel
        .left_offset
        .abs()
        .max(wheel.right_offset.abs())
        .max(wheel.up_offset.abs())
        .max(wheel.down_offset.abs());
    if max_off < 1e-4 || (ox == 0.0 && oy == 0.0) {
        return center;
    }
    let radius = radius_px(frame, max_off);
    joystick_disk(center, radius, ox / max_off, oy / max_off)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::KeyMap;

    fn landscape() -> Size {
        Size {
            width: 2400,
            height: 1080,
        }
    }

    fn engine(json: &str) -> InputEngine {
        let mut engine = InputEngine::new(Some(KeyMap::parse(json).unwrap()));
        let now = Instant::now();
        engine.set_frame(landscape(), now);
        engine.set_show(landscape());
        engine
    }

    const SAMPLE: &str = r#"{
        "switchKey": "Key_QuoteLeft",
        "mouseMoveMap": {
            "startPos": { "x": 0.5, "y": 0.5 },
            "speedRatioX": 1.0,
            "speedRatioY": 1.0
        },
        "keyMapNodes": [
            {
                "type": "KMT_CLICK",
                "key": "Key_Space",
                "pos": { "x": 0.5, "y": 0.5 },
                "switchMap": false
            },
            {
                "type": "KMT_CLICK_TWICE",
                "key": "Key_C",
                "pos": { "x": 0.25, "y": 0.25 }
            },
            {
                "type": "KMT_CLICK_MULTI",
                "key": "Key_V",
                "clickNodes": [
                    { "delay": 0, "pos": { "x": 0.1, "y": 0.1 } },
                    { "delay": 500, "pos": { "x": 0.2, "y": 0.2 } }
                ]
            },
            {
                "type": "KMT_STEER_WHEEL",
                "centerPos": { "x": 0.2, "y": 0.5 },
                "leftOffset": 0.1, "rightOffset": 0.1,
                "upOffset": 0.1, "downOffset": 0.1,
                "leftKey": "Key_A", "rightKey": "Key_D",
                "upKey": "Key_W", "downKey": "Key_S"
            },
            {
                "type": "KMT_DRAG",
                "key": "Key_Up",
                "startPos": { "x": 0.5, "y": 0.8 },
                "endPos": { "x": 0.5, "y": 0.2 },
                "dragSpeed": 1.0
            },
            {
                "type": "KMT_ANDROID_KEY",
                "key": "Key_H",
                "androidKey": 3
            }
        ]
    }"#;

    fn touches(actions: &[DueAction]) -> Vec<&DueAction> {
        actions
            .iter()
            .filter(|a| matches!(a, DueAction::Touch { .. }))
            .collect()
    }

    #[test]
    fn tap_up_waits_out_the_gap() {
        let mut engine = engine(SAMPLE);
        let t0 = Instant::now();
        engine.key(HostKey::QuoteLeft, true, t0);
        engine.poll(t0);
        engine.key(HostKey::Space, true, t0);
        engine.key(HostKey::Space, false, t0);
        let now = engine.poll(t0);
        assert!(now.iter().any(|a| matches!(
            a,
            DueAction::Touch {
                phase: TouchPhase::Down,
                ..
            }
        )));
        assert!(
            now.iter().all(|a| !matches!(
                a,
                DueAction::Touch {
                    phase: TouchPhase::Up,
                    ..
                }
            )),
            "UP must not share the DOWN instant"
        );
        let later = engine.poll(t0 + MIN_TAP_GAP);
        assert!(later.iter().any(|a| matches!(
            a,
            DueAction::Touch {
                phase: TouchPhase::Up,
                ..
            }
        )));
    }

    #[test]
    fn steer_wheel_is_a_circle_on_a_landscape_frame() {
        let mut engine = engine(SAMPLE);
        let t0 = Instant::now();
        engine.key(HostKey::QuoteLeft, true, t0);
        engine.poll(t0);
        engine.key(HostKey::D, true, t0);
        let right = final_touch(&mut engine, t0);
        engine.key(HostKey::D, false, t0 + Duration::from_millis(200));
        engine.poll(t0 + Duration::from_millis(200));
        engine.key(HostKey::W, true, t0 + Duration::from_millis(300));
        let up = final_touch(&mut engine, t0 + Duration::from_millis(300));
        let center = Point {
            x: (0.2_f32 * 2400.0).round() as i32,
            y: (0.5_f32 * 1080.0).round() as i32,
        };
        let dx = (right.x - center.x).abs();
        let dy = (up.y - center.y).abs();
        assert_eq!(dx, 108, "right offset used the long side: {right:?}");
        assert_eq!(dy, 108, "up offset {up:?}");
        assert_eq!(right.y, center.y);
        assert_eq!(up.x, center.x);
    }

    fn final_touch(engine: &mut InputEngine, t0: Instant) -> Point {
        let actions = engine.poll(t0 + Duration::from_millis(40));
        touches(&actions)
            .into_iter()
            .rev()
            .find_map(|a| match a {
                DueAction::Touch { at, .. } => Some(*at),
                _ => None,
            })
            .expect("stick move")
    }

    #[test]
    fn aim_capture_does_not_stick_to_the_edge() {
        let mut engine = engine(SAMPLE);
        let t0 = Instant::now();
        engine.key(HostKey::QuoteLeft, true, t0);
        engine.poll(t0);
        assert!(engine.cursor_grabbed());
        engine.mouse_delta(1000.0, 0.0, t0);
        engine.mouse_delta(300.0, 0.0, t0);
        let actions = engine.poll(t0);
        let pos = touches(&actions)
            .into_iter()
            .rev()
            .find_map(|a| match a {
                DueAction::Touch {
                    phase: TouchPhase::Move,
                    at,
                    ..
                } => Some(*at),
                _ => None,
            })
            .expect("aim move");
        assert!(pos.x < 2399, "finger stuck at the right edge: {pos:?}");
        assert!(pos.x > 100, "recenter did not reapply the delta: {pos:?}");
    }

    #[test]
    fn rotation_moves_the_stick_with_the_new_frame() {
        let mut engine = engine(SAMPLE);
        let t0 = Instant::now();
        engine.key(HostKey::QuoteLeft, true, t0);
        engine.poll(t0);
        engine.key(HostKey::D, true, t0);
        let before = final_touch(&mut engine, t0);
        let portrait = Size {
            width: 1080,
            height: 2400,
        };
        engine.set_frame(portrait, t0 + Duration::from_millis(80));
        let after = engine
            .poll(t0 + Duration::from_millis(80))
            .into_iter()
            .find_map(|a| match a {
                DueAction::Touch { at, .. } => Some(at),
                _ => None,
            })
            .expect("move after rotation");
        let center_x = (0.2_f32 * 1080.0).round() as i32;
        assert_eq!(after.x - center_x, 108);
        assert_ne!(after, before);
    }

    #[test]
    fn unfocused_window_drops_keys() {
        let mut engine = engine(SAMPLE);
        let t0 = Instant::now();
        engine.set_focus(false, t0);
        engine.key(HostKey::QuoteLeft, true, t0);
        engine.key(HostKey::Space, true, t0);
        engine.text("hello", t0);
        assert!(engine.poll(t0).is_empty());
        assert!(!engine.game_mode());
    }

    #[test]
    fn click_twice_and_android_key_and_drag() {
        let mut engine = engine(SAMPLE);
        let t0 = Instant::now();
        engine.key(HostKey::QuoteLeft, true, t0);
        engine.poll(t0);
        engine.key(HostKey::C, true, t0);
        engine.key(HostKey::C, false, t0);
        let all = {
            let mut a = engine.poll(t0 + Duration::from_millis(200));
            a.extend(engine.poll(t0 + Duration::from_millis(400)));
            a
        };
        let downs = all
            .iter()
            .filter(|a| {
                matches!(
                    a,
                    DueAction::Touch {
                        phase: TouchPhase::Down,
                        ..
                    }
                )
            })
            .count();
        assert_eq!(downs, 2, "click twice is two taps");

        engine.key(HostKey::H, true, t0 + Duration::from_millis(500));
        let keys = engine.poll(t0 + Duration::from_millis(500));
        assert!(keys.iter().any(|a| matches!(
            a,
            DueAction::Key {
                down: true,
                keycode: 3
            }
        )));

        engine.key(HostKey::Up, true, t0 + Duration::from_millis(600));
        let drag = engine.poll(t0 + Duration::from_secs(3));
        assert!(drag.iter().any(|a| matches!(
            a,
            DueAction::Touch {
                phase: TouchPhase::Down,
                ..
            }
        )));
        assert!(drag.iter().any(|a| matches!(
            a,
            DueAction::Touch {
                phase: TouchPhase::Up,
                ..
            }
        )));
    }

    #[test]
    fn toolbar_key_release_waits() {
        let mut engine = InputEngine::new(None);
        let t0 = Instant::now();
        engine.tap_key(3, t0);
        let now = engine.poll(t0);
        assert!(now.iter().any(|action| matches!(
            action,
            DueAction::Key {
                down: true,
                keycode: 3
            }
        )));
        assert!(now
            .iter()
            .all(|action| !matches!(action, DueAction::Key { down: false, .. })));
        let later = engine.poll(t0 + MIN_TAP_GAP);
        assert!(later.iter().any(|action| matches!(
            action,
            DueAction::Key {
                down: false,
                keycode: 3
            }
        )));
    }

    #[test]
    fn free_mouse_is_a_touch_and_right_click_is_back() {
        let mut engine = InputEngine::new(None);
        let t0 = Instant::now();
        engine.set_frame(landscape(), t0);
        let at = Point { x: 10, y: 20 };
        engine.mouse_button(MouseButton::Left, true, Some(at), t0);
        engine.mouse_button(MouseButton::Right, true, Some(at), t0);
        let actions = engine.poll(t0);
        assert!(actions.iter().any(|a| matches!(
            a,
            DueAction::Touch {
                phase: TouchPhase::Down,
                pointer_id: POINTER_ID_MOUSE,
                at: p,
                ..
            } if *p == at
        )));
        assert!(actions.iter().any(|a| matches!(
            a,
            DueAction::Key {
                down: true,
                keycode: AKEYCODE_BACK
            }
        )));
    }
}
