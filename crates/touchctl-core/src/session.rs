//! Push the official server, open the video and control sockets, decode.

use crate::adb::{Adb, ShellSession, ShellStatus};
use crate::device_msg::{DeviceMessage, DeviceMessageReader};
use crate::h264::{normalize_config, normalize_frame, EncodedUnit, H264Decoder, VideoFrame};
use crate::server::{shell_command, socket_name, ServerParams, REMOTE_JAR};
use crate::video_demux::{VideoDemuxer, VideoMsg, CODEC_H264};
use anyhow::{anyhow, bail, Context, Result};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub enum SessionEvent {
    Log(String),
    Connected { device_name: String },
    FrameSize { width: u32, height: u32 },
    Clipboard(String),
    Failed(String),
    Stopped,
}

pub struct LaunchRequest {
    pub serial: String,
    pub max_size: u32,
    pub bit_rate: u32,
    pub max_fps: u32,
    pub stay_awake: bool,
    pub server_version: String,
    /// Official scrcpy-server 5.0.1 bytes, the copy embedded in this crate.
    pub server_jar: Vec<u8>,
    pub wake: Arc<dyn Fn() + Send + Sync>,
}

struct Shared {
    stop: AtomicBool,
    adb: Adb,
    serial: String,
    scid: u32,
    port: AtomicU16,
    reverse: AtomicBool,
    child: Mutex<Option<ShellSession>>,
    sockets: Mutex<Vec<TcpStream>>,
    readers: Mutex<Vec<JoinHandle<()>>>,
    control: Mutex<Option<std::net::TcpStream>>,
    logs: Mutex<VecDeque<String>>,
    wake: Arc<dyn Fn() + Send + Sync>,
    record: Mutex<Option<BufWriter<File>>>,
    /// Last codec config in Annex-B, so a recording opened mid-stream still starts on a keyframe.
    config_annex: Mutex<Vec<u8>>,
}

struct FrameSlot {
    inner: Mutex<Option<VideoFrame>>,
}

impl FrameSlot {
    fn publish(&self, frame: VideoFrame) {
        *self.inner.lock().expect("frame slot") = Some(frame);
    }

    fn take(&self) -> Option<VideoFrame> {
        self.inner.lock().expect("frame slot").take()
    }

    fn clone_latest(&self) -> Option<VideoFrame> {
        self.inner.lock().expect("frame slot").clone()
    }
}

struct Cleanup {
    shared: Arc<Shared>,
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        stop_attempt(&self.shared);
        let port = self.shared.port.load(Ordering::SeqCst);
        if port == 0 {
            return;
        }
        let remote = socket_name(self.shared.scid);
        if self.shared.reverse.load(Ordering::SeqCst) {
            let _ = self.shared.adb.reverse_remove(&self.shared.serial, &remote);
        } else {
            let _ = self.shared.adb.forward_remove(&self.shared.serial, port);
        }
    }
}

pub struct Session {
    shared: Arc<Shared>,
    frames: Arc<FrameSlot>,
    events: Receiver<SessionEvent>,
    worker: Option<JoinHandle<()>>,
    stopped: AtomicBool,
}

impl Session {
    pub fn spawn(adb: Adb, request: LaunchRequest) -> Result<Self> {
        let (tx, rx) = sync_channel(256);
        let scid = new_scid();
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            adb,
            serial: request.serial.clone(),
            scid,
            port: AtomicU16::new(0),
            reverse: AtomicBool::new(false),
            child: Mutex::new(None),
            sockets: Mutex::new(Vec::new()),
            readers: Mutex::new(Vec::new()),
            control: Mutex::new(None),
            logs: Mutex::new(VecDeque::new()),
            wake: Arc::clone(&request.wake),
            record: Mutex::new(None),
            config_annex: Mutex::new(Vec::new()),
        });
        let frames = Arc::new(FrameSlot {
            inner: Mutex::new(None),
        });
        let shared_thread = Arc::clone(&shared);
        let frames_thread = Arc::clone(&frames);
        let worker = std::thread::Builder::new()
            .name("touchctl-session".into())
            .spawn(move || {
                let _cleanup = Cleanup {
                    shared: Arc::clone(&shared_thread),
                };
                let result = drive(&shared_thread, request, &tx, &frames_thread);
                match result {
                    Ok(()) => emit(&tx, SessionEvent::Stopped),
                    Err(err) => {
                        let tail = log_tail(&shared_thread);
                        let msg = if tail.is_empty() {
                            format!("{err:#}")
                        } else {
                            format!("{err:#}\n{tail}")
                        };
                        eprintln!("touchctl: {msg}");
                        emit(&tx, SessionEvent::Failed(msg));
                    }
                }
                (shared_thread.wake)();
            })
            .context("starting the session thread")?;
        Ok(Self {
            shared,
            frames,
            events: rx,
            worker: Some(worker),
            stopped: AtomicBool::new(false),
        })
    }

    pub fn poll(&self) -> Vec<SessionEvent> {
        let mut out = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            out.push(event);
        }
        out
    }

    pub fn take_frame(&self) -> Option<VideoFrame> {
        self.frames.take()
    }

    /// Copy of the latest decoded frame, for a screenshot. The painter still takes ownership.
    pub fn clone_frame(&self) -> Option<VideoFrame> {
        self.frames.clone_latest()
    }

    /// Append Annex-B H.264 to `path`, or stop when `path` is `None`.
    /// The file is not an MP4: nothing here muxes a container.
    pub fn set_recording(&self, path: Option<&Path>) -> Result<()> {
        let cfg = if path.is_some() {
            self.shared.config_annex.lock().expect("config").clone()
        } else {
            Vec::new()
        };
        let mut slot = self.shared.record.lock().expect("record");
        match path {
            None => {
                if let Some(file) = slot.as_mut() {
                    let _ = file.flush();
                }
                *slot = None;
                Ok(())
            }
            Some(path) => {
                let mut file = BufWriter::new(File::create(path)?);
                if !cfg.is_empty() {
                    file.write_all(&cfg)?;
                }
                *slot = Some(file);
                Ok(())
            }
        }
    }

    pub fn send_control(&self, bytes: &[u8]) -> Result<()> {
        let mut guard = self.shared.control.lock().expect("control");
        let sock = guard
            .as_mut()
            .ok_or_else(|| anyhow!("control socket is not open"))?;
        sock.write_all(bytes)?;
        sock.flush()?;
        Ok(())
    }

    pub fn shutdown(&mut self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        self.shared.stop.store(true, Ordering::SeqCst);
        stop_attempt(&self.shared);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn drive(
    shared: &Arc<Shared>,
    request: LaunchRequest,
    tx: &SyncSender<SessionEvent>,
    frames: &FrameSlot,
) -> Result<()> {
    if request.server_jar.is_empty() {
        bail!("scrcpy-server file is empty");
    }
    shared
        .adb
        .push_bytes(&request.serial, &request.server_jar, REMOTE_JAR)?;
    let (video, control) = connect_tunnels(shared, &request, tx)?;
    let control_read = control.try_clone().context("cloning the control socket")?;
    {
        let mut slot = shared.control.lock().expect("control");
        *slot = Some(control);
    }
    spawn_control_reader(shared, tx, control_read);
    pump_video(shared, tx, frames, video)
}

fn connect_tunnels(
    shared: &Arc<Shared>,
    request: &LaunchRequest,
    tx: &SyncSender<SessionEvent>,
) -> Result<(TcpStream, TcpStream)> {
    let listener = TcpListener::bind("127.0.0.1:0").context("binding the local tunnel")?;
    let port = listener.local_addr()?.port();
    let remote = socket_name(shared.scid);
    let mut reverse_error = None;
    if shared.adb.reverse(&request.serial, &remote, port).is_ok() {
        shared.port.store(port, Ordering::SeqCst);
        shared.reverse.store(true, Ordering::SeqCst);
        match start_server(shared, request, tx, false).and_then(|_| accept_pair(shared, listener)) {
            Ok(pair) => return Ok(pair),
            Err(err) => {
                stop_attempt(shared);
                let _ = shared.adb.reverse_remove(&request.serial, &remote);
                shared.reverse.store(false, Ordering::SeqCst);
                reverse_error = Some(err);
            }
        }
    } else {
        drop(listener);
    }
    // `adb forward` binds the port itself. The reverse listener is already gone.
    let probe = TcpListener::bind("127.0.0.1:0").context("choosing a forward port")?;
    let port = probe.local_addr()?.port();
    drop(probe);
    shared
        .adb
        .forward(&request.serial, port, &remote)
        .context("adb forward")?;
    shared.port.store(port, Ordering::SeqCst);
    shared.reverse.store(false, Ordering::SeqCst);
    match start_server(shared, request, tx, true).and_then(|_| connect_pair(shared, port)) {
        Ok(pair) => Ok(pair),
        Err(err) => {
            if let Some(first) = reverse_error {
                Err(anyhow!("{first:#}\nforward fallback: {err:#}"))
            } else {
                Err(err)
            }
        }
    }
}

fn start_server(
    shared: &Arc<Shared>,
    request: &LaunchRequest,
    tx: &SyncSender<SessionEvent>,
    tunnel_forward: bool,
) -> Result<()> {
    let command = shell_command(&ServerParams {
        version: request.server_version.clone(),
        scid: shared.scid,
        max_size: request.max_size,
        bit_rate: request.bit_rate,
        max_fps: request.max_fps,
        stay_awake: request.stay_awake,
        tunnel_forward,
    });
    let mut child = shared.adb.shell(&request.serial, &command)?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    *shared.child.lock().expect("child") = Some(child);
    if let Some(stdout) = stdout {
        spawn_log_reader(shared, tx, stdout);
    }
    if let Some(stderr) = stderr {
        spawn_log_reader(shared, tx, stderr);
    }
    Ok(())
}

fn accept_pair(shared: &Shared, listener: TcpListener) -> Result<(TcpStream, TcpStream)> {
    // Both sockets are accepted before any read: the device sends the name
    // only after video and control are both connected.
    let video = accept_one(shared, &listener)?;
    let control = accept_one(shared, &listener)?;
    drop(listener);
    remember(shared, &video)?;
    remember(shared, &control)?;
    Ok((video, control))
}

fn connect_pair(shared: &Shared, port: u16) -> Result<(TcpStream, TcpStream)> {
    let mut video = connect_one(shared, port)?;
    // The dummy byte is written when the video socket is accepted, before
    // the device accepts the control socket. Read it so the device can proceed.
    let mut dummy = [0u8; 1];
    video.set_read_timeout(Some(Duration::from_secs(5))).ok();
    video
        .read_exact(&mut dummy)
        .context("reading the forward-mode dummy byte")?;
    video.set_read_timeout(None).ok();
    let control = connect_one(shared, port)?;
    remember(shared, &video)?;
    remember(shared, &control)?;
    Ok((video, control))
}

fn accept_one(shared: &Shared, listener: &TcpListener) -> Result<TcpStream> {
    listener.set_nonblocking(true)?;
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        if shared.stop.load(Ordering::SeqCst) {
            bail!("stopped");
        }
        match listener.accept() {
            Ok((sock, _)) => {
                sock.set_nonblocking(false)?;
                sock.set_nodelay(true)?;
                return Ok(sock);
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    bail!("timed out waiting for the device (reverse tunnel)");
                }
                if let Some(status) = child_status(shared)? {
                    bail!("scrcpy server exited ({status})");
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            Err(err) => return Err(err.into()),
        }
    }
}

fn connect_one(shared: &Shared, port: u16) -> Result<TcpStream> {
    let deadline = Instant::now() + Duration::from_secs(12);
    let mut last = None;
    while Instant::now() < deadline {
        if shared.stop.load(Ordering::SeqCst) {
            bail!("stopped");
        }
        if let Some(status) = child_status(shared)? {
            bail!("scrcpy server exited ({status})");
        }
        match TcpStream::connect(("127.0.0.1", port)) {
            Ok(sock) => {
                sock.set_nodelay(true)?;
                return Ok(sock);
            }
            Err(err) => {
                last = Some(err);
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
    Err(anyhow!("timed out connecting to adb forward: {last:?}"))
}

fn remember(shared: &Shared, sock: &TcpStream) -> Result<()> {
    let killer = sock.try_clone().context("cloning a socket")?;
    shared.sockets.lock().expect("sockets").push(killer);
    Ok(())
}

fn pump_video(
    shared: &Shared,
    tx: &SyncSender<SessionEvent>,
    frames: &FrameSlot,
    mut video: TcpStream,
) -> Result<()> {
    video.set_read_timeout(Some(Duration::from_secs(15))).ok();
    let mut demux = VideoDemuxer::new(false);
    let mut decoder = H264Decoder::new()?;
    let mut tmp = [0u8; 32 * 1024];
    let mut armed = true;
    let mut failures = 0u32;
    let mut size = (0u32, 0u32);
    let mut nal_len = None;
    loop {
        if shared.stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        let n = match video.read(&mut tmp) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err)
                if armed
                    && (err.kind() == std::io::ErrorKind::TimedOut
                        || err.kind() == std::io::ErrorKind::WouldBlock) =>
            {
                bail!("timed out waiting for the first video packet");
            }
            Err(err) if shared.stop.load(Ordering::SeqCst) => {
                let _ = err;
                return Ok(());
            }
            Err(err) => return Err(err.into()),
        };
        for msg in demux.push(&tmp[..n])? {
            match msg {
                VideoMsg::DeviceName(device_name) => {
                    emit(tx, SessionEvent::Connected { device_name });
                    (shared.wake)();
                }
                VideoMsg::Codec(id) => {
                    if id != CODEC_H264 {
                        bail!(
                            "video codec is {id:#x}; this build only decodes H.264. The server was started with video_codec=h264"
                        );
                    }
                }
                VideoMsg::Session { width, height, .. } => {
                    decoder.reset()?;
                    size = (width, height);
                    emit(tx, SessionEvent::FrameSize { width, height });
                    (shared.wake)();
                    if armed {
                        video.set_read_timeout(None).ok();
                        armed = false;
                    }
                }
                VideoMsg::Packet {
                    pts_us,
                    config,
                    key_frame,
                    data,
                } => {
                    record_packet(shared, config, key_frame, &data, &mut nal_len);
                    match decoder.push(EncodedUnit {
                        data: &data,
                        config,
                        key_frame,
                        pts_us,
                    }) {
                        Ok(Some(frame)) => {
                            failures = 0;
                            if (frame.width, frame.height) != size {
                                size = (frame.width, frame.height);
                                emit(
                                    tx,
                                    SessionEvent::FrameSize {
                                        width: frame.width,
                                        height: frame.height,
                                    },
                                );
                            }
                            frames.publish(frame);
                            (shared.wake)();
                            if armed {
                                video.set_read_timeout(None).ok();
                                armed = false;
                            }
                        }
                        Ok(None) => {}
                        Err(err) => {
                            failures += 1;
                            emit(tx, SessionEvent::Log(format!("decode: {err:#}")));
                            if failures > 30 {
                                return Err(err);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn record_packet(
    shared: &Shared,
    config: bool,
    key_frame: bool,
    data: &[u8],
    nal_len: &mut Option<usize>,
) {
    let annex = if config {
        let Ok((annex, nal)) = normalize_config(data) else {
            return;
        };
        if let Some(nal) = nal {
            *nal_len = Some(nal);
        }
        *shared.config_annex.lock().expect("config") = annex.clone();
        annex
    } else {
        let Ok(annex) = normalize_frame(data, *nal_len) else {
            return;
        };
        if key_frame && !annex_has_sps(&annex) {
            let cfg = shared.config_annex.lock().expect("config").clone();
            if cfg.is_empty() {
                annex
            } else {
                let mut both = cfg;
                both.extend_from_slice(&annex);
                both
            }
        } else {
            annex
        }
    };
    if annex.is_empty() {
        return;
    }
    if let Some(file) = shared.record.lock().expect("record").as_mut() {
        let _ = file.write_all(&annex);
    }
}

fn annex_has_sps(annex: &[u8]) -> bool {
    annex
        .windows(4)
        .any(|word| word[0..3] == [0, 0, 1] && word[3] & 0x1f == 7)
}

fn spawn_control_reader(shared: &Arc<Shared>, tx: &SyncSender<SessionEvent>, read: TcpStream) {
    let thread_shared = Arc::clone(shared);
    let tx = tx.clone();
    let handle = std::thread::Builder::new()
        .name("touchctl-control".into())
        .spawn(move || {
            let mut reader = DeviceMessageReader::new();
            let mut buf = [0u8; 4096];
            let mut read = read;
            loop {
                if thread_shared.stop.load(Ordering::SeqCst) {
                    break;
                }
                match read.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => match reader.push(&buf[..n]) {
                        Ok(messages) => {
                            for message in messages {
                                if let DeviceMessage::Clipboard(text) = message {
                                    emit(&tx, SessionEvent::Clipboard(text));
                                    (thread_shared.wake)();
                                }
                            }
                        }
                        Err(err) => {
                            emit(&tx, SessionEvent::Log(format!("control: {err:#}")));
                            break;
                        }
                    },
                }
            }
        })
        .ok();
    if let Some(handle) = handle {
        shared.readers.lock().expect("readers").push(handle);
    }
}

fn spawn_log_reader<R>(shared: &Arc<Shared>, tx: &SyncSender<SessionEvent>, reader: R)
where
    R: Read + Send + 'static,
{
    let thread_shared = Arc::clone(shared);
    let tx = tx.clone();
    let handle = std::thread::spawn(move || {
        for line in BufReader::new(reader).lines() {
            let Ok(line) = line else { break };
            if line.is_empty() {
                continue;
            }
            {
                let mut logs = thread_shared.logs.lock().expect("logs");
                logs.push_back(line.clone());
                while logs.len() > 40 {
                    logs.pop_front();
                }
            }
            let _ = tx.try_send(SessionEvent::Log(line));
            (thread_shared.wake)();
        }
    });
    shared.readers.lock().expect("readers").push(handle);
}

fn stop_attempt(shared: &Shared) {
    {
        let sockets: Vec<_> = shared.sockets.lock().expect("sockets").drain(..).collect();
        for sock in sockets {
            let _ = sock.shutdown(Shutdown::Both);
        }
    }
    if let Some(control) = shared.control.lock().expect("control").take() {
        let _ = control.shutdown(Shutdown::Both);
    }
    if let Some(mut child) = shared.child.lock().expect("child").take() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let readers: Vec<_> = shared.readers.lock().expect("readers").drain(..).collect();
    for reader in readers {
        let _ = reader.join();
    }
}

fn child_status(shared: &Shared) -> Result<Option<ShellStatus>> {
    let mut child = shared.child.lock().expect("child");
    match child.as_mut() {
        Some(child) => Ok(child.try_wait()?),
        None => Ok(None),
    }
}

fn log_tail(shared: &Shared) -> String {
    shared
        .logs
        .lock()
        .expect("logs")
        .iter()
        .cloned()
        .collect::<Vec<_>>()
        .join("\n")
}

fn emit(tx: &SyncSender<SessionEvent>, event: SessionEvent) {
    match &event {
        SessionEvent::Log(_) => {
            if let Err(TrySendError::Disconnected(_)) = tx.try_send(event) {
                // The window is gone.
            }
        }
        _ => {
            let _ = tx.send(event);
        }
    }
}

fn new_scid() -> u32 {
    let tick = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u32)
        .unwrap_or(1);
    let mixed = tick.wrapping_mul(0x9E37_79B1) ^ std::process::id().wrapping_mul(0x85EB_CA6B);
    let scid = mixed & 0x7fff_ffff;
    if scid == 0 {
        1
    } else {
        scid
    }
}
