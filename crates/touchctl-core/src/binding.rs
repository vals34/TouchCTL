//! Qt key and mouse names used by QtScrcpy keymap JSON (`Key_A`, `LeftButton`).
//!
//! Names follow Qt's meta-enum, which is what the JSON files store. The Android
//! keycode is the one scrcpy injects for that key in free-mouse mode.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HostKey {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    Digit0,
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,
    Space,
    QuoteLeft,
    Escape,
    Enter,
    Tab,
    Backspace,
    Delete,
    Shift,
    Control,
    Alt,
    Meta,
    Up,
    Down,
    Left,
    Right,
    Minus,
    Equals,
    Comma,
    Period,
    Slash,
    Backslash,
    BracketLeft,
    BracketRight,
    Semicolon,
    Apostrophe,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    CapsLock,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Binding {
    Key(HostKey),
    Mouse(MouseButton),
}

impl fmt::Display for Binding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Key(key) => write!(f, "{key:?}"),
            Self::Mouse(button) => write!(f, "{button:?}"),
        }
    }
}

/// Android keycodes used by the toolbar and by `KMT_ANDROID_KEY` fixtures.
pub const AKEYCODE_HOME: u32 = 3;
pub const AKEYCODE_BACK: u32 = 4;
pub const AKEYCODE_VOLUME_UP: u32 = 24;
pub const AKEYCODE_VOLUME_DOWN: u32 = 25;
pub const AKEYCODE_POWER: u32 = 26;
pub const AKEYCODE_MENU: u32 = 82;
pub const AKEYCODE_APP_SWITCH: u32 = 187;

pub fn android_keycode(key: HostKey) -> u32 {
    match key {
        HostKey::A => 29,
        HostKey::B => 30,
        HostKey::C => 31,
        HostKey::D => 32,
        HostKey::E => 33,
        HostKey::F => 34,
        HostKey::G => 35,
        HostKey::H => 36,
        HostKey::I => 37,
        HostKey::J => 38,
        HostKey::K => 39,
        HostKey::L => 40,
        HostKey::M => 41,
        HostKey::N => 42,
        HostKey::O => 43,
        HostKey::P => 44,
        HostKey::Q => 45,
        HostKey::R => 46,
        HostKey::S => 47,
        HostKey::T => 48,
        HostKey::U => 49,
        HostKey::V => 50,
        HostKey::W => 51,
        HostKey::X => 52,
        HostKey::Y => 53,
        HostKey::Z => 54,
        HostKey::Digit0 => 7,
        HostKey::Digit1 => 8,
        HostKey::Digit2 => 9,
        HostKey::Digit3 => 10,
        HostKey::Digit4 => 11,
        HostKey::Digit5 => 12,
        HostKey::Digit6 => 13,
        HostKey::Digit7 => 14,
        HostKey::Digit8 => 15,
        HostKey::Digit9 => 16,
        HostKey::Space => 62,
        HostKey::QuoteLeft => 68,
        HostKey::Escape => 111,
        HostKey::Enter => 66,
        HostKey::Tab => 61,
        HostKey::Backspace => 67,
        HostKey::Delete => 112,
        HostKey::Shift => 59,
        HostKey::Control => 113,
        HostKey::Alt => 57,
        HostKey::Meta => 117,
        HostKey::Up => 19,
        HostKey::Down => 20,
        HostKey::Left => 21,
        HostKey::Right => 22,
        HostKey::Minus => 69,
        HostKey::Equals => 70,
        HostKey::Comma => 55,
        HostKey::Period => 56,
        HostKey::Slash => 76,
        HostKey::Backslash => 73,
        HostKey::BracketLeft => 71,
        HostKey::BracketRight => 72,
        HostKey::Semicolon => 74,
        HostKey::Apostrophe => 75,
        HostKey::Home => 122,
        HostKey::End => 123,
        HostKey::PageUp => 92,
        HostKey::PageDown => 93,
        HostKey::Insert => 124,
        HostKey::CapsLock => 115,
        HostKey::F1 => 131,
        HostKey::F2 => 132,
        HostKey::F3 => 133,
        HostKey::F4 => 134,
        HostKey::F5 => 135,
        HostKey::F6 => 136,
        HostKey::F7 => 137,
        HostKey::F8 => 138,
        HostKey::F9 => 139,
        HostKey::F10 => 140,
        HostKey::F11 => 141,
        HostKey::F12 => 142,
    }
}

/// Parse a Qt meta-enum name from a keymap file.
pub fn parse_qt_binding(name: &str) -> Option<Binding> {
    parse_mouse(name)
        .map(Binding::Mouse)
        .or_else(|| parse_key(name).map(Binding::Key))
}

fn parse_mouse(name: &str) -> Option<MouseButton> {
    Some(match name {
        "LeftButton" => MouseButton::Left,
        "RightButton" => MouseButton::Right,
        "MiddleButton" | "MidButton" => MouseButton::Middle,
        "BackButton" | "XButton1" | "ExtraButton1" => MouseButton::Back,
        "ForwardButton" | "XButton2" | "ExtraButton2" => MouseButton::Forward,
        _ => return None,
    })
}

fn parse_key(name: &str) -> Option<HostKey> {
    Some(match name {
        "Key_A" => HostKey::A,
        "Key_B" => HostKey::B,
        "Key_C" => HostKey::C,
        "Key_D" => HostKey::D,
        "Key_E" => HostKey::E,
        "Key_F" => HostKey::F,
        "Key_G" => HostKey::G,
        "Key_H" => HostKey::H,
        "Key_I" => HostKey::I,
        "Key_J" => HostKey::J,
        "Key_K" => HostKey::K,
        "Key_L" => HostKey::L,
        "Key_M" => HostKey::M,
        "Key_N" => HostKey::N,
        "Key_O" => HostKey::O,
        "Key_P" => HostKey::P,
        "Key_Q" => HostKey::Q,
        "Key_R" => HostKey::R,
        "Key_S" => HostKey::S,
        "Key_T" => HostKey::T,
        "Key_U" => HostKey::U,
        "Key_V" => HostKey::V,
        "Key_W" => HostKey::W,
        "Key_X" => HostKey::X,
        "Key_Y" => HostKey::Y,
        "Key_Z" => HostKey::Z,
        "Key_0" => HostKey::Digit0,
        "Key_1" => HostKey::Digit1,
        "Key_2" => HostKey::Digit2,
        "Key_3" => HostKey::Digit3,
        "Key_4" => HostKey::Digit4,
        "Key_5" => HostKey::Digit5,
        "Key_6" => HostKey::Digit6,
        "Key_7" => HostKey::Digit7,
        "Key_8" => HostKey::Digit8,
        "Key_9" => HostKey::Digit9,
        "Key_Space" => HostKey::Space,
        "Key_QuoteLeft" | "Key_AsciiTilde" => HostKey::QuoteLeft,
        "Key_Escape" => HostKey::Escape,
        "Key_Return" | "Key_Enter" => HostKey::Enter,
        "Key_Tab" => HostKey::Tab,
        "Key_Backspace" => HostKey::Backspace,
        "Key_Delete" => HostKey::Delete,
        "Key_Shift" | "Key_Shift_L" => HostKey::Shift,
        "Key_Control" | "Key_Control_L" => HostKey::Control,
        "Key_Alt" | "Key_Alt_L" => HostKey::Alt,
        "Key_Meta" | "Key_Super_L" => HostKey::Meta,
        "Key_Up" => HostKey::Up,
        "Key_Down" => HostKey::Down,
        "Key_Left" => HostKey::Left,
        "Key_Right" => HostKey::Right,
        "Key_Minus" => HostKey::Minus,
        "Key_Equal" | "Key_Plus" => HostKey::Equals,
        "Key_Comma" => HostKey::Comma,
        "Key_Period" => HostKey::Period,
        "Key_Slash" => HostKey::Slash,
        "Key_Backslash" => HostKey::Backslash,
        "Key_BracketLeft" => HostKey::BracketLeft,
        "Key_BracketRight" => HostKey::BracketRight,
        "Key_Semicolon" => HostKey::Semicolon,
        "Key_Apostrophe" => HostKey::Apostrophe,
        "Key_Home" => HostKey::Home,
        "Key_End" => HostKey::End,
        "Key_PageUp" => HostKey::PageUp,
        "Key_PageDown" => HostKey::PageDown,
        "Key_Insert" => HostKey::Insert,
        "Key_CapsLock" => HostKey::CapsLock,
        "Key_F1" => HostKey::F1,
        "Key_F2" => HostKey::F2,
        "Key_F3" => HostKey::F3,
        "Key_F4" => HostKey::F4,
        "Key_F5" => HostKey::F5,
        "Key_F6" => HostKey::F6,
        "Key_F7" => HostKey::F7,
        "Key_F8" => HostKey::F8,
        "Key_F9" => HostKey::F9,
        "Key_F10" => HostKey::F10,
        "Key_F11" => HostKey::F11,
        "Key_F12" => HostKey::F12,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qt_names_used_by_shipped_keymaps() {
        assert_eq!(
            parse_qt_binding("Key_QuoteLeft"),
            Some(Binding::Key(HostKey::QuoteLeft))
        );
        assert_eq!(
            parse_qt_binding("RightButton"),
            Some(Binding::Mouse(MouseButton::Right))
        );
        assert_eq!(
            parse_qt_binding("LeftButton"),
            Some(Binding::Mouse(MouseButton::Left))
        );
        assert_eq!(parse_qt_binding("Key_W"), Some(Binding::Key(HostKey::W)));
        assert_eq!(parse_qt_binding("NotAKey"), None);
        assert_eq!(android_keycode(HostKey::A), 29);
        assert_eq!(android_keycode(HostKey::Home), 122);
    }
}
