//! Device → client messages on the scrcpy control socket (5.0.1).

use anyhow::{bail, Result};

const MAX_TEXT: usize = (1 << 18) - 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceMessage {
    Clipboard(String),
    AckClipboard { sequence: u64 },
    UhidOutput { id: u16, data: Vec<u8> },
}

#[derive(Debug, Default)]
pub struct DeviceMessageReader {
    buf: Vec<u8>,
}

impl DeviceMessageReader {
    pub fn new() -> Self {
        Self::default()
    }

    /// `Ok` with whatever complete messages are now available.
    /// An unknown type is fatal: the stream can no longer be framed.
    pub fn push(&mut self, data: &[u8]) -> Result<Vec<DeviceMessage>> {
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        loop {
            match take_one(&self.buf)? {
                None => break,
                Some((msg, used)) => {
                    self.buf.drain(..used);
                    out.push(msg);
                }
            }
        }
        Ok(out)
    }
}

fn take_one(buf: &[u8]) -> Result<Option<(DeviceMessage, usize)>> {
    if buf.is_empty() {
        return Ok(None);
    }
    match buf[0] {
        0 => {
            if buf.len() < 5 {
                return Ok(None);
            }
            let len = u32::from_be_bytes(buf[1..5].try_into().unwrap()) as usize;
            if len > MAX_TEXT {
                bail!("clipboard message is {len} bytes");
            }
            if buf.len() < 5 + len {
                return Ok(None);
            }
            let text = String::from_utf8_lossy(&buf[5..5 + len]).into_owned();
            Ok(Some((DeviceMessage::Clipboard(text), 5 + len)))
        }
        1 => {
            if buf.len() < 9 {
                return Ok(None);
            }
            let sequence = u64::from_be_bytes(buf[1..9].try_into().unwrap());
            Ok(Some((DeviceMessage::AckClipboard { sequence }, 9)))
        }
        2 => {
            if buf.len() < 5 {
                return Ok(None);
            }
            let id = u16::from_be_bytes(buf[1..3].try_into().unwrap());
            let size = u16::from_be_bytes(buf[3..5].try_into().unwrap()) as usize;
            if buf.len() < 5 + size {
                return Ok(None);
            }
            let data = buf[5..5 + size].to_vec();
            Ok(Some((DeviceMessage::UhidOutput { id, data }, 5 + size)))
        }
        other => bail!("unknown device message type {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_ack_and_split_buffers() {
        let mut reader = DeviceMessageReader::new();
        assert!(reader.push(&[0, 0, 0]).unwrap().is_empty());
        let msgs = reader.push(&[0, 2, b'h', b'i']).unwrap();
        assert_eq!(msgs, vec![DeviceMessage::Clipboard("hi".into())]);

        let mut raw = vec![1, 0, 0, 0, 0, 0, 0, 0, 5];
        raw.extend_from_slice(&[2, 0x00, 42, 0x00, 2, 0xaa, 0xbb]);
        let msgs = reader.push(&raw).unwrap();
        assert_eq!(
            msgs,
            vec![
                DeviceMessage::AckClipboard { sequence: 5 },
                DeviceMessage::UhidOutput {
                    id: 42,
                    data: vec![0xaa, 0xbb],
                },
            ]
        );
    }

    #[test]
    fn unknown_type_is_fatal() {
        let mut reader = DeviceMessageReader::new();
        assert!(reader.push(&[9]).is_err());
    }
}
