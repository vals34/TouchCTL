//! Mapping profile (JSON).
//!
//! The 0.2.0 shape is still accepted:
//! `{ "name", "bindings": [{ "key", "x", "y", "action" }] }`
//!
//! Optional 0.3.0 fields describe a virtual joystick and mouse-look:
//! `joystick_x`, `joystick_y`, `joystick_radius`, `joystick_deadzone`,
//! `aim_sensitivity`, and a per-binding `dir` (`up`/`down`/`left`/`right`).

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MappingProfile {
    pub name: String,
    #[serde(default)]
    pub bindings: Vec<KeyBinding>,
    /// Multiplier applied to mouse pixels when aiming (1.0 = 1:1).
    #[serde(default = "default_aim_sensitivity")]
    pub aim_sensitivity: f32,
    /// Joystick centre, as a 0–1 ratio. If omitted, the average of all
    /// joystick bindings is used.
    #[serde(default)]
    pub joystick_x: Option<f32>,
    #[serde(default)]
    pub joystick_y: Option<f32>,
    #[serde(default = "default_joystick_radius")]
    pub joystick_radius: f32,
    /// Dead zone as a fraction of the radius (digital WASD ignores this
    /// unless the combined vector is tiny).
    #[serde(default = "default_joystick_deadzone")]
    pub joystick_deadzone: f32,
}

fn default_aim_sensitivity() -> f32 {
    2.0
}
fn default_joystick_radius() -> f32 {
    0.12
}
fn default_joystick_deadzone() -> f32 {
    0.15
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyBinding {
    pub key: String,
    pub x: f32,
    pub y: f32,
    /// `tap`, `hold`, `joystick`, `aim`, plus anything else (logged).
    pub action: String,
    /// For `joystick` bindings: `up` / `down` / `left` / `right`.
    /// Inferred from the key name (WASD, arrows) when omitted.
    #[serde(default)]
    pub dir: Option<String>,
}

impl MappingProfile {
    pub fn load(path: &Path) -> Result<Self> {
        let data = fs::read_to_string(path)
            .with_context(|| format!("Failed to read profile {}", path.display()))?;
        let profile: Self = serde_json::from_str(&data)
            .with_context(|| format!("Failed to parse profile {}", path.display()))?;
        Ok(profile)
    }

    pub fn default_freefire() -> Self {
        Self {
            name: "freefire_default".into(),
            aim_sensitivity: 2.0,
            joystick_x: Some(0.20),
            joystick_y: Some(0.80),
            joystick_radius: 0.12,
            joystick_deadzone: 0.15,
            bindings: vec![
                bind("w", 0.20, 0.80, "joystick", Some("up")),
                bind("a", 0.15, 0.80, "joystick", Some("left")),
                bind("s", 0.20, 0.85, "joystick", Some("down")),
                bind("d", 0.25, 0.80, "joystick", Some("right")),
                bind("space", 0.85, 0.75, "tap", None),
                bind("mouse_left", 0.70, 0.50, "aim", None),
            ],
        }
    }

    pub fn joystick_center(&self) -> (f32, f32) {
        if let (Some(x), Some(y)) = (self.joystick_x, self.joystick_y) {
            return (x, y);
        }
        let joys: Vec<&KeyBinding> = self
            .bindings
            .iter()
            .filter(|b| is_joystick_action(&b.action))
            .collect();
        if joys.is_empty() {
            return (0.20, 0.80);
        }
        let x = joys.iter().map(|b| b.x).sum::<f32>() / joys.len() as f32;
        let y = joys.iter().map(|b| b.y).sum::<f32>() / joys.len() as f32;
        (x, y)
    }
}

fn bind(key: &str, x: f32, y: f32, action: &str, dir: Option<&str>) -> KeyBinding {
    KeyBinding {
        key: key.into(),
        x,
        y,
        action: action.into(),
        dir: dir.map(|s| s.into()),
    }
}

pub fn is_joystick_action(action: &str) -> bool {
    matches!(action.to_ascii_lowercase().as_str(), "joystick" | "joy")
}

pub fn normalize_key(name: &str) -> String {
    name.trim().to_ascii_lowercase().replace('-', "_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_profile_still_parses() {
        let json = r#"{
            "name": "legacy",
            "bindings": [
                {"key": "w", "x": 0.2, "y": 0.75, "action": "hold"},
                {"key": "space", "x": 0.85, "y": 0.75, "action": "tap"}
            ]
        }"#;
        let p: MappingProfile = serde_json::from_str(json).unwrap();
        assert_eq!(p.name, "legacy");
        assert_eq!(p.bindings.len(), 2);
        assert!((p.aim_sensitivity - 2.0).abs() < f32::EPSILON);
        assert_eq!(p.joystick_x, None);
    }

    #[test]
    fn joystick_center_falls_back_to_average() {
        let p: MappingProfile = serde_json::from_str(
            r#"{
            "name": "t",
            "bindings": [
                {"key": "w", "x": 0.2, "y": 0.7, "action": "joystick"},
                {"key": "s", "x": 0.2, "y": 0.9, "action": "joystick"}
            ]
        }"#,
        )
        .unwrap();
        let (x, y) = p.joystick_center();
        assert!((x - 0.2).abs() < 1e-6);
        assert!((y - 0.8).abs() < 1e-6);
    }
}
