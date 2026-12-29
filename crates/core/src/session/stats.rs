use super::*;
use std::collections::VecDeque;

// Local, in-memory counters only. No desktop data, filenames or keystrokes.
#[derive(Default)]
pub(super) struct Performance {
    video: Mutex<Video>,
    pointer_used: AtomicBool,
    keyboard_used: AtomicBool,
    sent_text: AtomicU64,
    received_text: AtomicU64,
    sent_files: AtomicU64,
    received_files: AtomicU64,
}
#[derive(Default)]
struct Video {
    first: Option<Instant>,
    recent: VecDeque<Instant>,
    best: usize,
    frames: u64,
    format: Option<(Codec, u32, u32)>,
}
const WINDOW: Duration = Duration::from_secs(5);

#[derive(Clone, Serialize)]
pub struct SessionStats {
    host: bool,
    format: String,
    seconds: u64,
    frames: u64,
    average: f64,
    best_five: Option<f64>,
    pointer_used: bool,
    keyboard_used: bool,
    sent_text: u64,
    received_text: u64,
    sent_files: u64,
    received_files: u64,
}
impl Video {
    fn record(&mut self, at: Instant) {
        let start = *self.first.get_or_insert(at);
        self.frames += 1;
        self.recent.push_back(at);
        while self.recent.front().is_some_and(|&t| at - t >= WINDOW) {
            self.recent.pop_front();
        }
        if at - start >= WINDOW {
            self.best = self.best.max(self.recent.len());
        }
    }
}
impl Performance {
    // Only the input class is relevant. Releases can be cleanup for an
    // ignored press, and a cursor move alone doesn't confirm a click.
    pub(super) fn input(&self, kind: i32, flags: i32) {
        match kind {
            2 if flags & 1 == 0 => self.pointer_used.store(true, Ordering::Relaxed),
            3 => self.pointer_used.store(true, Ordering::Relaxed),
            4 if flags & 1 == 0 => self.keyboard_used.store(true, Ordering::Relaxed),
            _ => {}
        }
    }
    pub(super) fn frame(&self, header: &FrameHeader) {
        let mut v = self.video.lock().unwrap();
        let format = (header.codec, header.width, header.height);
        if v.format != Some(format) {
            *v = Video {
                format: Some(format),
                ..Default::default()
            };
        }
        v.record(Instant::now());
    }
    pub(super) fn copied(&self, sent: bool, files: usize) {
        let counter = match (sent, files > 0) {
            (true, true) => &self.sent_files,
            (true, false) => &self.sent_text,
            (false, true) => &self.received_files,
            (false, false) => &self.received_text,
        };
        counter.fetch_add(files.max(1) as u64, Ordering::Relaxed);
    }
    pub(super) fn finish(&self, host: bool) -> Option<SessionStats> {
        let v = self.video.lock().unwrap();
        let (codec, w, h) = v.format?;
        let elapsed = v.first?.elapsed();
        let rate =
            |n: u64, d: Duration| ((n as f64 * 10.) / d.as_secs_f64().max(0.001)).round() / 10.;
        Some(SessionStats {
            host,
            format: format!(
                "{} × {} · {}",
                w,
                h,
                if codec == Codec::H264 {
                    "H.264"
                } else {
                    "JPEG"
                }
            ),
            seconds: elapsed.as_secs(),
            frames: v.frames,
            average: rate(v.frames.saturating_sub(1), elapsed),
            best_five: (v.best > 0).then(|| rate(v.best as u64, WINDOW)),
            pointer_used: self.pointer_used.load(Ordering::Relaxed),
            keyboard_used: self.keyboard_used.load(Ordering::Relaxed),
            sent_text: self.sent_text.load(Ordering::Relaxed),
            received_text: self.received_text.load(Ordering::Relaxed),
            sent_files: self.sent_files.load(Ordering::Relaxed),
            received_files: self.received_files.load(Ordering::Relaxed),
        })
    }
}
#[test]
fn input_flags_require_a_press_or_wheel_and_reset_per_session() {
    let p = Performance::default();
    for (kind, flags) in [(1, 0), (2, 1), (4, 1), (4, 3), (5, 0)] {
        p.input(kind, flags);
    }
    assert!(!p.pointer_used.load(Ordering::Relaxed));
    assert!(!p.keyboard_used.load(Ordering::Relaxed));
    p.input(4, 2);
    assert!(p.keyboard_used.load(Ordering::Relaxed));
    p.input(2, 0);
    assert!(p.pointer_used.load(Ordering::Relaxed));
    let next = Performance::default();
    next.input(3, 1);
    assert!(next.pointer_used.load(Ordering::Relaxed));
    assert!(!next.keyboard_used.load(Ordering::Relaxed));
}
#[test]
fn counts_only_completed_windows_and_expires_idle_frames() {
    let mut v = Video::default();
    let at = Instant::now();
    for n in 0..300 {
        v.record(at + Duration::from_secs_f64(n as f64 / 60.));
    }
    assert_eq!(v.best, 0);
    v.record(at + WINDOW);
    assert_eq!(v.best, 300);
    v.record(at + WINDOW * 3);
    assert_eq!(v.recent.len(), 1);
    assert_eq!(v.best, 300);
}
