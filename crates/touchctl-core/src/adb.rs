//! The only adb entry point.
//!
//! Today this calls `adb` on `PATH`. A later milestone may embed adb inside
//! the TouchCTL binary; callers stay on these methods (device list, push of
//! bytes, shell, forward/reverse, tcpip). This module never runs
//! `adb kill-server` or `host:kill`, and it does not embed or extract a binary.
//! `push_bytes` stages a temporary file only because the `adb push` CLI needs
//! a path. That file is not an embedded payload.

use anyhow::{anyhow, bail, Context, Result};
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceState {
    Device,
    Unauthorized,
    Offline,
    Other(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Usb,
    Tcp,
    Emulator,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub serial: String,
    pub state: DeviceState,
    pub model: Option<String>,
    pub transport: Transport,
}

impl Device {
    pub fn ready(&self) -> bool {
        self.state == DeviceState::Device
    }
}

/// Parse `adb devices -l`.
pub fn parse_device_list(text: &str) -> Vec<Device> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim().trim_end_matches('\r');
        if line.is_empty() || line.to_ascii_lowercase().starts_with("list of devices") {
            continue;
        }
        if line.starts_with('*') || line.starts_with("adb ") {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(serial) = parts.next() else {
            continue;
        };
        let Some(state) = parts.next() else {
            continue;
        };
        let mut model = None;
        let mut usb = false;
        for token in parts {
            let Some((key, value)) = token.split_once(':') else {
                continue;
            };
            match key {
                "model" => {
                    let shown = value.replace('_', " ");
                    if !shown.is_empty() {
                        model = Some(shown);
                    }
                }
                "usb" => usb = true,
                _ => {}
            }
        }
        let transport = if serial.starts_with("emulator-") {
            Transport::Emulator
        } else if serial
            .rsplit_once(':')
            .is_some_and(|(_, port)| port.parse::<u16>().is_ok())
        {
            Transport::Tcp
        } else if usb {
            Transport::Usb
        } else {
            Transport::Unknown
        };
        let state = match state {
            "device" => DeviceState::Device,
            "unauthorized" => DeviceState::Unauthorized,
            "offline" => DeviceState::Offline,
            other => DeviceState::Other(other.to_string()),
        };
        out.push(Device {
            serial: serial.to_string(),
            state,
            model,
            transport,
        });
    }
    out
}

/// `adb connect` text. "already connected" counts as success.
pub fn interpret_connect(text: &str) -> Result<(), String> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("failed to connect")
        || lower.contains("cannot connect")
        || lower.contains("unable to connect")
        || lower.contains("connection refused")
    {
        return Err(text.trim().to_string());
    }
    if lower.contains("connected") {
        return Ok(());
    }
    Err(format!("unexpected adb connect output: {}", text.trim()))
}

/// Pull an IPv4 out of `ip route` / `ip addr` text. Skips loopback.
pub fn parse_route_src_ipv4(text: &str) -> Option<String> {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    for (i, token) in tokens.iter().enumerate() {
        if *token == "src" {
            if let Some(ip) = tokens.get(i + 1).and_then(|s| clean_ipv4(s)) {
                return Some(ip);
            }
        }
        if *token == "inet" {
            if let Some(ip) = tokens.get(i + 1).and_then(|s| clean_ipv4(s)) {
                return Some(ip);
            }
        }
    }
    None
}

fn clean_ipv4(token: &str) -> Option<String> {
    let token = token.split('/').next().unwrap_or(token);
    let mut nums = [0u8; 4];
    let mut parts = token.split('.');
    for slot in &mut nums {
        let part = parts.next()?;
        if part.is_empty() || parts.clone().count() > 4 {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    if parts.next().is_some() {
        return None;
    }
    if nums[0] == 127 || nums == [0, 0, 0, 0] {
        return None;
    }
    Some(format!("{}.{}.{}.{}", nums[0], nums[1], nums[2], nums[3]))
}

#[derive(Debug, Clone)]
pub struct Adb {
    program: PathBuf,
}

impl Adb {
    pub fn find() -> Result<Self> {
        match Command::new("adb").arg("version").output() {
            Ok(out) if out.status.success() => Ok(Self {
                program: PathBuf::from("adb"),
            }),
            Ok(out) => bail!(
                "adb version failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
            Err(err) if err.kind() == ErrorKind::NotFound => {
                bail!("adb not found in PATH. Install Android platform-tools.")
            }
            Err(err) => bail!("failed to run adb: {err}"),
        }
    }

    pub fn devices(&self) -> Result<Vec<Device>> {
        let text = self.check(&self.args(None, &["devices", "-l"]))?;
        Ok(parse_device_list(&text))
    }

    pub fn tcpip(&self, serial: &str, port: u16) -> Result<()> {
        let port = port.to_string();
        self.check(&self.args(Some(serial), &["tcpip", &port]))?;
        Ok(())
    }

    pub fn connect(&self, address: &str) -> Result<()> {
        let out = self.output(&["connect".into(), address.into()])?;
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        interpret_connect(&text).map_err(|msg| anyhow!(msg))?;
        Ok(())
    }

    pub fn disconnect(&self, address: &str) -> Result<()> {
        let out = self.output(&["disconnect".into(), address.into()])?;
        if out.status.success() {
            return Ok(());
        }
        bail!(
            "adb disconnect {address}: {}{}",
            String::from_utf8_lossy(&out.stderr).trim(),
            String::from_utf8_lossy(&out.stdout).trim()
        )
    }

    /// Push `bytes` to `remote` on the device.
    ///
    /// The PATH client can only push a filesystem path, so the bytes are
    /// written to a temporary file and removed afterwards. Nothing bundled
    /// in TouchCTL is extracted.
    pub fn push_bytes(&self, serial: &str, bytes: &[u8], remote: &str) -> Result<()> {
        let path = std::env::temp_dir().join(format!(
            "touchctl-adb-push-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::write(&path, bytes)
            .with_context(|| format!("staging {} bytes for adb push", bytes.len()))?;
        let result =
            self.check(&self.args(Some(serial), &["push", &path.to_string_lossy(), remote]));
        let _ = std::fs::remove_file(&path);
        result?;
        Ok(())
    }

    pub fn reverse(&self, serial: &str, remote: &str, local_port: u16) -> Result<()> {
        let local = format!("tcp:{local_port}");
        self.check(&self.args(Some(serial), &["reverse", remote, &local]))?;
        Ok(())
    }

    pub fn reverse_remove(&self, serial: &str, remote: &str) -> Result<()> {
        self.check(&self.args(Some(serial), &["reverse", "--remove", remote]))?;
        Ok(())
    }

    pub fn forward(&self, serial: &str, local_port: u16, remote: &str) -> Result<()> {
        let local = format!("tcp:{local_port}");
        self.check(&self.args(Some(serial), &["forward", &local, remote]))?;
        Ok(())
    }

    pub fn forward_remove(&self, serial: &str, local_port: u16) -> Result<()> {
        let local = format!("tcp:{local_port}");
        self.check(&self.args(Some(serial), &["forward", "--remove", &local]))?;
        Ok(())
    }

    /// One shell string so the device shell does not re-split the server args.
    pub fn shell(&self, serial: &str, command: &str) -> Result<Child> {
        let args = ["-s", serial, "shell", command];
        forbid_kill(&args)?;
        Command::new(&self.program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("adb shell on {serial}"))
    }

    pub fn wlan_ipv4(&self, serial: &str) -> Result<Option<String>> {
        for command in ["ip -4 route get 8.8.8.8", "ip -f inet addr"] {
            let out = self.output(&self.args(Some(serial), &["shell", command]))?;
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            if let Some(ip) = parse_route_src_ipv4(&text) {
                return Ok(Some(ip));
            }
        }
        Ok(None)
    }

    fn args(&self, serial: Option<&str>, rest: &[&str]) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(serial) = serial {
            args.push("-s".into());
            args.push(serial.into());
        }
        args.extend(rest.iter().map(|s| (*s).to_string()));
        args
    }

    fn output(&self, args: &[String]) -> Result<Output> {
        forbid_kill(args)?;
        Command::new(&self.program)
            .args(args)
            .output()
            .with_context(|| format!("running adb {}", args.join(" ")))
    }

    fn check(&self, args: &[String]) -> Result<String> {
        let out = self.output(args)?;
        if !out.status.success() {
            bail!(
                "adb {} failed ({}): {}{}",
                args.join(" "),
                out.status,
                String::from_utf8_lossy(&out.stderr).trim(),
                String::from_utf8_lossy(&out.stdout).trim()
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

fn forbid_kill<S: AsRef<str>>(args: &[S]) -> Result<()> {
    if args.iter().any(|arg| {
        let arg = arg.as_ref();
        arg == "kill-server" || arg == "host:kill"
    }) {
        bail!("refusing adb kill-server / host:kill");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_usb_wifi_emulator_and_unauthorized() {
        let text = "\
List of devices attached\n\
R58M123ABC         device usb:1-1 product:beyond1 model:SM_G973F device:beyond1 transport_id:3\n\
192.168.1.20:5555  device product:sdk model:sdk_gphone device:generic transport_id:4\n\
emulator-5554      device product:sdk model:sdk device:generic transport_id:1\n\
DEADBEEF           unauthorized\n\
\n";
        let list = parse_device_list(text);
        assert_eq!(list.len(), 4);
        assert_eq!(list[0].transport, Transport::Usb);
        assert_eq!(list[0].model.as_deref(), Some("SM G973F"));
        assert!(list[0].ready());
        assert_eq!(list[1].transport, Transport::Tcp);
        assert_eq!(list[2].transport, Transport::Emulator);
        assert_eq!(list[3].state, DeviceState::Unauthorized);
        assert!(!list[3].ready());
    }

    #[test]
    fn connect_phrases() {
        assert!(interpret_connect("connected to 10.0.0.2:5555\n").is_ok());
        assert!(interpret_connect("already connected to 10.0.0.2:5555\n").is_ok());
        assert!(interpret_connect("failed to connect to 10.0.0.2:5555\n").is_err());
    }

    #[test]
    fn route_src_skips_loopback() {
        let text = "8.8.8.8 via 192.168.1.1 dev wlan0 src 192.168.1.20 uid 0\n";
        assert_eq!(parse_route_src_ipv4(text).as_deref(), Some("192.168.1.20"));
        assert_eq!(
            parse_route_src_ipv4("inet 127.0.0.1/8 inet 10.0.0.5/24").as_deref(),
            Some("10.0.0.5")
        );
        assert!(parse_route_src_ipv4("nothing").is_none());
    }

    #[test]
    fn kill_server_and_host_kill_are_refused() {
        assert!(forbid_kill(&["kill-server"]).is_err());
        assert!(forbid_kill(&["host:kill"]).is_err());
        assert!(forbid_kill(&["-s", "serial", "kill-server"]).is_err());
        assert!(forbid_kill(&["devices", "-l"]).is_ok());
        assert!(forbid_kill(&["tcpip", "5555"]).is_ok());
        assert!(forbid_kill(&["reverse", "localabstract:scrcpy_00000001", "tcp:27183"]).is_ok());
        assert!(forbid_kill(&["shell", "app_process / com.genymobile.scrcpy.Server"]).is_ok());
    }
}
