//! H.264 access units to I420, via OpenH264 compiled into this crate.
//!
//! Android's encoder emits either Annex-B or AVCC (length-prefixed NALs plus
//! an avcC config). OpenH264 wants Annex-B. No FFmpeg.

use anyhow::{bail, Result};
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;

#[derive(Debug, Clone)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub pts_us: u64,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
    pub y_stride: u32,
    pub u_stride: u32,
    pub v_stride: u32,
}

pub struct EncodedUnit<'a> {
    pub data: &'a [u8],
    pub config: bool,
    pub key_frame: bool,
    pub pts_us: u64,
}

pub struct H264Decoder {
    dec: Decoder,
    nal_length_size: Option<usize>,
    pending_config: Vec<u8>,
}

impl H264Decoder {
    pub fn new() -> Result<Self> {
        Ok(Self {
            dec: Decoder::new().map_err(|err| anyhow::anyhow!("openh264 decoder: {err}"))?,
            nal_length_size: None,
            pending_config: Vec::new(),
        })
    }

    /// Drop the reference picture. The AVCC length size stays: rotation does
    /// not change the bitstream packaging.
    pub fn reset(&mut self) -> Result<()> {
        self.dec = Decoder::new().map_err(|err| anyhow::anyhow!("openh264 decoder: {err}"))?;
        self.pending_config.clear();
        Ok(())
    }

    pub fn push(&mut self, unit: EncodedUnit<'_>) -> Result<Option<VideoFrame>> {
        if unit.config {
            let (annex, nal_len) = normalize_config(unit.data)?;
            if let Some(nal_len) = nal_len {
                self.nal_length_size = Some(nal_len);
            }
            let primed = annex.clone();
            self.pending_config = annex;
            let _ = self.decode_annex(&primed, unit.pts_us);
            return Ok(None);
        }
        let annex = normalize_frame(unit.data, self.nal_length_size)?;
        let bytes = if unit.key_frame && !self.pending_config.is_empty() && !contains_sps(&annex) {
            concat_annex(&self.pending_config, &annex)
        } else {
            annex
        };
        self.decode_annex(&bytes, unit.pts_us)
    }

    fn decode_annex(&mut self, annex: &[u8], pts_us: u64) -> Result<Option<VideoFrame>> {
        let mut last = None;
        for nal in annex_b_units(annex) {
            if nal.is_empty() {
                continue;
            }
            match self.dec.decode(nal) {
                Ok(Some(yuv)) => last = Some(copy_yuv(&yuv, pts_us)),
                Ok(None) => {}
                Err(err) => {
                    // SPS/PPS alone often produces no picture. A real slice
                    // that fails is reported by the caller after repeated errors.
                    if !is_param_set(nal) {
                        return Err(anyhow::anyhow!("openh264: {err}"));
                    }
                }
            }
        }
        Ok(last)
    }
}

fn copy_yuv(yuv: &impl YUVSource, pts_us: u64) -> VideoFrame {
    let (w, h) = yuv.dimensions();
    let (ys, us, vs) = yuv.strides();
    VideoFrame {
        width: w as u32,
        height: h as u32,
        pts_us,
        y: copy_plane(yuv.y(), ys, h),
        u: copy_plane(yuv.u(), us, h / 2),
        v: copy_plane(yuv.v(), vs, h / 2),
        y_stride: ys as u32,
        u_stride: us as u32,
        v_stride: vs as u32,
    }
}

fn copy_plane(src: &[u8], stride: usize, rows: usize) -> Vec<u8> {
    if stride == 0 || rows == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(stride.saturating_mul(rows));
    for row in 0..rows {
        let start = row.saturating_mul(stride);
        let end = start.saturating_add(stride).min(src.len());
        if start >= src.len() {
            break;
        }
        out.extend_from_slice(&src[start..end]);
        if end - start < stride {
            out.resize(out.len() + (stride - (end - start)), 0);
        }
    }
    out
}

fn concat_annex(config: &[u8], frame: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(config.len() + frame.len());
    out.extend_from_slice(config);
    out.extend_from_slice(frame);
    out
}

pub fn normalize_config(data: &[u8]) -> Result<(Vec<u8>, Option<usize>)> {
    if data.is_empty() {
        bail!("empty codec config");
    }
    if has_start_code(data) {
        return Ok((data.to_vec(), None));
    }
    if data[0] == 1 {
        let cfg = parse_avcc(data)?;
        return Ok((cfg.annex_b, Some(cfg.nal_length_size)));
    }
    if data[0] & 0x1f == 7 {
        let mut annex = vec![0, 0, 0, 1];
        annex.extend_from_slice(data);
        return Ok((annex, None));
    }
    bail!("unrecognised H.264 config ({} bytes)", data.len());
}

pub fn normalize_frame(data: &[u8], nal_length_size: Option<usize>) -> Result<Vec<u8>> {
    if data.is_empty() {
        bail!("empty video packet");
    }
    if has_start_code(data) {
        return Ok(data.to_vec());
    }
    if let Some(size) = nal_length_size {
        return avcc_to_annex_b(data, size);
    }
    if let Ok(annex) = avcc_to_annex_b(data, 4) {
        if !annex.is_empty() {
            return Ok(annex);
        }
    }
    let mut annex = vec![0, 0, 0, 1];
    annex.extend_from_slice(data);
    Ok(annex)
}

struct AvcConfig {
    nal_length_size: usize,
    annex_b: Vec<u8>,
}

fn parse_avcc(data: &[u8]) -> Result<AvcConfig> {
    if data.len() < 7 || data[0] != 1 {
        bail!("not an avcC record");
    }
    let nal_length_size = (data[4] & 0x03) as usize + 1;
    let mut i = 5;
    let num_sps = (data[i] & 0x1f) as usize;
    i += 1;
    let mut annex_b = Vec::new();
    for _ in 0..num_sps {
        i = push_avcc_nal(data, i, &mut annex_b)?;
    }
    if i >= data.len() {
        bail!("avcC truncated before PPS count");
    }
    let num_pps = data[i] as usize;
    i += 1;
    for _ in 0..num_pps {
        i = push_avcc_nal(data, i, &mut annex_b)?;
    }
    if annex_b.is_empty() {
        bail!("avcC has no parameter sets");
    }
    Ok(AvcConfig {
        nal_length_size,
        annex_b,
    })
}

fn push_avcc_nal(data: &[u8], i: usize, out: &mut Vec<u8>) -> Result<usize> {
    if i + 2 > data.len() {
        bail!("avcC truncated length");
    }
    let len = u16::from_be_bytes([data[i], data[i + 1]]) as usize;
    let start = i + 2;
    let end = start + len;
    if end > data.len() {
        bail!("avcC truncated NAL");
    }
    out.extend_from_slice(&[0, 0, 0, 1]);
    out.extend_from_slice(&data[start..end]);
    Ok(end)
}

pub fn avcc_to_annex_b(data: &[u8], nal_length_size: usize) -> Result<Vec<u8>> {
    if !(1..=4).contains(&nal_length_size) {
        bail!("unsupported NAL length size {nal_length_size}");
    }
    let mut i = 0;
    let mut out = Vec::with_capacity(data.len() + 16);
    while i < data.len() {
        if i + nal_length_size > data.len() {
            bail!("truncated AVCC length");
        }
        let mut len = 0usize;
        for byte in &data[i..i + nal_length_size] {
            len = (len << 8) | *byte as usize;
        }
        i += nal_length_size;
        if len == 0 || i + len > data.len() {
            bail!("truncated AVCC NAL");
        }
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(&data[i..i + len]);
        i += len;
    }
    Ok(out)
}

fn has_start_code(data: &[u8]) -> bool {
    data.starts_with(&[0, 0, 1]) || data.starts_with(&[0, 0, 0, 1])
}

fn annex_b_units(data: &[u8]) -> Vec<&[u8]> {
    let mut marks = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i..].starts_with(&[0, 0, 0, 1]) {
            marks.push(i);
            i += 4;
        } else if data[i..].starts_with(&[0, 0, 1]) {
            marks.push(i);
            i += 3;
        } else {
            i += 1;
        }
    }
    if marks.is_empty() {
        return vec![data];
    }
    let mut out = Vec::with_capacity(marks.len());
    for (n, start) in marks.iter().copied().enumerate() {
        let end = marks.get(n + 1).copied().unwrap_or(data.len());
        if end > start {
            out.push(&data[start..end]);
        }
    }
    out
}

fn contains_sps(annex: &[u8]) -> bool {
    annex_b_units(annex)
        .iter()
        .any(|nal| nal_type(nal) == Some(7))
}

fn is_param_set(nal: &[u8]) -> bool {
    matches!(nal_type(nal), Some(7 | 8 | 9 | 12))
}

fn nal_type(nal: &[u8]) -> Option<u8> {
    let header = if nal.starts_with(&[0, 0, 0, 1]) {
        nal.get(4)
    } else if nal.starts_with(&[0, 0, 1]) {
        nal.get(3)
    } else {
        nal.first()
    }?;
    Some(header & 0x1f)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openh264::encoder::Encoder;
    use openh264::formats::YUVBuffer;

    #[test]
    fn avcc_config_becomes_annex_b() {
        let sps = [0x67, 0x42, 0x00, 0x0a];
        let pps = [0x68, 0xce, 0x38, 0x80];
        let mut avcc = vec![1, 0x42, 0x00, 0x0a, 0xff];
        avcc.push(0xe1);
        avcc.extend_from_slice(&(sps.len() as u16).to_be_bytes());
        avcc.extend_from_slice(&sps);
        avcc.push(1);
        avcc.extend_from_slice(&(pps.len() as u16).to_be_bytes());
        avcc.extend_from_slice(&pps);
        let (annex, nal_len) = normalize_config(&avcc).unwrap();
        assert_eq!(nal_len, Some(4));
        assert_eq!(
            annex,
            [0, 0, 0, 1, 0x67, 0x42, 0x00, 0x0a, 0, 0, 0, 1, 0x68, 0xce, 0x38, 0x80,]
        );
        let frame = {
            let mut raw = Vec::new();
            let nal = [0x65, 0x88, 0x84];
            raw.extend_from_slice(&(nal.len() as u32).to_be_bytes());
            raw.extend_from_slice(&nal);
            raw
        };
        let annex = normalize_frame(&frame, nal_len).unwrap();
        assert_eq!(annex, [0, 0, 0, 1, 0x65, 0x88, 0x84]);
    }

    #[test]
    fn openh264_encodes_and_decodes_a_flat_frame() {
        let width = 32;
        let height = 32;
        let mut yuv = vec![160u8; width * height];
        yuv.extend(std::iter::repeat(128).take(width * height / 2));
        let picture = YUVBuffer::from_vec(yuv, width, height);
        let mut encoder = Encoder::new().expect("openh264 encoder");
        let mut decoder = H264Decoder::new().expect("decoder");
        let mut sample = None;
        for _ in 0..3 {
            let bitstream = encoder.encode(&picture).expect("encode");
            let bytes = bitstream.to_vec();
            if let Some(frame) = decoder
                .push(EncodedUnit {
                    data: &bytes,
                    config: false,
                    key_frame: true,
                    pts_us: 0,
                })
                .expect("decode")
            {
                assert_eq!(frame.width, width as u32);
                assert_eq!(frame.height, height as u32);
                let mid = (frame.y_stride as usize) * (height / 2) + width / 2;
                sample = frame.y.get(mid).copied();
            }
        }
        let sample = sample.expect("encoder output did not decode to a picture");
        assert!(
            (sample as i32 - 160).abs() < 20,
            "centre luma {sample}, expected near 160"
        );
    }
}
