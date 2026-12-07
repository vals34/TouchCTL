//! Finding or starting the adb server.
//!
//! 1. Ask `host:version` on 127.0.0.1:`ANDROID_ADB_SERVER_PORT` (5037).
//! 2. Anything that accepts the connection is reused, whatever its version.
//!    A version other than 41 is only reported, never "fixed".
//! 3. Only when nothing listens is the embedded adb extracted and started
//!    as `adb -P <port> nodaemon server`. If another server wins the race
//!    for the port, ours fails to bind and exits; nobody gets killed.

use super::cache;
use super::client::{AdbError, Client, Result, ADB_SERVER_VERSION};
use super::embedded;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub const DEFAULT_PORT: u16 = 5037;
const START_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub struct ServerInfo {
    pub addr: SocketAddr,
    /// `None` if the server accepted the connection but gave no usable
    /// `host:version` reply; it is reused anyway.
    pub version: Option<u32>,
    pub started_by_touchctl: bool,
}

impl ServerInfo {
    pub fn version_mismatch(&self) -> bool {
        self.version.is_some_and(|v| v != ADB_SERVER_VERSION)
    }

    /// One line for the log, or `None` when there is nothing to report.
    pub fn warning(&self) -> Option<String> {
        match self.version {
            Some(v) if v != ADB_SERVER_VERSION => Some(format!(
                "adb server on {} speaks protocol {v}, TouchCTL expects {ADB_SERVER_VERSION}; \
                 reusing it anyway",
                self.addr
            )),
            None => Some(format!(
                "adb server on {} gave no version; reusing it anyway",
                self.addr
            )),
            _ => None,
        }
    }
}

/// `ANDROID_ADB_SERVER_PORT`, as the official tools read it.
pub fn port_from_env() -> u16 {
    std::env::var("ANDROID_ADB_SERVER_PORT")
        .ok()
        .and_then(|p| p.trim().parse().ok())
        .filter(|&p| p != 0)
        .unwrap_or(DEFAULT_PORT)
}

pub fn local_addr(port: u16) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, port))
}

/// Reuses the server on `port` or calls `start` to launch one. `start`
/// may return the spawned child so an early exit is reported.
pub fn ensure_server<F>(port: u16, start: F) -> Result<ServerInfo>
where
    F: FnOnce(u16) -> Result<Option<Child>>,
{
    let addr = local_addr(port);
    let client = Client::new(addr);
    match client.server_version() {
        Ok(v) => {
            return Ok(ServerInfo {
                addr,
                version: Some(v),
                started_by_touchctl: false,
            })
        }
        Err(AdbError::NoServer(_)) => {}
        Err(_) => {
            return Ok(ServerInfo {
                addr,
                version: None,
                started_by_touchctl: false,
            })
        }
    }

    let mut child = start(port)?;
    let deadline = Instant::now() + START_TIMEOUT;
    loop {
        match client.server_version() {
            Ok(v) => {
                return Ok(ServerInfo {
                    addr,
                    version: Some(v),
                    started_by_touchctl: true,
                })
            }
            Err(AdbError::NoServer(_)) => {}
            Err(_) => {
                return Ok(ServerInfo {
                    addr,
                    version: None,
                    started_by_touchctl: true,
                })
            }
        }
        if let Some(c) = child.as_mut() {
            if let Ok(Some(status)) = c.try_wait() {
                return Err(AdbError::Server(format!(
                    "embedded adb server exited ({status}) before listening on {addr}{}",
                    log_path()
                        .map(|p| format!("; see {}", p.display()))
                        .unwrap_or_default()
                )));
            }
        }
        if Instant::now() >= deadline {
            return Err(AdbError::Server(format!(
                "adb server did not start listening on {addr} within {}s",
                START_TIMEOUT.as_secs()
            )));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn log_path() -> Option<PathBuf> {
    cache::default_root().map(|r| r.join("adb-server.log"))
}

/// Extracts the embedded adb if needed and starts it as a background
/// server on `port`. Its output goes to `adb-server.log` in the cache.
pub fn start_embedded(port: u16) -> Result<Option<Child>> {
    if embedded::ADB.is_empty() {
        return Err(AdbError::Server(format!(
            "no adb server on {} and this build embeds no adb for this platform; \
             start one with `adb start-server`",
            local_addr(port)
        )));
    }
    let root = cache::default_root()
        .ok_or_else(|| AdbError::Server("cannot locate the user cache directory".into()))?;
    let extracted = cache::ensure_extracted(&root, &embedded::ADB)
        .map_err(|e| AdbError::Server(format!("cannot extract adb to {}: {e}", root.display())))?;

    let log = log_path().and_then(|p| std::fs::File::create(p).ok());
    let (out, err) = match log.and_then(|f| Some((f.try_clone().ok()?, f))) {
        Some((a, b)) => (Stdio::from(a), Stdio::from(b)),
        None => (Stdio::null(), Stdio::null()),
    };

    let mut cmd = Command::new(&extracted.executable);
    cmd.arg("-P")
        .arg(port.to_string())
        .arg("nodaemon")
        .arg("server")
        .current_dir(&extracted.dir)
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err);
    detach(&mut cmd);
    let child = cmd.spawn().map_err(|e| {
        AdbError::Server(format!(
            "cannot start {}: {e}",
            extracted.executable.display()
        ))
    })?;
    Ok(Some(child))
}

/// Keeps the server alive after TouchCTL exits or gets Ctrl+C.
#[cfg(unix)]
fn detach(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
}

#[cfg(windows)]
fn detach(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
}

#[cfg(not(any(unix, windows)))]
fn detach(_cmd: &mut Command) {}
