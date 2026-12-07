//! Fake adb server on TCP: reuse, a different protocol number, and no kill.

use super::client::{AdbError, Client, Connection, ADB_SERVER_VERSION};
use super::server::ensure_server;
use super::{Adb, SCRCPY_SERVER, SCRCPY_SERVER_VERSION};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[derive(Clone)]
struct Script {
    /// Protocol number returned by `host:version`, as four hex digits.
    version: &'static str,
    devices: &'static str,
    features: &'static str,
    connect_msg: &'static str,
    forward_error: Option<&'static str>,
    /// `None` keeps the shell open until the client closes it.
    shell_exit: Option<u8>,
    shell_stdout: &'static [u8],
    shell_stderr: &'static [u8],
    route: &'static [u8],
}

impl Default for Script {
    fn default() -> Self {
        Script {
            version: "0029",
            devices: "0123456789ABCDEF device usb:1-1 product:taimen model:Pixel_2_XL device:taimen transport_id:1\n",
            features: "cmd,stat_v2",
            connect_msg: "connected to 127.0.0.1:5555",
            forward_error: None,
            shell_exit: Some(0),
            shell_stdout: b"hello\n",
            shell_stderr: b"warn\n",
            route: b"8.8.8.8 via 10.0.0.1 dev wlan0 src 10.0.0.8 uid 0\n",
        }
    }
}

struct Fake {
    port: u16,
    log: Arc<Mutex<Vec<String>>>,
    pushed: Arc<Mutex<Vec<u8>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Fake {
    fn start(port: u16, script: Script) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let log = Arc::new(Mutex::new(Vec::new()));
        let pushed = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = thread::spawn({
            let log = Arc::clone(&log);
            let pushed = Arc::clone(&pushed);
            let stop = Arc::clone(&stop);
            move || {
                while !stop.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((sock, _)) => {
                            let _ = sock.set_nonblocking(false);
                            let _ = sock.set_read_timeout(Some(Duration::from_secs(5)));
                            let script = script.clone();
                            let log = Arc::clone(&log);
                            let pushed = Arc::clone(&pushed);
                            thread::spawn(move || handle(sock, script, log, pushed));
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            }
        });
        Fake {
            port,
            log,
            pushed,
            stop,
            thread: Some(thread),
        }
    }

    fn requests(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    fn assert_no_kill(&self) {
        for req in self.requests() {
            assert_ne!(
                req.rsplit(':').next(),
                Some("kill"),
                "sent a kill request: {req}"
            );
        }
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn handle(
    mut sock: TcpStream,
    script: Script,
    log: Arc<Mutex<Vec<String>>>,
    pushed: Arc<Mutex<Vec<u8>>>,
) {
    loop {
        let Some(req) = read_req(&mut sock) else {
            return;
        };
        log.lock().unwrap().push(req.clone());
        if req == "host:version" {
            write_string(&mut sock, script.version);
            return;
        }
        if req.contains("devices") {
            write_string(&mut sock, script.devices);
            return;
        }
        if req.ends_with(":features") {
            write_string(&mut sock, script.features);
            return;
        }
        if req.starts_with("host:transport") {
            write_all(&mut sock, b"OKAY");
            continue;
        }
        if req.starts_with("host:connect:") {
            write_string(&mut sock, script.connect_msg);
            return;
        }
        if req.starts_with("host:disconnect:") {
            write_string(&mut sock, "disconnected");
            return;
        }
        if req.contains(":forward:") {
            match script.forward_error {
                Some(msg) => write_fail(&mut sock, msg),
                None => write_all(&mut sock, b"OKAY"),
            }
            return;
        }
        if req.contains(":killforward:") {
            write_all(&mut sock, b"OKAY");
            return;
        }
        if req.starts_with("tcpip:") {
            write_all(&mut sock, b"OKAY");
            write_all(&mut sock, b"restarting in TCP mode port: 5555\n");
            return;
        }
        if req == "sync:" {
            write_all(&mut sock, b"OKAY");
            read_sync(&mut sock, &pushed);
            return;
        }
        if let Some(command) = req.strip_prefix("shell,v2,raw:") {
            write_all(&mut sock, b"OKAY");
            let bytes = if command.contains("ip ") {
                script.route
            } else {
                script.shell_stdout
            };
            write_v2(&mut sock, 1, bytes);
            if !script.shell_stderr.is_empty() && !command.contains("ip ") {
                write_v2(&mut sock, 2, script.shell_stderr);
            }
            match script.shell_exit {
                Some(code) => write_v2(&mut sock, 3, &[code]),
                None => hold(&mut sock),
            }
            return;
        }
        if let Some(command) = req.strip_prefix("shell:") {
            write_all(&mut sock, b"OKAY");
            let bytes = if command.contains("ip ") {
                script.route
            } else {
                script.shell_stdout
            };
            write_all(&mut sock, bytes);
            if script.shell_exit.is_none() {
                hold(&mut sock);
            }
            return;
        }
        write_fail(&mut sock, "unhandled in fake server");
        return;
    }
}

fn hold(sock: &mut TcpStream) {
    let mut buf = [0u8; 32];
    loop {
        match sock.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
    }
}

fn read_sync(sock: &mut TcpStream, pushed: &Mutex<Vec<u8>>) {
    loop {
        let mut head = [0u8; 8];
        if sock.read_exact(&mut head).is_err() {
            return;
        }
        let len = u32::from_le_bytes(head[4..].try_into().unwrap()) as usize;
        // SEND and DATA carry `len` bytes afterwards. DONE's integer is the
        // mtime, QUIT's is zero: neither is followed by a body.
        match &head[..4] {
            b"SEND" | b"DATA" => {
                let mut body = vec![0u8; len];
                if len > 0 && sock.read_exact(&mut body).is_err() {
                    return;
                }
                if &head[..4] == b"DATA" {
                    pushed.lock().unwrap().extend_from_slice(&body);
                }
            }
            b"DONE" => {
                let _ = sock.write_all(b"OKAY");
                let _ = sock.write_all(&0u32.to_le_bytes());
            }
            b"QUIT" => return,
            _ => {}
        }
    }
}

fn read_req(sock: &mut TcpStream) -> Option<String> {
    let mut lenb = [0u8; 4];
    sock.read_exact(&mut lenb).ok()?;
    let len = usize::from_str_radix(std::str::from_utf8(&lenb).ok()?, 16).ok()?;
    let mut buf = vec![0u8; len];
    sock.read_exact(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn write_all(sock: &mut TcpStream, bytes: &[u8]) {
    let _ = sock.write_all(bytes);
}

fn write_string(sock: &mut TcpStream, text: &str) {
    write_all(sock, b"OKAY");
    write_all(sock, format!("{:04x}", text.len()).as_bytes());
    write_all(sock, text.as_bytes());
}

fn write_fail(sock: &mut TcpStream, text: &str) {
    write_all(sock, b"FAIL");
    write_all(sock, format!("{:04x}", text.len()).as_bytes());
    write_all(sock, text.as_bytes());
}

fn write_v2(sock: &mut TcpStream, id: u8, data: &[u8]) {
    let mut head = [0u8; 5];
    head[0] = id;
    head[1..].copy_from_slice(&(data.len() as u32).to_le_bytes());
    write_all(sock, &head);
    write_all(sock, data);
}

fn no_start(_: u16) -> super::client::Result<Option<std::process::Child>> {
    panic!("embedded adb must not be started when a server already answers");
}

#[test]
fn reuses_a_server_on_the_expected_version_and_never_kills_it() {
    let fake = Fake::start(0, Script::default());
    let adb = Adb::connect_with(fake.port, no_start).unwrap();
    assert_eq!(adb.server().version, Some(ADB_SERVER_VERSION));
    assert!(!adb.server().started_by_touchctl);
    assert!(!adb.server().version_mismatch());
    assert!(adb.server().warning().is_none());

    let devices = adb.devices().unwrap();
    assert_eq!(devices.len(), 1);
    assert!(devices[0].ready());
    assert_eq!(devices[0].model.as_deref(), Some("Pixel 2 XL"));
    assert_eq!(devices[0].serial, "0123456789ABCDEF");

    adb.push_bytes(
        "0123456789ABCDEF",
        b"jar-bytes",
        "/data/local/tmp/scrcpy-server.jar",
    )
    .unwrap();
    assert_eq!(fake.pushed.lock().unwrap().as_slice(), b"jar-bytes");

    adb.forward("0123456789ABCDEF", 27183, "localabstract:scrcpy_000000ab")
        .unwrap();
    adb.reverse("0123456789ABCDEF", "localabstract:scrcpy_000000ab", 27183)
        .unwrap();
    adb.reverse_remove("0123456789ABCDEF", "localabstract:scrcpy_000000ab")
        .unwrap();
    adb.forward_remove("0123456789ABCDEF", 27183).unwrap();
    adb.tcpip("0123456789ABCDEF", 5555).unwrap();
    adb.connect("127.0.0.1:5555").unwrap();
    adb.disconnect("127.0.0.1:5555").unwrap();

    let mut shell = adb.shell("0123456789ABCDEF", "echo hi").unwrap();
    let mut out = String::new();
    shell
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    let mut err = String::new();
    shell
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    assert_eq!(out, "hello\n");
    assert_eq!(err, "warn\n");
    assert_eq!(shell.wait().unwrap().code, Some(0));

    assert_eq!(
        adb.wlan_ipv4("0123456789ABCDEF").unwrap().as_deref(),
        Some("10.0.0.8")
    );

    fake.assert_no_kill();
    let reqs = fake.requests();
    assert!(reqs.iter().any(|r| r == "host:version"));
    assert!(reqs.iter().any(|r| r.contains("devices-l")));
    assert!(reqs.iter().any(|r| r.starts_with("sync:") || r == "sync:"));
    assert!(reqs
        .iter()
        .any(|r| r.contains("forward:tcp:27183;localabstract:scrcpy_000000ab")));
    assert!(reqs
        .iter()
        .any(|r| r.contains("reverse:forward:localabstract:scrcpy_000000ab;tcp:27183")));
    assert!(reqs.iter().any(|r| r == "tcpip:5555"));
    assert!(reqs.iter().all(|r| r != "host:kill"));
}

#[test]
fn a_different_protocol_number_is_reused_and_reported() {
    let mut script = Script::default();
    script.version = "0028"; // 40, not 41
    script.forward_error = Some("unknown host service");
    let fake = Fake::start(0, script);
    let adb = Adb::connect_with(fake.port, no_start).unwrap();
    assert_eq!(adb.server().version, Some(40));
    assert!(adb.server().version_mismatch());
    assert!(!adb.server().started_by_touchctl);
    let warning = adb.server().warning().unwrap();
    assert!(warning.contains("40"));
    assert!(warning.contains("41"));

    let err = adb
        .forward("0123456789ABCDEF", 27183, "localabstract:scrcpy")
        .unwrap_err();
    let text = format!("{err:#}");
    assert!(text.contains("unknown host service"), "{text}");
    assert!(text.contains("protocol 40"), "{text}");
    assert!(text.contains("protocol 41"), "{text}");
    assert!(text.contains("left running"), "{text}");
    fake.assert_no_kill();
}

#[test]
fn host_kill_is_refused_before_any_byte_is_sent() {
    let fake = Fake::start(0, Script::default());
    let addr = std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, fake.port));
    let mut conn = Connection::open(addr, Some(Duration::from_secs(2))).unwrap();
    let err = conn.request("host:kill").unwrap_err();
    assert!(matches!(err, AdbError::Forbidden(_)));
    let err = conn.request("host-serial:abc:kill").unwrap_err();
    assert!(matches!(err, AdbError::Forbidden(_)));
    thread::sleep(Duration::from_millis(30));
    assert!(
        fake.requests().is_empty(),
        "kill left the client: {:?}",
        fake.requests()
    );
}

#[test]
fn closed_port_starts_the_server_and_a_dead_child_is_reported() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);

    let started = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&started);
    let info = ensure_server(port, move |p| {
        flag.store(true, Ordering::SeqCst);
        // Leak the fake for the rest of the process: the server must stay up
        // while ensure_server reads host:version.
        let fake = Fake::start(p, Script::default());
        std::mem::forget(fake);
        Ok(None)
    })
    .unwrap();
    assert!(started.load(Ordering::SeqCst));
    assert!(info.started_by_touchctl);
    assert_eq!(info.version, Some(ADB_SERVER_VERSION));

    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let closed_port = closed.local_addr().unwrap().port();
    drop(closed);
    let child = std::process::Command::new("true").spawn().unwrap();
    let err = ensure_server(closed_port, move |_| Ok(Some(child))).unwrap_err();
    let text = err.to_string();
    assert!(text.contains("exited"), "{text}");
    assert!(!text.contains("host:kill"), "{text}");
}

#[test]
fn connect_failure_text_is_an_error() {
    let mut script = Script::default();
    script.connect_msg = "failed to connect to 10.0.0.9:5555";
    let fake = Fake::start(0, script);
    let adb = Adb::connect_with(fake.port, no_start).unwrap();
    let err = adb.connect("10.0.0.9:5555").unwrap_err();
    assert!(err.to_string().contains("failed to connect"));
    fake.assert_no_kill();
}

#[test]
fn killing_a_shell_sends_no_host_kill() {
    let mut script = Script::default();
    script.shell_exit = None;
    let fake = Fake::start(0, script);
    let adb = Adb::connect_with(fake.port, no_start).unwrap();
    let mut shell = adb.shell("0123456789ABCDEF", "app_process").unwrap();
    let mut buf = [0u8; 6];
    shell.stdout.as_mut().unwrap().read_exact(&mut buf).unwrap();
    assert_eq!(&buf, b"hello\n");
    shell.kill().unwrap();
    let status = shell.wait().unwrap();
    assert_eq!(status.code, None);
    fake.assert_no_kill();
}

#[test]
fn extracted_adb_is_platform_tools_34() {
    let root = tempfile::tempdir().unwrap();
    let extracted = super::cache::ensure_extracted(root.path(), &super::embedded::ADB).unwrap();
    let out = std::process::Command::new(&extracted.executable)
        .arg("version")
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
    assert!(
        text.contains("Android Debug Bridge version 1.0.41"),
        "{text}"
    );
    assert!(text.contains("34.0.4-10411341"), "{text}");
}

#[test]
fn embedded_payloads_match_the_pinned_versions() {
    assert_eq!(SCRCPY_SERVER_VERSION, "5.0.1");
    assert_eq!(SCRCPY_SERVER_VERSION, crate::server::SCRCPY_SERVER_VERSION);
    assert!(SCRCPY_SERVER.starts_with(b"PK\x03\x04"));
    assert!(SCRCPY_SERVER.len() > 100_000);
    assert!(!super::embedded::ADB.is_empty());
    assert_eq!(super::embedded::ADB.build, "34.0.4-10411341");
    assert_eq!(super::embedded::ADB.fingerprint.len(), 12);
    assert!(super::embedded::adb_notice().contains("Apache License"));
    let client = Client::new(std::net::SocketAddr::from((
        std::net::Ipv4Addr::LOCALHOST,
        1,
    )));
    // Construction must not touch the network.
    assert_eq!(client.addr().port(), 1);
}
