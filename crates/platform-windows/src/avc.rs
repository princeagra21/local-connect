use super::Handle;
use anyhow::{ensure, Result};
use lc_protocol::MAX_FRAME;
extern "C" {
    fn lc_codec(encoder: bool, hardware: bool, w: i32, h: i32, fps: i32) -> Handle;
    fn lc_process(c: Handle, data: *const u8, len: u32, out: *mut u8, cap: u32) -> i32;
    fn lc_destroy_codec(c: Handle);
}
pub struct Avc {
    inner: Handle,
    encoder: bool,
    pub width: u32,
    pub height: u32,
    pub hardware: bool,
    pub fps: u32,
}
impl Avc {
    pub fn new(encoder: bool, hardware: bool, width: u32, height: u32) -> Option<Self> {
        if !(64..=1920).contains(&width)
            || !(64..=1080).contains(&height)
            || !width.is_multiple_of(2)
            || !height.is_multiple_of(2)
        {
            return None;
        }
        let create = |fps| unsafe { lc_codec(encoder, hardware, width as i32, height as i32, fps) };
        let mut fps = if hardware || encoder { 60 } else { 30 };
        let mut c = create(fps);
        if c.is_null() && encoder && !hardware {
            // Older Media Foundation transforms may only accept the 30 Hz profile.
            fps = 30;
            c = create(fps);
        }
        (!c.is_null()).then_some(Self {
            inner: c,
            encoder,
            width,
            height,
            hardware,
            fps: fps as u32,
        })
    }
    pub fn process(&mut self, data: &[u8]) -> Result<Vec<u8>> {
        let pixels = (self.width * self.height * 4) as usize;
        ensure!(
            !data.is_empty() && data.len() <= MAX_FRAME && (!self.encoder || data.len() == pixels)
        );
        let cap = if self.encoder { MAX_FRAME } else { pixels };
        let mut out = Vec::with_capacity(cap);
        let n = unsafe {
            lc_process(
                self.inner,
                data.as_ptr(),
                data.len() as u32,
                out.as_mut_ptr(),
                cap as u32,
            )
        };
        if n == -8 && !self.encoder {
            return Ok(vec![]);
        }
        ensure!(
            n > 0 && n as usize <= cap && (self.encoder || n as usize == pixels),
            "Media Foundation error {n}."
        );
        unsafe {
            out.set_len(n as usize);
        }
        Ok(out)
    }
}
impl Drop for Avc {
    fn drop(&mut self) {
        unsafe { lc_destroy_codec(self.inner) }
    }
}

#[test]
#[ignore = "requires Windows Media Foundation"]
fn media_foundation_roundtrip() {
    for (w, h) in [(640, 360), (1280, 720), (1920, 1080)] {
        for hw in [true, false] {
            let Some(mut enc) = Avc::new(true, hw, w, h) else {
                eprintln!("{w} x {h} hw={hw} unavailable");
                assert!(hw);
                continue;
            };
            let mut dec = Avc::new(false, false, w, h).expect("h264 decoder");
            let mut source = [30, 142, 211, 255].repeat((w * h) as usize);
            let mut times = Vec::new();
            for i in 0..12u8 {
                for pixel in source.chunks_exact_mut(4) {
                    pixel[0] = 30 + i * 3;
                }
                let at = std::time::Instant::now();
                let frame = match enc.process(&source) {
                    Ok(v) => v,
                    Err(e) if hw => {
                        eprintln!("Hardware unavailable {e}");
                        break;
                    }
                    Err(e) => panic!("encode {e}"),
                };
                let pixels = dec.process(&frame).expect("decode");
                if pixels.is_empty() {
                    assert_eq!(i, 0);
                    continue;
                }
                times.push(at.elapsed().as_micros());
                assert_eq!(pixels.len(), source.len());
                assert!(
                    pixels[..4]
                        .iter()
                        .zip(&source[..4])
                        .all(|(a, b)| a.abs_diff(*b) < 15),
                    "{:?} vs {:?}",
                    &pixels[..4],
                    &source[..4]
                );
            }
            eprintln!("{w} x {h} hw={hw} synthetic round-trip microseconds {times:?}");
        }
    }
}
