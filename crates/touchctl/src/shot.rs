//! One decoded frame to a PNG file. No FFmpeg.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use touchctl_core::VideoFrame;

pub fn write_png(path: &Path, frame: &VideoFrame) -> Result<(), String> {
    let width = frame.width;
    let height = frame.height;
    if width == 0 || height == 0 {
        return Err("empty frame".into());
    }
    let rgb = i420_to_rgb(frame);
    let file = File::create(path).map_err(|err| err.to_string())?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .map_err(|err| err.to_string())?
        .write_image_data(&rgb)
        .map_err(|err| err.to_string())
}

fn i420_to_rgb(frame: &VideoFrame) -> Vec<u8> {
    let width = frame.width as usize;
    let height = frame.height as usize;
    let mut rgb = vec![0u8; width * height * 3];
    for y in 0..height {
        for x in 0..width {
            let yv = frame.y[y * frame.y_stride as usize + x] as f32;
            let uv = frame.u[(y / 2) * frame.u_stride as usize + x / 2] as f32 - 128.0;
            let vv = frame.v[(y / 2) * frame.v_stride as usize + x / 2] as f32 - 128.0;
            let r = (yv + 1.402 * vv).clamp(0.0, 255.0) as u8;
            let g = (yv - 0.344_136 * uv - 0.714_136 * vv).clamp(0.0, 255.0) as u8;
            let b = (yv + 1.772 * uv).clamp(0.0, 255.0) as u8;
            let i = (y * width + x) * 3;
            rgb[i] = r;
            rgb[i + 1] = g;
            rgb[i + 2] = b;
        }
    }
    rgb
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_one_pixel_png() {
        let frame = VideoFrame {
            width: 1,
            height: 1,
            pts_us: 0,
            y: vec![16],
            u: vec![128],
            v: vec![128],
            y_stride: 1,
            u_stride: 1,
            v_stride: 1,
        };
        let path = std::env::temp_dir().join("touchctl-shot-test.png");
        write_png(&path, &frame).expect("png");
        let bytes = std::fs::read(&path).expect("read");
        let _ = std::fs::remove_file(&path);
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    }
}
