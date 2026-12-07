//! Client → device control messages, scrcpy 5.0.1.
//!
//! Byte layout matches `app/tests/test_control_msg_serialize.c`.

use crate::geom::TouchPhase;

pub const MSG_INJECT_KEYCODE: u8 = 0;
pub const MSG_INJECT_TEXT: u8 = 1;
pub const MSG_INJECT_TOUCH_EVENT: u8 = 2;
pub const MSG_INJECT_SCROLL_EVENT: u8 = 3;
pub const MSG_BACK_OR_SCREEN_ON: u8 = 4;
pub const MSG_EXPAND_NOTIFICATION_PANEL: u8 = 5;
pub const MSG_EXPAND_SETTINGS_PANEL: u8 = 6;
pub const MSG_COLLAPSE_PANELS: u8 = 7;
pub const MSG_GET_CLIPBOARD: u8 = 8;
pub const MSG_SET_CLIPBOARD: u8 = 9;
pub const MSG_SET_DISPLAY_POWER: u8 = 10;
pub const MSG_ROTATE_DEVICE: u8 = 11;
pub const MSG_RESET_VIDEO: u8 = 17;

const TEXT_MAX: usize = 300;

pub fn pressure_to_u16(pressure: f32) -> u16 {
    let pressure = pressure.clamp(0.0, 1.0);
    let scaled = (pressure * 65536.0) as u32;
    scaled.min(0xffff) as u16
}

/// Scroll is a float in `-16..=16`, stored as `round(v * 2048)` clamped to i16.
pub fn scroll_to_i16(value: f32) -> i16 {
    let value = value.clamp(-16.0, 16.0);
    let scaled = (value * 2048.0).round() as i32;
    scaled.clamp(i16::MIN as i32, i16::MAX as i32) as i16
}

pub fn encode_keycode(action: u8, keycode: u32, repeat: u32, metastate: u32) -> Vec<u8> {
    let mut w = W::new(MSG_INJECT_KEYCODE);
    w.u8(action);
    w.u32(keycode);
    w.u32(repeat);
    w.u32(metastate);
    w.0
}

pub fn encode_text(text: &str) -> Vec<u8> {
    let text = truncate_utf8(text, TEXT_MAX);
    let mut w = W::new(MSG_INJECT_TEXT);
    w.u32(text.len() as u32);
    w.0.extend_from_slice(text.as_bytes());
    w.0
}

pub fn encode_touch(
    phase: TouchPhase,
    pointer_id: u64,
    x: i32,
    y: i32,
    screen_w: u16,
    screen_h: u16,
    pressure: f32,
    action_button: i32,
    buttons: i32,
) -> Vec<u8> {
    let mut w = W::new(MSG_INJECT_TOUCH_EVENT);
    w.u8(phase.action_byte());
    w.u64(pointer_id);
    w.i32(x);
    w.i32(y);
    w.u16(screen_w);
    w.u16(screen_h);
    let pressure = if phase == TouchPhase::Up {
        0
    } else {
        pressure_to_u16(pressure)
    };
    w.u16(pressure);
    w.i32(action_button);
    w.i32(buttons);
    w.0
}

pub fn encode_scroll(
    x: i32,
    y: i32,
    screen_w: u16,
    screen_h: u16,
    hscroll: f32,
    vscroll: f32,
    buttons: i32,
) -> Vec<u8> {
    let mut w = W::new(MSG_INJECT_SCROLL_EVENT);
    w.i32(x);
    w.i32(y);
    w.u16(screen_w);
    w.u16(screen_h);
    w.i16(scroll_to_i16(hscroll));
    w.i16(scroll_to_i16(vscroll));
    w.i32(buttons);
    w.0
}

pub fn encode_back_or_screen_on(action: u8) -> Vec<u8> {
    vec![MSG_BACK_OR_SCREEN_ON, action]
}

pub fn encode_expand_notification_panel() -> Vec<u8> {
    vec![MSG_EXPAND_NOTIFICATION_PANEL]
}

pub fn encode_expand_settings_panel() -> Vec<u8> {
    vec![MSG_EXPAND_SETTINGS_PANEL]
}

pub fn encode_collapse_panels() -> Vec<u8> {
    vec![MSG_COLLAPSE_PANELS]
}

pub fn encode_get_clipboard(copy_key: u8) -> Vec<u8> {
    vec![MSG_GET_CLIPBOARD, copy_key]
}

pub fn encode_set_clipboard(sequence: u64, paste: bool, text: &str) -> Vec<u8> {
    let mut w = W::new(MSG_SET_CLIPBOARD);
    w.u64(sequence);
    w.u8(u8::from(paste));
    w.u32(text.len() as u32);
    w.0.extend_from_slice(text.as_bytes());
    w.0
}

pub fn encode_set_display_power(on: bool) -> Vec<u8> {
    vec![MSG_SET_DISPLAY_POWER, u8::from(on)]
}

pub fn encode_rotate_device() -> Vec<u8> {
    vec![MSG_ROTATE_DEVICE]
}

pub fn encode_reset_video() -> Vec<u8> {
    vec![MSG_RESET_VIDEO]
}

fn truncate_utf8(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

struct W(Vec<u8>);

impl W {
    fn new(kind: u8) -> Self {
        Self(vec![kind])
    }
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn i16(&mut self, v: i16) {
        self.u16(v as u16);
    }
    fn i32(&mut self, v: i32) {
        self.u32(v as u32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keycode_matches_scrcpy() {
        let pkt = encode_keycode(1, 0x42, 5, 0x41);
        assert_eq!(pkt, [0, 1, 0, 0, 0, 0x42, 0, 0, 0, 5, 0, 0, 0, 0x41,]);
    }

    #[test]
    fn text_matches_scrcpy() {
        let pkt = encode_text("hello, world!");
        assert_eq!(pkt.len(), 18);
        assert_eq!(&pkt[..5], &[1, 0, 0, 0, 13]);
        assert_eq!(&pkt[5..], b"hello, world!");
    }

    #[test]
    fn text_truncates_on_a_utf8_boundary() {
        let pkt = encode_text(&"a".repeat(301));
        assert_eq!(pkt.len(), 5 + 300);
        assert_eq!(&pkt[1..5], &300u32.to_be_bytes());
    }

    #[test]
    fn touch_matches_scrcpy_unit_test() {
        let pkt = encode_touch(
            TouchPhase::Down,
            0x1234_5678_8765_4321,
            100,
            200,
            1080,
            1920,
            1.0,
            1,
            1,
        );
        assert_eq!(
            pkt,
            [
                2, 0, 0x12, 0x34, 0x56, 0x78, 0x87, 0x65, 0x43, 0x21, 0, 0, 0, 0x64, 0, 0, 0, 0xc8,
                0x04, 0x38, 0x07, 0x80, 0xff, 0xff, 0, 0, 0, 1, 0, 0, 0, 1,
            ]
        );
    }

    #[test]
    fn finger_up_clears_pressure() {
        let pkt = encode_touch(TouchPhase::Up, 3, 1, 2, 100, 200, 1.0, 0, 0);
        assert_eq!(pkt[1], 1);
        assert_eq!(&pkt[22..24], &[0, 0]);
    }

    #[test]
    fn scroll_matches_scrcpy() {
        let pkt = encode_scroll(260, 1026, 1080, 1920, 16.0, -16.0, 1);
        assert_eq!(
            pkt,
            [
                3, 0, 0, 1, 4, 0, 0, 4, 2, 0x04, 0x38, 0x07, 0x80, 0x7f, 0xff, 0x80, 0x00, 0, 0, 0,
                1,
            ]
        );
    }

    #[test]
    fn simple_commands_match_scrcpy() {
        assert_eq!(encode_back_or_screen_on(1), vec![4, 1]);
        assert_eq!(encode_expand_notification_panel(), vec![5]);
        assert_eq!(encode_expand_settings_panel(), vec![6]);
        assert_eq!(encode_collapse_panels(), vec![7]);
        assert_eq!(encode_get_clipboard(1), vec![8, 1]);
        assert_eq!(encode_set_display_power(true), vec![10, 1]);
        assert_eq!(encode_rotate_device(), vec![11]);
        assert_eq!(encode_reset_video(), vec![17]);
        let clip = encode_set_clipboard(0x0102_0304_0506_0708, true, "hello, world!");
        assert_eq!(clip.len(), 27);
        assert_eq!(clip[0], 9);
        assert_eq!(&clip[1..9], &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(clip[9], 1);
        assert_eq!(&clip[10..14], &[0, 0, 0, 13]);
        assert_eq!(&clip[14..], b"hello, world!");
    }
}
