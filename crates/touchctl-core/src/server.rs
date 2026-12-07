//! Command line of the official scrcpy server (5.0.1).
//!
//! Callers pass [`crate::adb::SCRCPY_SERVER`] to [`crate::adb::Adb::push_bytes`].
//! The jar is embedded; it is not read from disk.

use std::path::{Path, PathBuf};

/// Version passed to the server. The bytes are [`crate::adb::SCRCPY_SERVER`].
pub const SCRCPY_SERVER_VERSION: &str = "5.0.1";

pub const REMOTE_JAR: &str = "/data/local/tmp/scrcpy-server.jar";

#[derive(Debug, Clone)]
pub struct ServerParams {
    pub version: String,
    /// 31-bit id. The high bit is cleared so Java can store it in a signed int.
    pub scid: u32,
    pub max_size: u32,
    pub bit_rate: u32,
    pub max_fps: u32,
    pub stay_awake: bool,
    pub tunnel_forward: bool,
}

pub fn socket_name(scid: u32) -> String {
    format!("localabstract:scrcpy_{:08x}", scid & 0x7fff_ffff)
}

/// Single `adb shell` string. Audio is off and the codec is H.264.
pub fn shell_command(params: &ServerParams) -> String {
    let scid = params.scid & 0x7fff_ffff;
    let mut parts = vec![
        format!("CLASSPATH={REMOTE_JAR}"),
        "app_process".to_string(),
        "/".to_string(),
        "com.genymobile.scrcpy.Server".to_string(),
        params.version.clone(),
        format!("scid={scid:08x}"),
        "log_level=info".to_string(),
        "audio=false".to_string(),
        "video_codec=h264".to_string(),
    ];
    if params.max_size > 0 {
        parts.push(format!("max_size={}", params.max_size));
    }
    if params.bit_rate > 0 {
        parts.push(format!("video_bit_rate={}", params.bit_rate));
    }
    if params.max_fps > 0 {
        parts.push(format!("max_fps={}", params.max_fps));
    }
    if params.stay_awake {
        parts.push("stay_awake=true".to_string());
    }
    if params.tunnel_forward {
        parts.push("tunnel_forward=true".to_string());
    }
    parts.join(" ")
}

/// Where to look for an official `scrcpy-server` file.
///
/// An explicit path (CLI) is used alone. Otherwise: the environment path,
/// next to the executable, the working directory, then the usual Linux
/// install locations. Nothing is downloaded or extracted.
pub fn candidate_server_paths(
    explicit: Option<&Path>,
    env_path: Option<&Path>,
    exe_dir: Option<&Path>,
    cwd: &Path,
) -> Vec<PathBuf> {
    if let Some(path) = explicit {
        return vec![path.to_path_buf()];
    }
    let mut out = Vec::new();
    if let Some(path) = env_path {
        out.push(path.to_path_buf());
    }
    for dir in [exe_dir, Some(cwd)].into_iter().flatten() {
        out.push(dir.join("scrcpy-server"));
        out.push(dir.join(format!("scrcpy-server-v{SCRCPY_SERVER_VERSION}")));
    }
    out.push(PathBuf::from("/usr/local/share/scrcpy/scrcpy-server"));
    out.push(PathBuf::from("/usr/share/scrcpy/scrcpy-server"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> ServerParams {
        ServerParams {
            version: SCRCPY_SERVER_VERSION.into(),
            scid: 0x8000_00ab,
            max_size: 1280,
            bit_rate: 8_000_000,
            max_fps: 60,
            stay_awake: false,
            tunnel_forward: false,
        }
    }

    #[test]
    fn command_pins_h264_and_masks_scid() {
        let command = shell_command(&params());
        assert!(command.contains("com.genymobile.scrcpy.Server 5.0.1 "));
        assert!(command.contains("scid=000000ab"));
        assert!(command.contains("audio=false"));
        assert!(command.contains("video_codec=h264"));
        assert!(command.contains("max_size=1280"));
        assert!(command.contains("video_bit_rate=8000000"));
        assert!(command.contains("max_fps=60"));
        assert!(!command.contains("stay_awake"));
        assert!(!command.contains("tunnel_forward"));
        assert!(!command.contains("audio=true"));
        assert!(!command.contains("kill-server"));
        assert!(!command.contains("host:kill"));
        assert_eq!(socket_name(0x8000_00ab), "localabstract:scrcpy_000000ab");
    }

    #[test]
    fn optional_flags_appear_only_when_set() {
        let mut p = params();
        p.scid = 1;
        p.max_size = 0;
        p.bit_rate = 0;
        p.max_fps = 0;
        p.stay_awake = true;
        p.tunnel_forward = true;
        let command = shell_command(&p);
        assert!(command.contains("stay_awake=true"));
        assert!(command.contains("tunnel_forward=true"));
        assert!(!command.contains("max_size"));
        assert!(!command.contains("video_bit_rate"));
        assert!(!command.contains("max_fps"));
    }

    #[test]
    fn explicit_server_path_is_not_guessed() {
        let only = Path::new("/opt/custom/scrcpy-server");
        let paths = candidate_server_paths(
            Some(only),
            Some(Path::new("/env/scrcpy-server")),
            None,
            Path::new("."),
        );
        assert_eq!(paths, vec![PathBuf::from("/opt/custom/scrcpy-server")]);
    }

    #[test]
    fn search_order_without_an_explicit_path() {
        let paths = candidate_server_paths(
            None,
            Some(Path::new("/env/scrcpy-server")),
            Some(Path::new("/exe")),
            Path::new("/work"),
        );
        assert_eq!(paths[0], PathBuf::from("/env/scrcpy-server"));
        assert_eq!(paths[1], PathBuf::from("/exe/scrcpy-server"));
        assert_eq!(paths[2], PathBuf::from("/exe/scrcpy-server-v5.0.1"));
        assert_eq!(paths[3], PathBuf::from("/work/scrcpy-server"));
        assert!(paths
            .iter()
            .any(|p| p.ends_with("usr/share/scrcpy/scrcpy-server")));
    }
}
