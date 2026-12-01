//! Screen size, rotation and ratio-to-pixel helpers.
//!
//! `adb shell wm size` reports the panel size, usually in the natural
//! (portrait) orientation. Games like Free Fire run in landscape, so we
//! swap width/height when the current rotation is 90° or 270° (values 1
//! or 3). `adb shell input tap` and scrcpy touch events both use the
//! current display coordinate space.

use anyhow::{anyhow, Context, Result};
use std::process::Command;

/// Current display size in pixels (already rotation-adjusted).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Screen {
    pub width: u32,
    pub height: u32,
    /// Android rotation: 0 / 1 / 2 / 3 (0° / 90° / 180° / 270°).
    pub rotation: u8,
}

impl Screen {
    pub fn new(width: u32, height: u32, rotation: u8) -> Self {
        let (width, height) = effective_size(width, height, rotation);
        Self {
            width,
            height,
            rotation,
        }
    }
}

/// Prefer "Override size" when present, otherwise "Physical size".
///
/// Typical `adb shell wm size` output:
/// ```text
/// Physical size: 1080x2400
/// Override size: 1080x1920
/// ```
pub fn parse_wm_size(output: &str) -> Result<(u32, u32)> {
    let mut physical: Option<(u32, u32)> = None;
    let mut override_size: Option<(u32, u32)> = None;
    for raw in output.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("Override size:") {
            override_size = Some(parse_wxh(rest).with_context(|| line.to_string())?);
        } else if let Some(rest) = line.strip_prefix("Physical size:") {
            physical = Some(parse_wxh(rest).with_context(|| line.to_string())?);
        }
    }
    override_size
        .or(physical)
        .ok_or_else(|| anyhow!("could not parse wm size output:\n{output}"))
}

fn parse_wxh(s: &str) -> Result<(u32, u32)> {
    let s = s.trim();
    let (w, h) = s
        .split_once('x')
        .or_else(|| s.split_once('X'))
        .ok_or_else(|| anyhow!("expected WxH, got {s:?}"))?;
    Ok((w.trim().parse()?, h.trim().parse()?))
}

/// Parse a CLI `--screen 2400x1080` value.
pub fn parse_screen_spec(s: &str) -> Result<(u32, u32)> {
    parse_wxh(s).map_err(|e| anyhow!("invalid --screen value: {e}"))
}

/// Swap W/H when the device is in a landscape rotation (1 or 3).
pub fn effective_size(width: u32, height: u32, rotation: u8) -> (u32, u32) {
    if rotation % 2 == 1 {
        (height, width)
    } else {
        (width, height)
    }
}

/// Convert a profile ratio (0.0–1.0) to a pixel coordinate, clamped to the
/// visible screen (0 .. size-1).
pub fn to_pixels(x_ratio: f32, y_ratio: f32, width: u32, height: u32) -> (i32, i32) {
    let x = ratio_to_px(x_ratio, width);
    let y = ratio_to_px(y_ratio, height);
    (x, y)
}

pub fn ratio_to_px(ratio: f32, size: u32) -> i32 {
    if size == 0 {
        return 0;
    }
    let max = (size - 1) as f32;
    (ratio.clamp(0.0, 1.0) * max).round() as i32
}

#[allow(dead_code)]
pub fn px_to_ratio(px: i32, size: u32) -> f32 {
    if size <= 1 {
        return 0.0;
    }
    (px as f32 / (size - 1) as f32).clamp(0.0, 1.0)
}

/// Pull a rotation 0–3 out of `dumpsys` / `settings` text.
///
/// Looks for, in order: `SurfaceOrientation`, `mCurrentRotation`,
/// `mDisplayRotation`, then a bare `user_rotation`.
pub fn parse_rotation(text: &str) -> Option<u8> {
    for (label, named) in [
        ("SurfaceOrientation:", true),
        ("mCurrentRotation=", false),
        ("mDisplayRotation=", false),
        ("user_rotation=", false),
        ("user_rotation:", true),
    ] {
        if let Some(v) = find_rotation_after(text, label, named) {
            return Some(v);
        }
    }
    None
}

fn find_rotation_after(text: &str, label: &str, allow_space: bool) -> Option<u8> {
    let mut rest = text;
    while let Some(idx) = rest.find(label) {
        let after = &rest[idx + label.len()..];
        let token = if allow_space {
            after.split_whitespace().next().unwrap_or("")
        } else {
            after
                .split(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == '}')
                .next()
                .unwrap_or("")
        };
        if let Some(v) = parse_rotation_token(token) {
            return Some(v);
        }
        rest = after;
    }
    None
}

fn parse_rotation_token(token: &str) -> Option<u8> {
    let t = token.trim().trim_end_matches(|c: char| !c.is_ascii_alphanumeric());
    match t {
        "0" | "ROTATION_0" => Some(0),
        "1" | "ROTATION_90" => Some(1),
        "2" | "ROTATION_180" => Some(2),
        "3" | "ROTATION_270" => Some(3),
        _ => None,
    }
}

/// Query the device: `wm size` plus a best-effort rotation read.
pub fn query_screen() -> Result<Screen> {
    let wm = adb_output(&["shell", "wm", "size"])?;
    let (w, h) = parse_wm_size(&wm)?;
    let rotation = query_rotation().unwrap_or(0);
    Ok(Screen::new(w, h, rotation))
}

fn query_rotation() -> Option<u8> {
    // Prefer window manager rotation; fall back to input / settings.
    for args in [
        ["shell", "dumpsys", "window", "displays"].as_slice(),
        ["shell", "dumpsys", "input"].as_slice(),
        ["shell", "settings", "get", "system", "user_rotation"].as_slice(),
    ] {
        if let Ok(out) = adb_output(args) {
            let tagged = if args.ends_with(&["user_rotation"]) {
                format!("user_rotation={out}")
            } else {
                out
            };
            if let Some(r) = parse_rotation(&tagged) {
                return Some(r);
            }
        }
    }
    None
}

pub fn adb_output(args: &[&str]) -> Result<String> {
    let out = match Command::new("adb").args(args).output() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(anyhow!(
                "adb not found in PATH. Install Android platform-tools and connect a device."
            ));
        }
        Err(e) => return Err(anyhow!("failed to run adb: {e}")),
        Ok(o) => o,
    };
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        return Err(anyhow!(
            "adb {} failed (status {}): {}{}",
            args.join(" "),
            out.status,
            stderr.trim(),
            stdout.trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wm_size_physical_only() {
        let out = "Physical size: 1080x2400\n";
        assert_eq!(parse_wm_size(out).unwrap(), (1080, 2400));
    }

    #[test]
    fn wm_size_prefers_override() {
        let out = "Physical size: 1080x2400\nOverride size: 1080x1920\n";
        assert_eq!(parse_wm_size(out).unwrap(), (1080, 1920));
    }

    #[test]
    fn wm_size_rejects_garbage() {
        assert!(parse_wm_size("hello").is_err());
    }

    #[test]
    fn rotation_swaps_for_landscape() {
        assert_eq!(effective_size(1080, 2400, 0), (1080, 2400));
        assert_eq!(effective_size(1080, 2400, 1), (2400, 1080));
        assert_eq!(effective_size(1080, 2400, 2), (1080, 2400));
        assert_eq!(effective_size(1080, 2400, 3), (2400, 1080));
    }

    #[test]
    fn ratio_center_and_edges() {
        assert_eq!(to_pixels(0.0, 0.0, 1080, 1920), (0, 0));
        assert_eq!(to_pixels(1.0, 1.0, 1080, 1920), (1079, 1919));
        assert_eq!(to_pixels(0.5, 0.5, 1080, 1920), (540, 960));
        // out of range is clamped
        assert_eq!(to_pixels(-1.0, 2.0, 100, 100), (0, 99));
    }

    #[test]
    fn parse_rotation_variants() {
        assert_eq!(parse_rotation("SurfaceOrientation: 1\n"), Some(1));
        assert_eq!(
            parse_rotation("mCurrentRotation=ROTATION_90, other=1"),
            Some(1)
        );
        assert_eq!(parse_rotation("mDisplayRotation=3"), Some(3));
        assert_eq!(parse_rotation("mCurrentRotation=0"), Some(0));
        assert_eq!(parse_rotation("user_rotation=2"), Some(2));
        assert_eq!(parse_rotation("nothing useful"), None);
    }

    #[test]
    fn parse_screen_spec_ok() {
        assert_eq!(parse_screen_spec("2400x1080").unwrap(), (2400, 1080));
    }
}
