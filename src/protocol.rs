//! scrcpy control-socket protocol helpers.
//!
//! We only implement `INJECT_TOUCH_EVENT` (type 2), which is enough for
//! tap / hold / joystick / aim. The wire format is documented by scrcpy's
//! own unit test `test_serialize_inject_touch_event` and is 32 bytes,
//! big-endian:
//!
//! ```text
//! offset 0  u8    type          = 2
//!        1  u8    action        0=DOWN, 1=UP, 2=MOVE
//!        2  u64   pointer_id
//!       10  i32   x
//!       14  i32   y
//!       18  u16   screen width
//!       20  u16   screen height
//!       22  u16   pressure      1.0 => 0xFFFF, 0.0 => 0
//!       24  i32   action_button
//!       28  i32   buttons
//! ```
//!
//! Always send ACTION_DOWN / UP / MOVE. The server rewrites multi-touch
//! POINTER_DOWN / POINTER_UP itself. Use a distinct `pointer_id` per
//! finger (do not reuse the reserved mouse id `u64::MAX`).

pub const MSG_INJECT_TOUCH_EVENT: u8 = 2;
pub const ACTION_DOWN: u8 = 0;
pub const ACTION_UP: u8 = 1;
pub const ACTION_MOVE: u8 = 2;

/// Finger used by the virtual WASD joystick.
pub const POINTER_JOYSTICK: u64 = 0;
/// Finger used by mouse-look / aim.
pub const POINTER_AIM: u64 = 1;
/// First id reserved for one-shot taps and independent holds.
pub const POINTER_DYNAMIC_START: u64 = 2;

/// Convert a 0.0–1.0 pressure to scrcpy's u16 fixed-point encoding.
pub fn pressure_to_u16(pressure: f32) -> u16 {
    let p = pressure.clamp(0.0, 1.0);
    (p * 65535.0).round() as u16
}

/// Serialize one `INJECT_TOUCH_EVENT` (always 32 bytes, big-endian).
pub fn encode_touch_event(
    action: u8,
    pointer_id: u64,
    x: i32,
    y: i32,
    screen_w: u16,
    screen_h: u16,
    pressure: u16,
    action_button: i32,
    buttons: i32,
) -> [u8; 32] {
    let mut buf = [0u8; 32];
    buf[0] = MSG_INJECT_TOUCH_EVENT;
    buf[1] = action;
    buf[2..10].copy_from_slice(&pointer_id.to_be_bytes());
    buf[10..14].copy_from_slice(&x.to_be_bytes());
    buf[14..18].copy_from_slice(&y.to_be_bytes());
    buf[18..20].copy_from_slice(&screen_w.to_be_bytes());
    buf[20..22].copy_from_slice(&screen_h.to_be_bytes());
    buf[22..24].copy_from_slice(&pressure.to_be_bytes());
    buf[24..28].copy_from_slice(&action_button.to_be_bytes());
    buf[28..32].copy_from_slice(&buttons.to_be_bytes());
    buf
}

/// Convenience: a finger down/move/up with pressure 1.0 (or 0.0 on UP)
/// and no mouse buttons set.
pub fn encode_finger(
    action: u8,
    pointer_id: u64,
    x: i32,
    y: i32,
    screen_w: u16,
    screen_h: u16,
) -> [u8; 32] {
    let pressure = if action == ACTION_UP {
        0
    } else {
        pressure_to_u16(1.0)
    };
    encode_touch_event(
        action, pointer_id, x, y, screen_w, screen_h, pressure, 0, 0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Byte-for-byte match of scrcpy's `test_serialize_inject_touch_event`.
    #[test]
    fn encode_matches_scrcpy_unit_test() {
        let pkt = encode_touch_event(
            ACTION_DOWN,
            0x1234_5678_8765_4321,
            100,
            200,
            1080,
            1920,
            0xFFFF,
            1,
            1,
        );
        let expected: [u8; 32] = [
            2, // type
            0, // DOWN
            0x12, 0x34, 0x56, 0x78, 0x87, 0x65, 0x43, 0x21, // pointer id
            0x00, 0x00, 0x00, 0x64, // x = 100
            0x00, 0x00, 0x00, 0xc8, // y = 200
            0x04, 0x38, // width = 1080
            0x07, 0x80, // height = 1920
            0xff, 0xff, // pressure = 1.0
            0x00, 0x00, 0x00, 0x01, // action_button
            0x00, 0x00, 0x00, 0x01, // buttons
        ];
        assert_eq!(pkt, expected);
        assert_eq!(pkt.len(), 32);
    }

    #[test]
    fn finger_up_has_zero_pressure() {
        let pkt = encode_finger(ACTION_UP, 0, 10, 20, 100, 200);
        assert_eq!(pkt[1], ACTION_UP);
        assert_eq!(&pkt[22..24], &[0, 0]);
        assert_eq!(&pkt[24..32], &[0; 8]);
    }

    #[test]
    fn pressure_full_scale() {
        assert_eq!(pressure_to_u16(1.0), 0xFFFF);
        assert_eq!(pressure_to_u16(0.0), 0);
        assert_eq!(pressure_to_u16(2.0), 0xFFFF);
    }
}
