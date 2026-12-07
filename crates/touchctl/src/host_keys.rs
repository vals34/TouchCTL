//! egui keys to the Qt names stored in a keymap file.
//! Only the window's own events are translated. Nothing listens globally.

use eframe::egui;
use touchctl_core::{HostKey, MouseButton};

pub fn egui_key(key: egui::Key) -> Option<HostKey> {
    Some(match key {
        egui::Key::A => HostKey::A,
        egui::Key::B => HostKey::B,
        egui::Key::C => HostKey::C,
        egui::Key::D => HostKey::D,
        egui::Key::E => HostKey::E,
        egui::Key::F => HostKey::F,
        egui::Key::G => HostKey::G,
        egui::Key::H => HostKey::H,
        egui::Key::I => HostKey::I,
        egui::Key::J => HostKey::J,
        egui::Key::K => HostKey::K,
        egui::Key::L => HostKey::L,
        egui::Key::M => HostKey::M,
        egui::Key::N => HostKey::N,
        egui::Key::O => HostKey::O,
        egui::Key::P => HostKey::P,
        egui::Key::Q => HostKey::Q,
        egui::Key::R => HostKey::R,
        egui::Key::S => HostKey::S,
        egui::Key::T => HostKey::T,
        egui::Key::U => HostKey::U,
        egui::Key::V => HostKey::V,
        egui::Key::W => HostKey::W,
        egui::Key::X => HostKey::X,
        egui::Key::Y => HostKey::Y,
        egui::Key::Z => HostKey::Z,
        egui::Key::Num0 => HostKey::Digit0,
        egui::Key::Num1 => HostKey::Digit1,
        egui::Key::Num2 => HostKey::Digit2,
        egui::Key::Num3 => HostKey::Digit3,
        egui::Key::Num4 => HostKey::Digit4,
        egui::Key::Num5 => HostKey::Digit5,
        egui::Key::Num6 => HostKey::Digit6,
        egui::Key::Num7 => HostKey::Digit7,
        egui::Key::Num8 => HostKey::Digit8,
        egui::Key::Num9 => HostKey::Digit9,
        egui::Key::Space => HostKey::Space,
        egui::Key::Backtick => HostKey::QuoteLeft,
        egui::Key::Escape => HostKey::Escape,
        egui::Key::Enter => HostKey::Enter,
        egui::Key::Tab => HostKey::Tab,
        egui::Key::Backspace => HostKey::Backspace,
        egui::Key::Delete => HostKey::Delete,
        egui::Key::ArrowUp => HostKey::Up,
        egui::Key::ArrowDown => HostKey::Down,
        egui::Key::ArrowLeft => HostKey::Left,
        egui::Key::ArrowRight => HostKey::Right,
        egui::Key::Minus => HostKey::Minus,
        egui::Key::Equals => HostKey::Equals,
        egui::Key::Plus => HostKey::Equals,
        egui::Key::Comma => HostKey::Comma,
        egui::Key::Period => HostKey::Period,
        egui::Key::Slash => HostKey::Slash,
        egui::Key::Backslash => HostKey::Backslash,
        egui::Key::OpenBracket => HostKey::BracketLeft,
        egui::Key::CloseBracket => HostKey::BracketRight,
        egui::Key::Semicolon => HostKey::Semicolon,
        egui::Key::Quote => HostKey::Apostrophe,
        egui::Key::Home => HostKey::Home,
        egui::Key::End => HostKey::End,
        egui::Key::PageUp => HostKey::PageUp,
        egui::Key::PageDown => HostKey::PageDown,
        egui::Key::Insert => HostKey::Insert,
        egui::Key::F1 => HostKey::F1,
        egui::Key::F2 => HostKey::F2,
        egui::Key::F3 => HostKey::F3,
        egui::Key::F4 => HostKey::F4,
        egui::Key::F5 => HostKey::F5,
        egui::Key::F6 => HostKey::F6,
        egui::Key::F7 => HostKey::F7,
        egui::Key::F8 => HostKey::F8,
        egui::Key::F9 => HostKey::F9,
        egui::Key::F10 => HostKey::F10,
        egui::Key::F11 => HostKey::F11,
        egui::Key::F12 => HostKey::F12,
        _ => return None,
    })
}

pub fn egui_button(button: egui::PointerButton) -> Option<MouseButton> {
    Some(match button {
        egui::PointerButton::Primary => MouseButton::Left,
        egui::PointerButton::Secondary => MouseButton::Right,
        egui::PointerButton::Middle => MouseButton::Middle,
        egui::PointerButton::Extra1 => MouseButton::Back,
        egui::PointerButton::Extra2 => MouseButton::Forward,
    })
}

/// Keys that also produce an `Event::Text`. In free-mouse mode the text is
/// injected and the keycode is not, so a letter is not sent twice.
pub fn produces_text(key: egui::Key) -> bool {
    matches!(
        key,
        egui::Key::A
            | egui::Key::B
            | egui::Key::C
            | egui::Key::D
            | egui::Key::E
            | egui::Key::F
            | egui::Key::G
            | egui::Key::H
            | egui::Key::I
            | egui::Key::J
            | egui::Key::K
            | egui::Key::L
            | egui::Key::M
            | egui::Key::N
            | egui::Key::O
            | egui::Key::P
            | egui::Key::Q
            | egui::Key::R
            | egui::Key::S
            | egui::Key::T
            | egui::Key::U
            | egui::Key::V
            | egui::Key::W
            | egui::Key::X
            | egui::Key::Y
            | egui::Key::Z
            | egui::Key::Num0
            | egui::Key::Num1
            | egui::Key::Num2
            | egui::Key::Num3
            | egui::Key::Num4
            | egui::Key::Num5
            | egui::Key::Num6
            | egui::Key::Num7
            | egui::Key::Num8
            | egui::Key::Num9
            | egui::Key::Space
            | egui::Key::Minus
            | egui::Key::Equals
            | egui::Key::Plus
            | egui::Key::Comma
            | egui::Key::Period
            | egui::Key::Slash
            | egui::Key::Backslash
            | egui::Key::OpenBracket
            | egui::Key::CloseBracket
            | egui::Key::Semicolon
            | egui::Key::Quote
            | egui::Key::Backtick
    )
}
