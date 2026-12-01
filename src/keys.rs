//! Map profile key names (`w`, `space`, `mouse_left`, …) to device_query
//! keycodes / mouse buttons.

use device_query::{Keycode, MouseState};
use std::str::FromStr;

/// A single physical input that can satisfy a binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputBit {
    Key(Keycode),
    /// 1-based mouse button (1=left, 2=right, 3=middle), as device_query uses.
    MouseButton(usize),
}

/// Resolve a profile key name to one or more physical inputs (OR-ed).
/// `shift` matches either left or right shift, etc.
pub fn parse_input(name: &str) -> Option<Vec<InputBit>> {
    let n = crate::profile::normalize_key(name);
    let one_key = |k: Keycode| Some(vec![InputBit::Key(k)]);
    let keys = |ks: &[Keycode]| Some(ks.iter().copied().map(InputBit::Key).collect());

    match n.as_str() {
        "mouse_left" | "lmb" | "mouse_l" | "left_mouse" | "mouseleft" => {
            Some(vec![InputBit::MouseButton(1)])
        }
        "mouse_right" | "rmb" | "mouse_r" | "right_mouse" => {
            Some(vec![InputBit::MouseButton(2)])
        }
        "mouse_middle" | "mmb" | "mouse_m" => Some(vec![InputBit::MouseButton(3)]),
        "space" => one_key(Keycode::Space),
        "enter" | "return" => one_key(Keycode::Enter),
        "esc" | "escape" => one_key(Keycode::Escape),
        "tab" => one_key(Keycode::Tab),
        "backspace" => one_key(Keycode::Backspace),
        "capslock" | "caps_lock" => one_key(Keycode::CapsLock),
        "shift" => keys(&[Keycode::LShift, Keycode::RShift]),
        "lshift" | "left_shift" | "shift_l" => one_key(Keycode::LShift),
        "rshift" | "right_shift" | "shift_r" => one_key(Keycode::RShift),
        "ctrl" | "control" => keys(&[Keycode::LControl, Keycode::RControl]),
        "lctrl" | "left_ctrl" | "lcontrol" => one_key(Keycode::LControl),
        "rctrl" | "right_ctrl" | "rcontrol" => one_key(Keycode::RControl),
        "alt" => keys(&[Keycode::LAlt, Keycode::RAlt]),
        "lalt" | "left_alt" => one_key(Keycode::LAlt),
        "ralt" | "right_alt" => one_key(Keycode::RAlt),
        "meta" | "super" | "win" | "cmd" | "command" => {
            keys(&[Keycode::LMeta, Keycode::RMeta, Keycode::Command])
        }
        "up" | "arrow_up" | "up_arrow" | "uparrow" => one_key(Keycode::Up),
        "down" | "arrow_down" | "down_arrow" | "downarrow" => one_key(Keycode::Down),
        "left" | "arrow_left" | "left_arrow" | "leftarrow" => one_key(Keycode::Left),
        "right" | "arrow_right" | "right_arrow" | "rightarrow" => one_key(Keycode::Right),
        "home" => one_key(Keycode::Home),
        "end" => one_key(Keycode::End),
        "pageup" | "page_up" => one_key(Keycode::PageUp),
        "pagedown" | "page_down" => one_key(Keycode::PageDown),
        "insert" => one_key(Keycode::Insert),
        "delete" => one_key(Keycode::Delete),
        "comma" => one_key(Keycode::Comma),
        "dot" | "period" => one_key(Keycode::Dot),
        "slash" => one_key(Keycode::Slash),
        "minus" | "dash" => one_key(Keycode::Minus),
        "equal" | "equals" => one_key(Keycode::Equal),
        other => {
            if other.len() == 1 {
                let c = other.chars().next().unwrap();
                if c.is_ascii_alphabetic() {
                    return Keycode::from_str(&c.to_ascii_uppercase().to_string())
                        .ok()
                        .map(|k| vec![InputBit::Key(k)]);
                }
                if c.is_ascii_digit() {
                    return Keycode::from_str(&format!("Key{c}"))
                        .ok()
                        .map(|k| vec![InputBit::Key(k)]);
                }
            }
            if let Some(n) = other.strip_prefix('f') {
                if n.chars().all(|c| c.is_ascii_digit()) {
                    if let Ok(k) = Keycode::from_str(&format!("F{n}")) {
                        return one_key(k);
                    }
                }
            }
            if let Some(n) = other.strip_prefix("numpad") {
                let label = match n {
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" => {
                        format!("Numpad{n}")
                    }
                    "enter" => "NumpadEnter".into(),
                    "add" | "plus" => "NumpadAdd".into(),
                    "sub" | "subtract" | "minus" => "NumpadSubtract".into(),
                    "mul" | "multiply" => "NumpadMultiply".into(),
                    "div" | "divide" => "NumpadDivide".into(),
                    "dot" | "decimal" => "NumpadDecimal".into(),
                    _ => String::new(),
                };
                if !label.is_empty() {
                    if let Ok(k) = Keycode::from_str(&label) {
                        return one_key(k);
                    }
                }
            }
            // Last chance: device_query's own Display names ("LShift", "Key0", …).
            Keycode::from_str(&title_case_key(other))
                .ok()
                .map(|k| vec![InputBit::Key(k)])
        }
    }
}

fn title_case_key(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_ascii_uppercase().to_string() + chars.as_str(),
        None => String::new(),
    }
}

pub fn bits_down(bits: &[InputBit], keys: &[Keycode], mouse: &MouseState) -> bool {
    bits.iter().any(|b| match b {
        InputBit::Key(k) => keys.contains(k),
        InputBit::MouseButton(i) => mouse
            .button_pressed
            .get(*i)
            .copied()
            .unwrap_or(false),
    })
}

/// Infer a joystick direction from a key name or an explicit `dir` field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoyDir {
    Up,
    Down,
    Left,
    Right,
}

pub fn parse_joy_dir(dir: Option<&str>, key: &str) -> Option<JoyDir> {
    let from = |s: &str| match crate::profile::normalize_key(s).as_str() {
        "up" | "north" | "forward" => Some(JoyDir::Up),
        "down" | "south" | "back" | "backward" => Some(JoyDir::Down),
        "left" | "west" => Some(JoyDir::Left),
        "right" | "east" => Some(JoyDir::Right),
        _ => None,
    };
    if let Some(d) = dir.and_then(from) {
        return Some(d);
    }
    match crate::profile::normalize_key(key).as_str() {
        "w" | "up" | "arrow_up" | "up_arrow" | "uparrow" | "z" => Some(JoyDir::Up), // z: AZERTY
        "s" | "down" | "arrow_down" | "down_arrow" | "downarrow" => Some(JoyDir::Down),
        "a" | "left" | "arrow_left" | "left_arrow" | "leftarrow" | "q" => Some(JoyDir::Left),
        "d" | "right" | "arrow_right" | "right_arrow" | "rightarrow" => Some(JoyDir::Right),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_names() {
        assert!(matches!(
            &parse_input("w").unwrap()[..],
            [InputBit::Key(Keycode::W)]
        ));
        assert!(matches!(
            &parse_input("SPACE").unwrap()[..],
            [InputBit::Key(Keycode::Space)]
        ));
        assert!(matches!(
            &parse_input("mouse-left").unwrap()[..],
            [InputBit::MouseButton(1)]
        ));
        assert_eq!(parse_input("shift").unwrap().len(), 2);
        assert!(matches!(
            &parse_input("1").unwrap()[..],
            [InputBit::Key(Keycode::Key1)]
        ));
        assert!(matches!(
            &parse_input("f5").unwrap()[..],
            [InputBit::Key(Keycode::F5)]
        ));
    }

    #[test]
    fn joy_dir_from_wasd_and_explicit() {
        assert_eq!(parse_joy_dir(None, "w"), Some(JoyDir::Up));
        assert_eq!(parse_joy_dir(Some("left"), "q"), Some(JoyDir::Left));
        assert_eq!(parse_joy_dir(None, "space"), None);
    }
}
