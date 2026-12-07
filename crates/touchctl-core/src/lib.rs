//! TouchCTL core: adb, the official scrcpy 5.0.1 video/control protocol,
//! H.264 decoding, and input geometry. No window and no OpenGL here.

#![forbid(unsafe_code)]

pub mod adb;
pub mod binding;
pub mod control;
pub mod device_msg;
pub mod geom;
pub mod h264;
pub mod input;
pub mod keymap;
pub mod server;
pub mod session;
pub mod video_demux;

pub use adb::{
    interpret_connect, parse_device_list, parse_route_src_ipv4, Adb, Device, DeviceState, Transport,
};
pub use binding::{parse_qt_binding, Binding, HostKey, MouseButton};
pub use geom::{schedule_tap, FrameGeometry, TouchPhase, WindowFocus, MIN_TAP_GAP};
pub use h264::VideoFrame;
pub use input::{DueAction, InputEngine};
pub use keymap::KeyMap;
pub use server::{shell_command, ServerParams, SCRCPY_SERVER_VERSION};
pub use session::{LaunchRequest, Session, SessionEvent};
