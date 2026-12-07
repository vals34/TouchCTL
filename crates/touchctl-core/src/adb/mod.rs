//! Self-contained adb access for TouchCTL.
//!
//! The method set matches the video foundation (`origin/cursor/video-foundation-d816`,
//! `crates/touchctl-core/src/adb.rs`): device list, push of bytes, shell,
//! forward/reverse, tcpip, connect. Two differences, both required by this
//! plan:
//!
//! - [`Adb::find`] reuses an adb server that is already listening, or starts
//!   the embedded adb. It never runs the `adb` binary from `PATH`, and it
//!   never sends `host:kill`.
//! - [`Adb::shell`] returns a [`ShellSession`] instead of `std::process::Child`,
//!   because no adb client process is spawned. The session has `stdout`,
//!   `stderr`, `kill`, `wait` and `try_wait`.
//!
pub mod cache;
pub mod client;
pub mod embedded;
pub mod server;

#[cfg(test)]
mod tests;

pub use client::{
    interpret_connect, parse_device_list, parse_route_src_ipv4, AdbError, Device, DeviceState,
    ShellSession, ShellStatus, Transport, ADB_SERVER_VERSION,
};
pub use embedded::{SCRCPY_SERVER, SCRCPY_SERVER_VERSION};
pub use server::ServerInfo;

use anyhow::{anyhow, bail};
use client::Client;
use std::process::Child;

/// Where scrcpy expects its server on the device. Same path as the video
/// foundation's `server::REMOTE_JAR`.
pub const SCRCPY_SERVER_REMOTE_PATH: &str = "/data/local/tmp/scrcpy-server.jar";

#[derive(Debug, Clone)]
pub struct Adb {
    client: Client,
    server: ServerInfo,
}

impl Adb {
    /// Reuses the adb server on `ANDROID_ADB_SERVER_PORT` (default 5037),
    /// or starts the embedded one when nothing is listening.
    pub fn find() -> anyhow::Result<Self> {
        Self::connect_with(server::port_from_env(), server::start_embedded)
    }

    /// Same as [`Adb::find`] with an explicit port and server launcher.
    /// Tests pass a launcher that must not be called when a server answers.
    pub fn connect_with<F>(port: u16, start: F) -> anyhow::Result<Self>
    where
        F: FnOnce(u16) -> client::Result<Option<Child>>,
    {
        let server = server::ensure_server(port, start)?;
        if let Some(w) = server.warning() {
            eprintln!("[adb] {w}");
        }
        Ok(Adb {
            client: Client::new(server.addr),
            server,
        })
    }

    pub fn server(&self) -> &ServerInfo {
        &self.server
    }

    fn ctx<T>(&self, r: client::Result<T>) -> anyhow::Result<T> {
        r.map_err(|e| match e {
            AdbError::Refused {
                service, message, ..
            } => anyhow!(AdbError::Refused {
                service,
                message,
                server_version: self.server.version,
            }),
            other => anyhow!(other),
        })
    }

    pub fn devices(&self) -> anyhow::Result<Vec<Device>> {
        self.ctx(self.client.devices())
    }

    pub fn push_bytes(&self, serial: &str, bytes: &[u8], remote: &str) -> anyhow::Result<()> {
        self.ctx(self.client.push(Some(serial), bytes, remote, 0o644))
    }

    /// Pushes the embedded scrcpy-server jar. The video foundation currently
    /// reads the jar from disk and calls [`Adb::push_bytes`]; either call works.
    pub fn push_scrcpy_server(&self, serial: &str) -> anyhow::Result<&'static str> {
        self.push_bytes(serial, SCRCPY_SERVER, SCRCPY_SERVER_REMOTE_PATH)?;
        Ok(SCRCPY_SERVER_REMOTE_PATH)
    }

    /// Long-running shell. Dropping or killing the session closes the socket.
    pub fn shell(&self, serial: &str, command: &str) -> anyhow::Result<ShellSession> {
        self.ctx(self.client.open_shell_session(Some(serial), command))
    }

    /// Runs a shell command to completion through the embedded adb client.
    pub fn shell_output(&self, serial: &str, command: &str) -> anyhow::Result<String> {
        let out = self.ctx(self.client.shell(Some(serial), command))?;
        let mut text = out.stdout_lossy();
        let err = String::from_utf8_lossy(&out.stderr);
        if !err.trim().is_empty() {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(err.trim());
        }
        if out.exit_code.is_some_and(|code| code != 0) {
            bail!("shell exited with {}: {text}", out.exit_code.unwrap_or(1));
        }
        Ok(text)
    }

    pub fn forward(&self, serial: &str, local_port: u16, remote: &str) -> anyhow::Result<()> {
        self.ctx(
            self.client
                .forward(Some(serial), &format!("tcp:{local_port}"), remote),
        )?;
        Ok(())
    }

    pub fn forward_remove(&self, serial: &str, local_port: u16) -> anyhow::Result<()> {
        self.ctx(
            self.client
                .remove_forward(Some(serial), &format!("tcp:{local_port}")),
        )
    }

    pub fn reverse(&self, serial: &str, remote: &str, local_port: u16) -> anyhow::Result<()> {
        self.ctx(
            self.client
                .reverse(Some(serial), remote, &format!("tcp:{local_port}")),
        )
    }

    pub fn reverse_remove(&self, serial: &str, remote: &str) -> anyhow::Result<()> {
        self.ctx(self.client.remove_reverse(Some(serial), remote))
    }

    pub fn tcpip(&self, serial: &str, port: u16) -> anyhow::Result<()> {
        self.ctx(self.client.tcpip(Some(serial), port))?;
        Ok(())
    }

    pub fn connect(&self, address: &str) -> anyhow::Result<()> {
        let msg = self.ctx(self.client.connect_message(address))?;
        interpret_connect(&msg).map_err(|m| anyhow!(m))
    }

    pub fn disconnect(&self, address: &str) -> anyhow::Result<()> {
        self.ctx(self.client.disconnect_device(address))?;
        Ok(())
    }

    pub fn wlan_ipv4(&self, serial: &str) -> anyhow::Result<Option<String>> {
        for command in ["ip -4 route get 8.8.8.8", "ip -f inet addr"] {
            let out = self.ctx(self.client.shell(Some(serial), command))?;
            let text = format!(
                "{}{}",
                out.stdout_lossy(),
                String::from_utf8_lossy(&out.stderr)
            );
            if let Some(ip) = parse_route_src_ipv4(&text) {
                return Ok(Some(ip));
            }
        }
        Ok(None)
    }
}

/// Bytes of scrcpy-server plus the deflated adb bundle. Referencing this
/// keeps the payloads in the release binary.
pub fn embedded_payload_len() -> usize {
    SCRCPY_SERVER.len()
        + embedded::ADB
            .files
            .iter()
            .map(|f| f.deflated.len())
            .sum::<usize>()
        + embedded::adb_notice().len()
}

/// TouchCTL's NOTICE, the Apache-2.0 text, then the Platform-Tools NOTICE
/// of the embedded adb.
pub fn licenses_text() -> String {
    let mut s = String::new();
    s.push_str(include_str!("../../../../NOTICE"));
    s.push_str("\n\n");
    s.push_str(include_str!("../../../../LICENSES/Apache-2.0.txt"));
    let notice = embedded::adb_notice();
    if !notice.is_empty() {
        s.push_str("\n\n===== Android SDK Platform-Tools NOTICE.txt =====\n\n");
        s.push_str(&notice);
    }
    let _keep = embedded_payload_len();
    s
}
