//! Client side of the adb server protocol (the "smart socket" on
//! 127.0.0.1:5037), so TouchCTL never runs the official `adb` client.
//!
//! Every request is `<4 hex digits length><service>` answered by `OKAY` or
//! `FAIL<4 hex length><message>`. Device services first select a transport
//! (`host:transport:<serial>`) and then reuse the same socket.

use std::fmt;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// `ADB_SERVER_VERSION` of the embedded Platform-Tools 34.0.4. The official
/// client kills any server reporting another number; TouchCTL only logs it.
pub const ADB_SERVER_VERSION: u32 = 41;

const SYNC_DATA_MAX: usize = 64 * 1024;
const SYNC_PATH_MAX: usize = 1024;

#[derive(Debug)]
pub enum AdbError {
    /// Nothing accepted the TCP connection.
    NoServer(io::Error),
    Io(io::Error),
    /// The server or device answered `FAIL`.
    Refused {
        service: String,
        message: String,
        /// Filled in by [`super::Adb`] so the message can name both versions.
        server_version: Option<u32>,
    },
    Protocol(String),
    /// Requests TouchCTL must never send, such as `host:kill`.
    Forbidden(String),
    Server(String),
}

impl fmt::Display for AdbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AdbError::NoServer(e) => write!(f, "no adb server reachable: {e}"),
            AdbError::Io(e) => write!(f, "adb connection error: {e}"),
            AdbError::Refused {
                service,
                message,
                server_version,
            } => {
                write!(f, "adb refused `{service}`: {message}")?;
                if let Some(v) = server_version {
                    write!(
                        f,
                        " (running adb server: protocol {v}; TouchCTL embeds adb {} protocol \
                         {ADB_SERVER_VERSION}; the server was left running as is)",
                        super::embedded::ADB.build
                    )?;
                }
                Ok(())
            }
            AdbError::Protocol(m) => write!(f, "adb protocol error: {m}"),
            AdbError::Forbidden(s) => write!(f, "TouchCTL never sends `{s}` to the adb server"),
            AdbError::Server(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for AdbError {}

impl From<io::Error> for AdbError {
    fn from(e: io::Error) -> Self {
        AdbError::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, AdbError>;

/// Same shape as the video foundation's `adb::DeviceState`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceState {
    Device,
    Unauthorized,
    Offline,
    Other(String),
}

/// Same shape as the video foundation's `adb::Transport`.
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

/// Outcome of a shell the video layer can stop. Not a `std::process::Child`:
/// the official adb client is never executed. `stdout` and `stderr` are the
/// two streams the scrcpy session reads for logs; `kill` closes the socket,
/// which stops the remote command.
pub struct ShellSession {
    pub stdout: Option<std::io::PipeReader>,
    pub stderr: Option<std::io::PipeReader>,
    killer: Option<TcpStream>,
    done: std::sync::mpsc::Receiver<ShellStatus>,
    status: Option<ShellStatus>,
}

/// Replaces `std::process::ExitStatus` for [`ShellSession`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShellStatus {
    pub code: Option<u8>,
}

impl fmt::Display for ShellStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.code {
            Some(code) => write!(f, "exit code {code}"),
            None => write!(f, "closed"),
        }
    }
}

impl ShellSession {
    fn spawn(mut stream: TcpStream, v2: bool) -> Result<Self> {
        stream.set_read_timeout(None)?;
        stream.set_write_timeout(None)?;
        let killer = stream.try_clone()?;
        let (out_r, mut out_w) = std::io::pipe()?;
        let (err_r, mut err_w) = std::io::pipe()?;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("touchctl-adb-shell".into())
            .spawn(move || {
                let status = if v2 {
                    read_shell_v2_to(&mut stream, &mut out_w, &mut err_w)
                } else {
                    copy_raw(&mut stream, &mut out_w)
                };
                drop(out_w);
                drop(err_w);
                let _ = tx.send(status);
            })
            .map_err(AdbError::Io)?;
        Ok(ShellSession {
            stdout: Some(out_r),
            stderr: Some(err_r),
            killer: Some(killer),
            done: rx,
            status: None,
        })
    }

    /// Closes the shell socket. The remote command ends with the socket.
    pub fn kill(&mut self) -> io::Result<()> {
        if let Some(stream) = self.killer.take() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
        Ok(())
    }

    pub fn try_wait(&mut self) -> io::Result<Option<ShellStatus>> {
        if let Some(status) = self.status {
            return Ok(Some(status));
        }
        match self.done.try_recv() {
            Ok(status) => {
                self.status = Some(status);
                Ok(Some(status))
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => Ok(None),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                let status = ShellStatus { code: None };
                self.status = Some(status);
                Ok(Some(status))
            }
        }
    }

    pub fn wait(&mut self) -> io::Result<ShellStatus> {
        loop {
            if let Some(status) = self.try_wait()? {
                return Ok(status);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for ShellSession {
    fn drop(&mut self) {
        let _ = self.kill();
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShellOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// `None` when the device only speaks the legacy shell protocol.
    pub exit_code: Option<u8>,
}

impl ShellOutput {
    pub fn stdout_lossy(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }
}

fn is_kill_request(service: &str) -> bool {
    service.starts_with("host") && service.rsplit(':').next() == Some("kill")
}

/// One socket to the adb server.
pub struct Connection {
    stream: TcpStream,
}

impl Connection {
    pub fn open(addr: SocketAddr, timeout: Option<Duration>) -> Result<Self> {
        let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))
            .map_err(AdbError::NoServer)?;
        stream.set_read_timeout(timeout)?;
        stream.set_write_timeout(timeout)?;
        let _ = stream.set_nodelay(true);
        Ok(Connection { stream })
    }

    /// Sends a request and reads its `OKAY`/`FAIL` status.
    pub fn request(&mut self, service: &str) -> Result<()> {
        if is_kill_request(service) {
            return Err(AdbError::Forbidden(service.to_owned()));
        }
        if service.len() > 0xffff {
            return Err(AdbError::Protocol(format!(
                "request too long: {}",
                service.len()
            )));
        }
        self.stream
            .write_all(format!("{:04x}{service}", service.len()).as_bytes())?;
        self.read_status(service)
    }

    pub fn read_status(&mut self, service: &str) -> Result<()> {
        let mut status = [0u8; 4];
        self.stream.read_exact(&mut status)?;
        match &status {
            b"OKAY" => Ok(()),
            b"FAIL" => Err(AdbError::Refused {
                service: service.to_owned(),
                message: self.read_string().unwrap_or_default(),
                server_version: None,
            }),
            other => Err(AdbError::Protocol(format!(
                "unexpected status {:?} for `{service}`",
                String::from_utf8_lossy(other)
            ))),
        }
    }

    /// Reads a `<4 hex length><payload>` string.
    pub fn read_string(&mut self) -> Result<String> {
        let mut len = [0u8; 4];
        self.stream.read_exact(&mut len)?;
        let len = std::str::from_utf8(&len)
            .ok()
            .and_then(|s| usize::from_str_radix(s, 16).ok())
            .ok_or_else(|| AdbError::Protocol(format!("bad length prefix {len:?}")))?;
        let mut buf = vec![0u8; len];
        self.stream.read_exact(&mut buf)?;
        Ok(String::from_utf8_lossy(&buf).into_owned())
    }

    pub fn read_to_end(&mut self) -> Result<Vec<u8>> {
        let mut buf = Vec::new();
        self.stream.read_to_end(&mut buf)?;
        Ok(buf)
    }

    pub fn into_stream(self) -> TcpStream {
        self.stream
    }
}

/// Stateless client: each call opens its own connection, as the official
/// client does.
#[derive(Debug, Clone)]
pub struct Client {
    addr: SocketAddr,
    timeout: Option<Duration>,
}

impl Client {
    pub fn new(addr: SocketAddr) -> Self {
        Client {
            addr,
            timeout: Some(Duration::from_secs(30)),
        }
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    fn connect(&self) -> Result<Connection> {
        Connection::open(self.addr, self.timeout)
    }

    fn host_query(&self, service: &str) -> Result<String> {
        let mut c = self.connect()?;
        c.request(service)?;
        c.read_string()
    }

    /// `host:version`: the server's protocol number (41 for adb 34.0.4).
    pub fn server_version(&self) -> Result<u32> {
        let s = self.host_query("host:version")?;
        u32::from_str_radix(s.trim(), 16)
            .map_err(|_| AdbError::Protocol(format!("bad version reply {s:?}")))
    }

    pub fn devices(&self) -> Result<Vec<Device>> {
        Ok(parse_device_list(&self.host_query("host:devices-l")?))
    }

    pub fn features(&self, serial: Option<&str>) -> Result<Vec<String>> {
        let s = self.host_query(&host_service(serial, "features"))?;
        Ok(s.split(',')
            .map(str::trim)
            .filter(|f| !f.is_empty())
            .map(String::from)
            .collect())
    }

    /// A connection already switched to the device's transport.
    pub fn transport(&self, serial: Option<&str>) -> Result<Connection> {
        let mut c = self.connect()?;
        match serial {
            Some(s) => c.request(&format!("host:transport:{s}"))?,
            None => c.request("host:transport-any")?,
        }
        Ok(c)
    }

    /// Runs a command to completion. Uses shell protocol v2 (separate
    /// stderr and exit code) when the device supports it.
    pub fn shell(&self, serial: Option<&str>, command: &str) -> Result<ShellOutput> {
        let v2 = self
            .features(serial)
            .map(|f| f.iter().any(|x| x == "shell_v2"))
            .unwrap_or(false);
        if v2 {
            let mut c = self.transport(serial)?;
            c.request(&format!("shell,v2,raw:{command}"))?;
            read_shell_v2(&mut c.stream)
        } else {
            let mut c = self.transport(serial)?;
            c.request(&format!("shell:{command}"))?;
            Ok(ShellOutput {
                stdout: c.read_to_end()?,
                ..Default::default()
            })
        }
    }

    /// Starts a long-running command (such as the scrcpy server). Prefers
    /// shell protocol v2 so stdout and stderr stay apart; falls back when
    /// the device refuses v2.
    pub fn open_shell_session(&self, serial: Option<&str>, command: &str) -> Result<ShellSession> {
        let v2 = format!("shell,v2,raw:{command}");
        match self.open_service(serial, &v2) {
            Ok(stream) => ShellSession::spawn(stream, true),
            Err(AdbError::Refused { .. }) => {
                let stream = self.open_service(serial, &format!("shell:{command}"))?;
                ShellSession::spawn(stream, false)
            }
            Err(e) => Err(e),
        }
    }

    fn open_service(&self, serial: Option<&str>, service: &str) -> Result<TcpStream> {
        let mut c = self.transport(serial)?;
        c.request(service)?;
        c.stream.set_read_timeout(None)?;
        c.stream.set_write_timeout(None)?;
        Ok(c.into_stream())
    }

    /// Raw `host:connect` reply. The caller interprets the text.
    pub fn connect_message(&self, address: &str) -> Result<String> {
        self.host_query(&format!("host:connect:{address}"))
    }

    /// Writes `data` to `remote_path` through the sync protocol, straight
    /// from memory. `mode` is the permission bits, e.g. `0o644`.
    pub fn push(
        &self,
        serial: Option<&str>,
        data: &[u8],
        remote_path: &str,
        mode: u32,
    ) -> Result<()> {
        let header = format!("{remote_path},{}", 0o100000 | (mode & 0o7777));
        if header.len() > SYNC_PATH_MAX {
            return Err(AdbError::Protocol(format!(
                "remote path too long: {remote_path}"
            )));
        }
        let mut c = self.transport(serial)?;
        c.request("sync:")?;
        let service = format!("push {remote_path}");

        let mtime = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as u32)
            .unwrap_or(0);
        let sent = (|| -> io::Result<()> {
            let s = &mut c.stream;
            sync_packet(s, b"SEND", header.len() as u32)?;
            s.write_all(header.as_bytes())?;
            for chunk in data.chunks(SYNC_DATA_MAX) {
                sync_packet(s, b"DATA", chunk.len() as u32)?;
                s.write_all(chunk)?;
            }
            sync_packet(s, b"DONE", mtime)
        })();

        // adbd may answer FAIL early and close; prefer its message over the
        // broken pipe.
        let reply = read_sync_status(&mut c.stream, &service);
        match (sent, reply) {
            (_, Err(e @ AdbError::Refused { .. })) => Err(e),
            (Err(e), _) => Err(e.into()),
            (Ok(()), Err(e)) => Err(e),
            (Ok(()), Ok(())) => {
                let _ = sync_packet(&mut c.stream, b"QUIT", 0);
                Ok(())
            }
        }
    }

    /// `adb forward LOCAL REMOTE`. One status: Platform-Tools 34 answers
    /// `OKAY` or `FAIL`, then the chosen port only when `local` is `tcp:0`.
    pub fn forward(&self, serial: Option<&str>, local: &str, remote: &str) -> Result<Option<u16>> {
        let mut c = self.connect()?;
        let service = host_service(serial, &format!("forward:{local};{remote}"));
        c.request(&service)?;
        read_allocated_port(&mut c, local)
    }

    pub fn remove_forward(&self, serial: Option<&str>, local: &str) -> Result<()> {
        let mut c = self.connect()?;
        c.request(&host_service(serial, &format!("killforward:{local}")))
    }

    /// `adb reverse REMOTE LOCAL`: the device connects to `remote`, the
    /// server relays to `local` on this machine.
    pub fn reverse(&self, serial: Option<&str>, remote: &str, local: &str) -> Result<()> {
        let mut c = self.transport(serial)?;
        c.request(&format!("reverse:forward:{remote};{local}"))
    }

    pub fn remove_reverse(&self, serial: Option<&str>, remote: &str) -> Result<()> {
        let mut c = self.transport(serial)?;
        c.request(&format!("reverse:killforward:{remote}"))
    }

    /// Restarts adbd on the device in TCP mode. Returns adbd's message.
    pub fn tcpip(&self, serial: Option<&str>, port: u16) -> Result<String> {
        let mut c = self.transport(serial)?;
        c.request(&format!("tcpip:{port}"))?;
        Ok(String::from_utf8_lossy(&c.read_to_end()?).trim().to_owned())
    }

    pub fn disconnect_device(&self, address: &str) -> Result<String> {
        self.host_query(&format!("host:disconnect:{address}"))
    }
}

fn host_service(serial: Option<&str>, command: &str) -> String {
    match serial {
        Some(s) => format!("host-serial:{s}:{command}"),
        None => format!("host:{command}"),
    }
}

fn read_allocated_port(c: &mut Connection, spec: &str) -> Result<Option<u16>> {
    if spec != "tcp:0" {
        return Ok(None);
    }
    let s = c.read_string()?;
    s.trim()
        .parse()
        .map(Some)
        .map_err(|_| AdbError::Protocol(format!("bad port reply {s:?}")))
}

fn sync_packet(s: &mut impl Write, id: &[u8; 4], arg: u32) -> io::Result<()> {
    let mut buf = [0u8; 8];
    buf[..4].copy_from_slice(id);
    buf[4..].copy_from_slice(&arg.to_le_bytes());
    s.write_all(&buf)
}

fn read_sync_status(s: &mut impl Read, service: &str) -> Result<()> {
    let mut head = [0u8; 8];
    s.read_exact(&mut head)?;
    let len = u32::from_le_bytes(head[4..].try_into().unwrap()) as usize;
    match &head[..4] {
        b"OKAY" => Ok(()),
        b"FAIL" => {
            let mut msg = vec![0u8; len.min(64 * 1024)];
            s.read_exact(&mut msg)?;
            Err(AdbError::Refused {
                service: service.to_owned(),
                message: String::from_utf8_lossy(&msg).into_owned(),
                server_version: None,
            })
        }
        other => Err(AdbError::Protocol(format!(
            "unexpected sync reply {:?}",
            String::from_utf8_lossy(other)
        ))),
    }
}

const SHELL_STDOUT: u8 = 1;
const SHELL_STDERR: u8 = 2;
const SHELL_EXIT: u8 = 3;
const SHELL_CLOSE_STDIN: u8 = 4;

fn read_shell_v2(s: &mut TcpStream) -> Result<ShellOutput> {
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    // Commands that read stdin would otherwise wait forever.
    let status = read_shell_v2_to(s, &mut stdout, &mut stderr);
    Ok(ShellOutput {
        stdout,
        stderr,
        exit_code: status.code,
    })
}

fn read_shell_v2_to(
    s: &mut TcpStream,
    stdout: &mut impl Write,
    stderr: &mut impl Write,
) -> ShellStatus {
    let _ = s.write_all(&[SHELL_CLOSE_STDIN, 0, 0, 0, 0]);
    loop {
        let mut head = [0u8; 5];
        if s.read_exact(&mut head).is_err() {
            return ShellStatus { code: None };
        }
        let len = u32::from_le_bytes(head[1..].try_into().unwrap()) as usize;
        let mut data = vec![0u8; len];
        if s.read_exact(&mut data).is_err() {
            return ShellStatus { code: None };
        }
        let written = match head[0] {
            SHELL_STDOUT => stdout.write_all(&data),
            SHELL_STDERR => stderr.write_all(&data),
            SHELL_EXIT => {
                return ShellStatus {
                    code: data.first().copied(),
                }
            }
            _ => Ok(()),
        };
        if written.is_err() {
            return ShellStatus { code: None };
        }
    }
}

fn copy_raw(s: &mut TcpStream, stdout: &mut impl Write) -> ShellStatus {
    let mut buf = [0u8; 8192];
    loop {
        match s.read(&mut buf) {
            Ok(0) | Err(_) => return ShellStatus { code: None },
            Ok(n) => {
                if stdout.write_all(&buf[..n]).is_err() {
                    return ShellStatus { code: None };
                }
            }
        }
    }
}

/// Parses `adb devices -l` and `host:devices-l`. Same rules as the video
/// foundation: the second token is the state, `_` in the model becomes a space.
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
pub fn interpret_connect(text: &str) -> std::result::Result<(), String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kill_requests_are_recognised() {
        assert!(is_kill_request("host:kill"));
        assert!(is_kill_request("host-serial:abc:kill"));
        assert!(!is_kill_request("host:killforward-all"));
        assert!(!is_kill_request("host-serial:abc:killforward:tcp:1"));
        assert!(!is_kill_request("shell:kill"));
    }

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
}
