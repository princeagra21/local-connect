use anyhow::{ensure, Result};
use jpeg_encoder::{ColorType, Encoder};
use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
use zune_jpeg::JpegDecoder;

pub fn encode(bgra: &[u8], w: u32, h: u32, quality: u8) -> Result<Vec<u8>> {
    ensure!(w > 0 && w <= 1920 && h > 0 && h <= 1080 && bgra.len() == (w * h * 4) as usize);
    let mut out = Vec::with_capacity((w * h / 3) as usize);
    Encoder::new(&mut out, quality).encode(bgra, w as u16, h as u16, ColorType::Bgra)?;
    Ok(out)
}
pub fn decode(frame: &[u8], w: u32, h: u32) -> Result<Vec<u8>> {
    ensure!(w > 0 && w <= 1920 && h > 0 && h <= 1080);
    let options = DecoderOptions::default()
        .set_max_width(w as usize)
        .set_max_height(h as usize)
        .jpeg_set_max_scans(4)
        .jpeg_set_out_colorspace(ColorSpace::BGRA);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(frame), options);
    decoder
        .decode_headers()
        .map_err(|_| anyhow::anyhow!("Invalid frame header."))?;
    let info = decoder.info().unwrap();
    ensure!(
        info.width as u32 == w && info.height as u32 == h,
        "Display dimensions changed."
    );
    let pixels = decoder
        .decode()
        .map_err(|_| anyhow::anyhow!("Invalid video frame."))?;
    ensure!(pixels.len() == (w * h * 4) as usize);
    Ok(pixels)
}
#[test]
fn codec_roundtrip() {
    let source = [47, 136, 208, 255].repeat(320 * 180);
    let bytes = encode(&source, 320, 180, 85).unwrap();
    let out = decode(&bytes, 320, 180).unwrap();
    assert!(source.iter().zip(out).all(|(a, b)| a.abs_diff(b) <= 3));
    assert!(decode(&bytes, 180, 320).is_err());
    assert!(decode(&bytes[..5], 320, 180).is_err());
}
