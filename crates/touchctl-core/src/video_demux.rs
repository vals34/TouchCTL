//! scrcpy 5.0.1 video socket demuxer.
//!
//! After the optional forward-mode dummy byte and the 64-byte device name,
//! the socket carries a 4-byte codec id, then 12-byte headers. The top bit
//! marks a session packet (width, height, client-resize flag). Otherwise the
//! header is a media packet: config and key flags, a 61-bit PTS, and a size.

use anyhow::{bail, Result};

pub const CODEC_H264: u32 = 0x6832_3634;
pub const DEVICE_NAME_LEN: usize = 64;
const MAX_PACKET: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoMsg {
    DeviceName(String),
    Codec(u32),
    Session {
        width: u32,
        height: u32,
        client_resize: bool,
    },
    Packet {
        pts_us: u64,
        config: bool,
        key_frame: bool,
        data: Vec<u8>,
    },
}

#[derive(Debug, Clone, Copy)]
enum Phase {
    Dummy,
    Name,
    Codec,
    Header,
    Payload {
        pts_us: u64,
        config: bool,
        key_frame: bool,
        size: usize,
    },
}

pub struct VideoDemuxer {
    buf: Vec<u8>,
    pos: usize,
    phase: Phase,
}

impl VideoDemuxer {
    pub fn new(dummy_byte: bool) -> Self {
        Self {
            buf: Vec::new(),
            pos: 0,
            phase: if dummy_byte {
                Phase::Dummy
            } else {
                Phase::Name
            },
        }
    }

    pub fn push(&mut self, data: &[u8]) -> Result<Vec<VideoMsg>> {
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        loop {
            if let Some(msg) = self.poll()? {
                out.push(msg);
            } else {
                break;
            }
        }
        if self.pos > 64 * 1024 {
            self.buf.drain(..self.pos);
            self.pos = 0;
        }
        Ok(out)
    }

    fn rest(&self) -> &[u8] {
        &self.buf[self.pos..]
    }

    fn poll(&mut self) -> Result<Option<VideoMsg>> {
        loop {
            match self.phase {
                Phase::Dummy => {
                    if self.rest().is_empty() {
                        return Ok(None);
                    }
                    self.pos += 1;
                    self.phase = Phase::Name;
                }
                Phase::Name => {
                    if self.rest().len() < DEVICE_NAME_LEN {
                        return Ok(None);
                    }
                    let mut raw = [0u8; DEVICE_NAME_LEN];
                    raw.copy_from_slice(&self.rest()[..DEVICE_NAME_LEN]);
                    self.pos += DEVICE_NAME_LEN;
                    self.phase = Phase::Codec;
                    let end = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
                    let name = String::from_utf8_lossy(&raw[..end]).trim().to_string();
                    return Ok(Some(VideoMsg::DeviceName(name)));
                }
                Phase::Codec => {
                    if self.rest().len() < 4 {
                        return Ok(None);
                    }
                    let mut id_bytes = [0u8; 4];
                    id_bytes.copy_from_slice(&self.rest()[..4]);
                    self.pos += 4;
                    self.phase = Phase::Header;
                    return Ok(Some(VideoMsg::Codec(u32::from_be_bytes(id_bytes))));
                }
                Phase::Header => {
                    if self.rest().len() < 12 {
                        return Ok(None);
                    }
                    let mut header = [0u8; 12];
                    header.copy_from_slice(&self.rest()[..12]);
                    self.pos += 12;
                    if header[0] & 0x80 != 0 {
                        let flags =
                            u32::from_be_bytes([header[0], header[1], header[2], header[3]]);
                        let width =
                            u32::from_be_bytes([header[4], header[5], header[6], header[7]]);
                        let height =
                            u32::from_be_bytes([header[8], header[9], header[10], header[11]]);
                        self.phase = Phase::Header;
                        return Ok(Some(VideoMsg::Session {
                            width,
                            height,
                            client_resize: flags & 1 != 0,
                        }));
                    }
                    let pts_flags = u64::from_be_bytes(header[0..8].try_into().unwrap());
                    let size = u32::from_be_bytes(header[8..12].try_into().unwrap()) as usize;
                    if size > MAX_PACKET {
                        bail!("video packet is {size} bytes, over the {MAX_PACKET} byte cap");
                    }
                    self.phase = Phase::Payload {
                        pts_us: pts_flags & ((1 << 61) - 1),
                        config: pts_flags & (1 << 62) != 0,
                        key_frame: pts_flags & (1 << 61) != 0,
                        size,
                    };
                }
                Phase::Payload {
                    pts_us,
                    config,
                    key_frame,
                    size,
                } => {
                    if self.rest().len() < size {
                        return Ok(None);
                    }
                    let data = self.rest()[..size].to_vec();
                    self.pos += size;
                    self.phase = Phase::Header;
                    return Ok(Some(VideoMsg::Packet {
                        pts_us,
                        config,
                        key_frame,
                        data,
                    }));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(dummy: bool) -> Vec<u8> {
        let mut buf = Vec::new();
        if dummy {
            buf.push(0);
        }
        let mut name = [0u8; 64];
        name[..5].copy_from_slice(b"Phone");
        buf.extend_from_slice(&name);
        buf.extend_from_slice(&CODEC_H264.to_be_bytes());
        // Session 1920x1080, client-resize bit set.
        buf.extend_from_slice(&0x8000_0001u32.to_be_bytes());
        buf.extend_from_slice(&1920u32.to_be_bytes());
        buf.extend_from_slice(&1080u32.to_be_bytes());
        // Config packet, 4 bytes, PTS ignored.
        buf.extend_from_slice(&(1u64 << 62).to_be_bytes());
        buf.extend_from_slice(&4u32.to_be_bytes());
        buf.extend_from_slice(&[1, 2, 3, 4]);
        // Key frame at pts 12345, 2 bytes.
        let pts = 12_345u64 | (1 << 61);
        buf.extend_from_slice(&pts.to_be_bytes());
        buf.extend_from_slice(&2u32.to_be_bytes());
        buf.extend_from_slice(&[0xaa, 0xbb]);
        // Second session, portrait, no client-resize.
        buf.extend_from_slice(&0x8000_0000u32.to_be_bytes());
        buf.extend_from_slice(&1080u32.to_be_bytes());
        buf.extend_from_slice(&1920u32.to_be_bytes());
        buf
    }

    fn assert_script(msgs: &[VideoMsg]) {
        assert_eq!(msgs[0], VideoMsg::DeviceName("Phone".into()));
        assert_eq!(msgs[1], VideoMsg::Codec(CODEC_H264));
        assert_eq!(
            msgs[2],
            VideoMsg::Session {
                width: 1920,
                height: 1080,
                client_resize: true,
            }
        );
        match &msgs[3] {
            VideoMsg::Packet {
                config,
                key_frame,
                data,
                ..
            } => {
                assert!(config);
                assert!(!key_frame);
                assert_eq!(data, &[1, 2, 3, 4]);
            }
            other => panic!("expected config packet, got {other:?}"),
        }
        match &msgs[4] {
            VideoMsg::Packet {
                pts_us,
                config,
                key_frame,
                data,
            } => {
                assert_eq!(*pts_us, 12_345);
                assert!(!*config);
                assert!(*key_frame);
                assert_eq!(data, &[0xaa, 0xbb]);
            }
            other => panic!("expected key frame, got {other:?}"),
        }
        assert_eq!(
            msgs[5],
            VideoMsg::Session {
                width: 1080,
                height: 1920,
                client_resize: false,
            }
        );
    }

    #[test]
    fn one_chunk_and_byte_at_a_time() {
        let raw = sample(false);
        let mut demux = VideoDemuxer::new(false);
        let msgs = demux.push(&raw).unwrap();
        assert_script(&msgs);

        let mut demux = VideoDemuxer::new(true);
        let mut msgs = Vec::new();
        for byte in sample(true) {
            msgs.extend(demux.push(&[byte]).unwrap());
        }
        assert_script(&msgs);
    }

    #[test]
    fn rejects_a_huge_packet() {
        let mut raw = vec![0u8; DEVICE_NAME_LEN];
        raw.extend_from_slice(&CODEC_H264.to_be_bytes());
        let mut header = vec![0u8; 12];
        header[8..12].copy_from_slice(&((MAX_PACKET as u32) + 1).to_be_bytes());
        raw.extend_from_slice(&header);
        let err = VideoDemuxer::new(false).push(&raw).unwrap_err();
        assert!(err.to_string().contains("cap"));
    }
}
