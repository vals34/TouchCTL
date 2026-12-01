//! Injection backends: scrcpy control socket (preferred) and adb fallback.
//!
//! A dedicated worker thread owns the backend so DOWN/MOVE/UP stay in
//! order and the input loop never waits on `adb`.

use crate::coords::{adb_output, Screen};
use crate::mapper::TouchCmd;
use crate::protocol::{encode_finger, ACTION_DOWN, ACTION_MOVE, ACTION_UP};
use anyhow::{anyhow, Context, Result};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;

pub enum InjectEvent {
    Touch(TouchCmd),
    Shutdown,
}

pub struct Injector {
    tx: Sender<InjectEvent>,
}

impl Injector {
    pub fn start(backend: Backend, screen: Screen) -> Self {
        let (tx, rx) = mpsc::channel::<InjectEvent>();
        thread::Builder::new()
            .name("touchctl-inject".into())
            .spawn(move || {
                let mut backend = backend;
                while let Ok(ev) = rx.recv() {
                    match ev {
                        InjectEvent::Touch(cmd) => {
                            if let Err(e) = backend.send(cmd, screen) {
                                eprintln!("injection failed: {e}");
                            }
                        }
                        InjectEvent::Shutdown => break,
                    }
                }
            })
            .expect("failed to start injection thread");
        Self { tx }
    }

    pub fn send(&self, cmds: Vec<TouchCmd>) {
        for cmd in cmds {
            if self.tx.send(InjectEvent::Touch(cmd)).is_err() {
                eprintln!("injection thread stopped");
                break;
            }
        }
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(InjectEvent::Shutdown);
    }
}

pub enum Backend {
    Scrcpy(TcpStream),
    Adb { motionevent: bool },
}

impl Backend {
    fn send(&mut self, cmd: TouchCmd, screen: Screen) -> Result<()> {
        match self {
            Backend::Scrcpy(stream) => {
                let pkt = encode_finger(
                    cmd.action,
                    cmd.pointer_id,
                    cmd.x,
                    cmd.y,
                    screen.width as u16,
                    screen.height as u16,
                );
                stream
                    .write_all(&pkt)
                    .and_then(|_| stream.flush())
                    .context("writing INJECT_TOUCH_EVENT to scrcpy control socket")?;
                Ok(())
            }
            Backend::Adb { motionevent } => adb_send(cmd, *motionevent),
        }
    }
}

fn adb_send(cmd: TouchCmd, use_motionevent: bool) -> Result<()> {
    let x = cmd.x.to_string();
    let y = cmd.y.to_string();
    if use_motionevent {
        let action = match cmd.action {
            ACTION_DOWN => "DOWN",
            ACTION_UP => "UP",
            ACTION_MOVE => "MOVE",
            _ => "MOVE",
        };
        // Android 13+ supports real down/move/up this way. Multi-touch
        // (joystick + aim together) is not reliable here — use the scrcpy
        // socket for that.
        return adb_run(&["shell", "input", "motionevent", action, &x, &y]);
    }
    // Older Android: approximate with tap / swipe.
    match cmd.action {
        ACTION_DOWN | ACTION_UP => {
            // A true hold needs scrcpy or `sendevent`; this is a pulse.
            adb_run(&["shell", "input", "tap", &x, &y])
        }
        ACTION_MOVE => {
            // 400 ms stationary swipe ≈ a long press / drag step.
            adb_run(&["shell", "input", "swipe", &x, &y, &x, &y, "50"])
        }
        _ => Ok(()),
    }
}

fn adb_run(args: &[&str]) -> Result<()> {
    adb_output(args).map(|_| ())
}

/// Pick the best available backend.
///
/// 1. `--control-port` (already-forwarded scrcpy control socket)
/// 2. A control-only `scrcpy-server` sidecar, if the jar can be found
/// 3. `adb shell input` fallback
pub fn select_backend(
    control_port: Option<u16>,
    adb_only: bool,
    handshake: bool,
) -> Result<(Backend, &'static str)> {
    if adb_only {
        return Ok((open_adb()?, "adb input (forced)"));
    }
    if let Some(port) = control_port {
        match connect_scrcpy(port, handshake) {
            Ok(stream) => {
                return Ok((Backend::Scrcpy(stream), "scrcpy control socket"));
            }
            Err(e) => {
                eprintln!("could not use --control-port {port}: {e}");
            }
        }
    }
    match start_sidecar(handshake) {
        Ok(stream) => Ok((Backend::Scrcpy(stream), "scrcpy-server sidecar")),
        Err(e) => {
            eprintln!("scrcpy control socket not available ({e}); falling back to adb input");
            Ok((open_adb()?, "adb input (fallback)"))
        }
    }
}

fn open_adb() -> Result<Backend> {
    // Probe motionevent with a harmless query: missing adb must still
    // produce the clear "not found" error.
    adb_output(&["version"])?;
    let motionevent = adb_output(&["shell", "input", "help"])
        .map(|s| s.to_ascii_lowercase().contains("motionevent"))
        .unwrap_or(false);
    if !motionevent {
        eprintln!(
            "this Android build may not support `input motionevent`; \
             holds and joystick will be approximated with tap/swipe. \
             Real down/up tracking needs the scrcpy control socket or sendevent."
        );
    }
    Ok(Backend::Adb { motionevent })
}

/// Connect to 127.0.0.1:port and perform the scrcpy forward-tunnel handshake
/// (dummy byte + 64-byte device name) when `handshake` is true.
pub fn connect_scrcpy(port: u16, handshake: bool) -> Result<TcpStream> {
    let addr = format!("127.0.0.1:{port}");
    let mut stream = TcpStream::connect(&addr)
        .with_context(|| format!("connecting to scrcpy control socket at {addr}"))?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    if handshake {
        let mut dummy = [0u8; 1];
        stream
            .read_exact(&mut dummy)
            .context("reading scrcpy dummy byte (is the server up, and is this a forward tunnel?)")?;
        let mut name = [0u8; 64];
        stream
            .read_exact(&mut name)
            .context("reading scrcpy 64-byte device name")?;
        let name = String::from_utf8_lossy(&name)
            .trim_end_matches('\0')
            .trim()
            .to_string();
        if !name.is_empty() {
            println!("scrcpy control connected ({name})");
        } else {
            println!("scrcpy control connected");
        }
    }
    // Writes should not stall the injector thread forever, but they also
    // shouldn't be limited to a few milliseconds.
    stream.set_read_timeout(None)?;
    Ok(stream)
}

/// Try to launch a control-only scrcpy-server (video=false, audio=false)
/// on a private abstract socket so it does not clash with a running
/// `scrcpy` display client.
fn start_sidecar(handshake: bool) -> Result<TcpStream> {
    let jar = find_scrcpy_server().ok_or_else(|| {
        anyhow!("scrcpy-server jar not found (install scrcpy, or pass --control-port)")
    })?;
    let version = scrcpy_version().ok_or_else(|| anyhow!("could not parse `scrcpy --version`"))?;
    let port: u16 = 27184;
    // 31-bit scid so several instances can coexist; socket name is scrcpy_<08x>.
    let scid: u32 = 0x70c4_c701 & 0x7fff_ffff;
    let abstract_name = format!("scrcpy_{scid:08x}");

    let _ = Command::new("adb")
        .args(["forward", "--remove", &format!("tcp:{port}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    adb_output(&["forward", &format!("tcp:{port}"), &format!("localabstract:{abstract_name}")])?;

    let remote = "/data/local/tmp/touchctl-scrcpy-server.jar";
    adb_output(&["push", jar.to_str().unwrap_or(""), remote])?;

    // Start the server in the background. `--` is not used; args are
    // key=value options understood by scrcpy 2.x/3.x/4.x.
    let cmd = format!(
        "CLASSPATH={remote} app_process / com.genymobile.scrcpy.Server {version} \
         scid={scid} tunnel_forward=true video=false audio=false control=true \
         send_dummy_byte=true send_device_meta=true cleanup=true log_level=warn"
    );
    println!("starting scrcpy-server {version} sidecar on port {port}…");
    let _child = Command::new("adb")
        .args(["shell", &cmd])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("starting scrcpy-server sidecar")?;

    let mut last_err = anyhow!("timed out connecting to sidecar");
    for _ in 0..20 {
        thread::sleep(Duration::from_millis(150));
        match connect_scrcpy(port, handshake) {
            Ok(s) => return Ok(s),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

fn find_scrcpy_server() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("SCRCPY_SERVER_PATH") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let mut candidates = vec![
        PathBuf::from("/usr/share/scrcpy/scrcpy-server"),
        PathBuf::from("/usr/local/share/scrcpy/scrcpy-server"),
        PathBuf::from("/usr/lib/scrcpy/scrcpy-server"),
    ];
    if let Ok(out) = Command::new("which").arg("scrcpy").output() {
        if out.status.success() {
            if let Ok(path) = String::from_utf8(out.stdout) {
                if let Some(dir) = Path::new(path.trim()).parent() {
                    candidates.push(dir.join("scrcpy-server"));
                    candidates.push(dir.join("../share/scrcpy/scrcpy-server"));
                }
            }
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

fn scrcpy_version() -> Option<String> {
    let out = Command::new("scrcpy").arg("--version").output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    parse_scrcpy_version(&format!("{text}\n{err}"))
}

pub fn parse_scrcpy_version(text: &str) -> Option<String> {
    // "scrcpy 3.1.1 <https://…>" or "scrcpy 2.7"
    for token in text.split_whitespace() {
        let t = token.trim().trim_matches(|c: char| !c.is_ascii_digit() && c != '.');
        let mut parts = t.split('.');
        if parts.next()?.chars().all(|c| c.is_ascii_digit())
            && parts.next().is_some_and(|p| p.chars().all(|c| c.is_ascii_digit()))
        {
            // Keep major.minor.patch (drop trailing junk).
            let clean: String = t
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if !clean.is_empty() {
                return Some(clean);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_version_from_typical_output() {
        assert_eq!(
            parse_scrcpy_version("scrcpy 3.1.1 <https://github.com/Genymobile/scrcpy>"),
            Some("3.1.1".into())
        );
        assert_eq!(parse_scrcpy_version("scrcpy 2.7\n"), Some("2.7".into()));
        assert_eq!(parse_scrcpy_version("not installed"), None);
    }
}
