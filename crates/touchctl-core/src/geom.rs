//! Input geometry that later keymaps must share.
//!
//! The v0.3.1 mapper got five things wrong. This module is the replacement
//! contract, without a keymap engine:
//!
//! - a tap's UP is scheduled `MIN_TAP_GAP` after DOWN, never in the same instant;
//! - a joystick lives on a circle in pixels (one radius), not an ellipse stretched
//!   by the two sides of the frame;
//! - aim with cursor capture recenters at the border instead of sticking there,
//!   and without capture the unused delta is returned to the caller;
//! - frame size is updated whenever a video session packet arrives;
//! - keyboard input is accepted only while the mirror window is focused.
//!   There is no global grab.

use std::time::{Duration, Instant};

/// Minimum time between the DOWN and the UP of a synthetic tap.
pub const MIN_TAP_GAP: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchPhase {
    Down,
    Up,
    Move,
}

impl TouchPhase {
    /// scrcpy / Android motion action. DOWN, UP and MOVE only: the server
    /// rewrites pointer-index variants itself.
    pub fn action_byte(self) -> u8 {
        match self {
            Self::Down => 0,
            Self::Up => 1,
            Self::Move => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScheduledTouch {
    pub phase: TouchPhase,
    pub pointer_id: u64,
    pub at: Point,
    pub when: Instant,
}

/// A tap is two events. Callers must wait until `when` before writing each one.
pub fn schedule_tap(pointer_id: u64, at: Point, now: Instant) -> [ScheduledTouch; 2] {
    [
        ScheduledTouch {
            phase: TouchPhase::Down,
            pointer_id,
            at,
            when: now,
        },
        ScheduledTouch {
            phase: TouchPhase::Up,
            pointer_id,
            at,
            when: now + MIN_TAP_GAP,
        },
    ]
}

/// Pixel radius from a ratio of the short side, so landscape stays a circle.
pub fn radius_px(frame: Size, ratio_of_short_side: f32) -> f32 {
    let short = frame.width.min(frame.height) as f32;
    (ratio_of_short_side.abs() * short).max(0.0)
}

/// Place a stick finger. `nx` and `ny` are axes in `-1..=1` (y grows down).
/// The offset is `radius_px` times the clamped unit vector, on both axes.
pub fn joystick_disk(center: Point, radius_px: f32, nx: f32, ny: f32) -> Point {
    if radius_px <= 0.0 {
        return center;
    }
    let mut x = nx;
    let mut y = ny;
    let len = (x * x + y * y).sqrt();
    if len > 1.0 {
        x /= len;
        y /= len;
    }
    Point {
        x: (center.x as f32 + x * radius_px).round() as i32,
        y: (center.y as f32 + y * radius_px).round() as i32,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AimOutcome {
    pub position: Point,
    pub recenter: bool,
    /// Delta that did not move the finger. Zero when `capture` consumed it
    /// by jumping back inside the frame.
    pub overflow: (f32, f32),
}

/// Relative look. With `capture`, hitting a border jumps to the centre and
/// reapplies the delta so the look does not freeze. Without capture, the
/// finger stops on the border and `overflow` is the part that was not applied.
pub fn aim_delta(pos: Point, dx: f32, dy: f32, frame: Size, capture: bool) -> AimOutcome {
    if frame.width == 0 || frame.height == 0 {
        return AimOutcome {
            position: pos,
            recenter: false,
            overflow: (dx, dy),
        };
    }
    let max_x = (frame.width - 1) as f32;
    let max_y = (frame.height - 1) as f32;
    let x = pos.x as f32 + dx;
    let y = pos.y as f32 + dy;
    let inside = x >= 0.0 && y >= 0.0 && x <= max_x && y <= max_y;
    if inside {
        return AimOutcome {
            position: Point {
                x: x.round() as i32,
                y: y.round() as i32,
            },
            recenter: false,
            overflow: (0.0, 0.0),
        };
    }
    if !capture {
        let cx = x.clamp(0.0, max_x);
        let cy = y.clamp(0.0, max_y);
        return AimOutcome {
            position: Point {
                x: cx.round() as i32,
                y: cy.round() as i32,
            },
            recenter: false,
            overflow: (x - cx, y - cy),
        };
    }
    let nx = (max_x * 0.5 + dx).clamp(0.0, max_x);
    let ny = (max_y * 0.5 + dy).clamp(0.0, max_y);
    AimOutcome {
        position: Point {
            x: nx.round() as i32,
            y: ny.round() as i32,
        },
        recenter: true,
        overflow: (0.0, 0.0),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PxRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Fit `frame` inside `view`, preserving aspect, centered.
pub fn letterbox(view: Size, frame: Size) -> PxRect {
    if view.width == 0 || view.height == 0 || frame.width == 0 || frame.height == 0 {
        return PxRect {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        };
    }
    // Wider frame → bars above and below. Compare cross-multiplied aspects.
    if u64::from(frame.width) * u64::from(view.height)
        >= u64::from(view.width) * u64::from(frame.height)
    {
        let width = view.width;
        let height =
            ((u64::from(view.width) * u64::from(frame.height)) / u64::from(frame.width)) as u32;
        let y = ((view.height.saturating_sub(height)) / 2) as i32;
        PxRect {
            x: 0,
            y,
            width,
            height,
        }
    } else {
        let height = view.height;
        let width =
            ((u64::from(view.height) * u64::from(frame.width)) / u64::from(frame.height)) as u32;
        let x = ((view.width.saturating_sub(width)) / 2) as i32;
        PxRect {
            x,
            y: 0,
            width,
            height,
        }
    }
}

/// Map a window pixel to a video-frame pixel. `None` when the point is in a bar.
pub fn window_to_frame(win_x: f32, win_y: f32, view: Size, frame: Size) -> Option<Point> {
    let placed = letterbox(view, frame);
    if placed.width == 0 || placed.height == 0 {
        return None;
    }
    let rx = (win_x - placed.x as f32) / placed.width as f32;
    let ry = (win_y - placed.y as f32) / placed.height as f32;
    if !(0.0..1.0).contains(&rx) || !(0.0..1.0).contains(&ry) {
        return None;
    }
    Some(Point {
        x: (rx * frame.width as f32).floor() as i32,
        y: (ry * frame.height as f32).floor() as i32,
    })
}

/// Video size used for touch coordinates. Updated from session packets, not
/// from a one-shot display query at startup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameGeometry {
    pub size: Size,
}

impl FrameGeometry {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            size: Size { width, height },
        }
    }

    pub fn apply_session(&mut self, width: u32, height: u32) {
        self.size.width = width;
        self.size.height = height;
    }
}

/// The mirror window's focus. Keyboard events are delivered by the toolkit
/// only while this is true; nothing in the core listens outside the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowFocus {
    pub focused: bool,
}

impl WindowFocus {
    pub fn accepts_keyboard(self) -> bool {
        self.focused
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tap_up_is_not_in_the_same_instant() {
        let now = Instant::now();
        let pair = schedule_tap(7, Point { x: 1, y: 2 }, now);
        assert_eq!(pair[0].phase, TouchPhase::Down);
        assert_eq!(pair[1].phase, TouchPhase::Up);
        assert_eq!(pair[0].pointer_id, pair[1].pointer_id);
        assert!(pair[1].when.saturating_duration_since(pair[0].when) >= MIN_TAP_GAP);
        assert_ne!(pair[0].when, pair[1].when);
        assert_eq!(TouchPhase::Down.action_byte(), 0);
        assert_eq!(TouchPhase::Up.action_byte(), 1);
    }

    #[test]
    fn joystick_is_a_circle_on_a_landscape_frame() {
        let frame = Size {
            width: 2400,
            height: 1080,
        };
        let radius = radius_px(frame, 0.1);
        assert_eq!(radius, 108.0);
        let center = Point { x: 400, y: 200 };
        let right = joystick_disk(center, radius, 1.0, 0.0);
        assert_eq!(right, Point { x: 508, y: 200 });
        let diag = joystick_disk(center, radius, 1.0, 1.0);
        let dx = (diag.x - center.x) as f32;
        let dy = (diag.y - center.y) as f32;
        let len = (dx * dx + dy * dy).sqrt();
        assert!((len - 108.0).abs() < 1.0, "len {len}");
        assert!(
            (dx.abs() - dy.abs()).abs() < 1.0,
            "diagonal stretched into an ellipse: {dx},{dy}"
        );
    }

    #[test]
    fn aim_capture_recenters_instead_of_sticking() {
        let frame = Size {
            width: 200,
            height: 100,
        };
        let edge = Point { x: 199, y: 50 };
        let stuck = aim_delta(edge, 10.0, 0.0, frame, false);
        assert_eq!(stuck.position.x, 199);
        assert!(stuck.overflow.0 > 9.0);
        assert!(!stuck.recenter);

        let free = aim_delta(edge, 10.0, 0.0, frame, true);
        assert!(free.recenter);
        assert_eq!(free.overflow, (0.0, 0.0));
        assert!(free.position.x < 199);
        assert!(free.position.x > 50);
    }

    #[test]
    fn session_packet_replaces_frame_size() {
        let mut geom = FrameGeometry::new(1080, 1920);
        geom.apply_session(1920, 1080);
        assert_eq!(
            geom.size,
            Size {
                width: 1920,
                height: 1080
            }
        );
    }

    #[test]
    fn unfocused_window_does_not_take_keys() {
        assert!(!WindowFocus { focused: false }.accepts_keyboard());
        assert!(WindowFocus { focused: true }.accepts_keyboard());
    }

    #[test]
    fn letterbox_and_bars() {
        let view = Size {
            width: 800,
            height: 600,
        };
        let frame = Size {
            width: 1920,
            height: 1080,
        };
        let placed = letterbox(view, frame);
        assert_eq!(placed.width, 800);
        assert_eq!(placed.height, 450);
        assert_eq!(placed.y, 75);
        assert!(window_to_frame(400.0, 10.0, view, frame).is_none());
        let mid = window_to_frame(400.0, 300.0, view, frame).unwrap();
        assert_eq!(mid, Point { x: 960, y: 540 });
    }

    #[test]
    fn letterbox_wide_view_tall_view_and_portrait_frame() {
        let portrait = Size {
            width: 1080,
            height: 2340,
        };
        let wide = Size {
            width: 800,
            height: 600,
        };
        // Taller than the view: full height, bars on the left and right.
        let in_wide = letterbox(wide, portrait);
        assert_eq!(
            in_wide,
            PxRect {
                x: 262,
                y: 0,
                width: 276,
                height: 600,
            }
        );
        assert!(window_to_frame(10.0, 300.0, wide, portrait).is_none());
        assert!(window_to_frame(790.0, 300.0, wide, portrait).is_none());
        assert_eq!(
            window_to_frame(400.0, 300.0, wide, portrait),
            Some(Point { x: 540, y: 1170 })
        );

        let tall = Size {
            width: 400,
            height: 900,
        };
        // Portrait frame slightly wider than this tall view: bars above and below.
        assert_eq!(
            letterbox(tall, portrait),
            PxRect {
                x: 0,
                y: 17,
                width: 400,
                height: 866,
            }
        );
        // Landscape frame in the same tall view: short band, large bars.
        assert_eq!(
            letterbox(
                tall,
                Size {
                    width: 1920,
                    height: 1080,
                }
            ),
            PxRect {
                x: 0,
                y: 337,
                width: 400,
                height: 225,
            }
        );
    }
}
