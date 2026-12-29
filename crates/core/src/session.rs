use super::*;
#[cfg(test)]
mod motion;
mod stats;
use anyhow::bail;
use lc_lan::{self as lan, Link};
use quinn::{RecvStream, SendStream};
pub use stats::SessionStats;
use std::{sync::atomic::AtomicBool, thread};
use tokio::{
    sync::{mpsc, watch},
    time::{sleep, timeout},
};
const HANG: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(crate) struct Progress {
    performance: stats::Performance,
    note: Mutex<(String, Option<Instant>)>,
    pub generation: AtomicU64,
    pub receiving: AtomicBool,
    pub sending: AtomicBool,
    pub copy_failed: AtomicBool,
    pub clipboard_sent: AtomicU64,
    pub jpeg: AtomicBool,
    pub downgrade: AtomicBool,
    pub restricted: AtomicBool,
}
impl Progress {
    fn paste_ready(&self, generation: u32) -> bool {
        self.clipboard_sent.load(Ordering::Acquire) == generation as u64
            && !self.sending.load(Ordering::Acquire)
            && !self.receiving.load(Ordering::Acquire)
    }
    pub fn copied(&self, sent: bool, files: usize) {
        self.performance.copied(sent, files);
    }
    pub fn summary(&self, host: bool) -> Option<SessionStats> {
        self.performance.finish(host)
    }
    pub fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.message("Transfer cancelled. Copy again to retry.");
    }
    pub fn message(&self, text: &str) {
        *self.note.lock().unwrap() = (text.into(), Some(Instant::now() + Duration::from_secs(4)))
    }
    pub fn transfer(&self, done: u64, total: u64) {
        *self.note.lock().unwrap() = (
            format!("%Copying files   {}%", done * 100 / total.max(1)),
            None,
        );
    }
    fn text(&self) -> String {
        let mut v = self.note.lock().unwrap();
        if v.1.is_some_and(|at| Instant::now() > at) {
            v.0.clear();
            v.1 = None;
        }
        v.0.clone()
    }
}
#[test]
fn paste_waits_for_the_current_clipboard_in_both_directions() {
    let p = Progress::default();
    p.clipboard_sent.store(11, Ordering::Release);
    assert!(!p.paste_ready(12));
    p.sending.store(true, Ordering::Release);
    p.clipboard_sent.store(12, Ordering::Release);
    assert!(!p.paste_ready(12));
    p.sending.store(false, Ordering::Release);
    p.receiving.store(true, Ordering::Release);
    assert!(!p.paste_ready(12));
    p.receiving.store(false, Ordering::Release);
    assert!(p.paste_ready(12));
}
struct Pixels {
    header: FrameHeader,
    data: Vec<u8>,
}
struct Guard(CancellationToken);
impl Drop for Guard {
    fn drop(&mut self) {
        self.0.cancel();
    }
}
struct Pipe {
    shared: Active,
    geometry: Arc<AtomicU64>,
    latest: Arc<Mutex<Option<Pixels>>>,
    ready: Arc<AtomicBool>,
    seen: Arc<AtomicBool>,
    pointer: watch::Sender<u8>,
}
impl Pipe {
    fn new(shared: Active) -> Arc<Self> {
        Arc::new(Self {
            shared,
            geometry: Default::default(),
            latest: Default::default(),
            ready: Default::default(),
            seen: Default::default(),
            pointer: watch::Sender::new(0),
        })
    }
    fn window(
        self: Arc<Self>,
        mut rx: mpsc::Receiver<Event>,
        tx: mpsc::Sender<Event>,
        started: oneshot::Sender<()>,
    ) -> Result<()> {
        let a = &self.shared;
        let _end = Guard(a.stop.clone());
        let title = if a.host {
            a.name.clone()
        } else {
            format!("{}   ·   Connected", a.name)
        };
        let window = win::Surface::create(a.host, &title)?;
        let _clock = win::StreamClock::acquire();
        let mut held = win::Held::default();
        let mut checked = Instant::now() - HANG;
        let mut note = String::new();
        let mut last_rev = 0;

        started
            .send(())
            .map_err(|_| anyhow!("Session already closed."))?;
        while !a.stop.is_cancelled() {
            if checked.elapsed() > Duration::from_millis(100) {
                ensure!(win::unlocked());
                checked = Instant::now();
            }
            let status = a.progress.text();
            if status != note {
                window.note(&status);
                note = status;
            }
            for _ in 0..48 {
                let Some(e) = window.pump(a.focus.swap(false, Ordering::Relaxed))? else {
                    break;
                };
                if e.kind == 6 {
                    a.progress.cancel();
                    continue;
                }
                if !a.host && self.ready.load(Ordering::Acquire) && tx.try_send(e).is_err() {
                    bail!("Input queue full.")
                }
            }
            if a.host {
                let revision = self.geometry.load(Ordering::Acquire);
                if revision != last_rev {
                    window.end_badge_drag();
                    held.release();
                    last_rev = revision;
                }
                for _ in 0..48 {
                    if a.stop.is_cancelled() {
                        break;
                    }
                    let Ok(e) = rx.try_recv() else { break };
                    if e.kind == 5 {
                        window.end_badge_drag();
                        held.release();
                        continue;
                    }
                    if revision == 0 || e.revision != revision {
                        continue;
                    }
                    if held.send(&window, e)? {
                        a.progress.performance.input(e.kind, e.flags);
                    } else if e.kind != 1 {
                        a.progress.restricted.store(true, Ordering::Release);
                    }
                }
            } else if !window.minimized() {
                let shape = *self.pointer.borrow();
                window.pointer(shape);
                // Keep decoding in the background, retaining only the newest picture on restore.
                let next = self.latest.lock().unwrap().take();
                if let Some(frame) = next {
                    let h = frame.header;
                    window.present(&frame.data, h.width, h.height, h.revision)?;
                    a.progress.performance.frame(&h);
                    self.ready.store(true, Ordering::Release);
                    self.seen.store(true, Ordering::Release);
                }
            }
            window.wait();
        }
        Ok(())
    }
}
// The test source substitutes only the desktop. Pacing, codec, congestion
// handling and frame transport remain the same as in an interactive session.
trait Source {
    fn size(&self) -> (u32, u32);
    fn next(&mut self, pointer: &watch::Sender<u8>) -> Result<win::CaptureState<'_>>;
}
impl Source for win::Capture {
    fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    fn next(&mut self, pointer: &watch::Sender<u8>) -> Result<win::CaptureState<'_>> {
        if pointer.receiver_count() == 0 {
            return self.frame();
        }
        let mut cursor = 0;
        let frame = self.frame_with_pointer(Some(&mut cursor))?;
        pointer.send_if_modified(|old| {
            let changed = *old != cursor;
            *old = cursor;
            changed
        });
        Ok(frame)
    }
}
// Bound the CPU cost of software H.264 on slower machines. Downshift after
// sustained overruns and require spare capacity before trying 60 Hz again.
struct Cadence {
    fast: bool,
    adaptive: bool,
    streak: u8,
}
impl Cadence {
    fn new(fast: bool, hardware: bool) -> Self {
        Self {
            fast,
            adaptive: fast && !hardware,
            streak: 0,
        }
    }
    fn next(&mut self, encoding: Duration) -> Duration {
        if self.adaptive {
            let switch = if self.fast {
                encoding > Duration::from_millis(17)
            } else {
                encoding < Duration::from_millis(13)
            };
            if !switch {
                self.streak = 0;
            } else {
                self.streak += 1;
                if self.streak >= if self.fast { 6 } else { 24 } {
                    self.fast = !self.fast;
                    self.streak = 0;
                }
            }
        }
        Duration::from_micros(if self.fast { 16667 } else { 33333 })
    }
}
#[test]
fn software_cadence_resists_jitter_and_recovers() {
    let mut cadence = Cadence::new(true, false);
    let slow = Duration::from_millis(20);
    let quick = Duration::from_millis(8);
    for _ in 0..5 {
        cadence.next(slow);
    }
    assert_eq!(cadence.next(quick).as_micros(), 16667);
    for _ in 0..6 {
        cadence.next(slow);
    }
    for _ in 0..23 {
        assert_eq!(cadence.next(quick).as_micros(), 33333);
    }
    assert_eq!(cadence.next(quick).as_micros(), 16667);
    assert_eq!(Cadence::new(false, false).next(quick).as_micros(), 33333);
}
fn capture<S: Source>(
    pipe: Arc<Pipe>,
    tx: mpsc::Sender<Pixels>,
    create: impl Fn(i32, i32) -> Result<S>,
) -> Result<()> {
    let _clock = win::StreamClock::acquire();
    let a = &pipe.shared;
    let _end = Guard(a.stop.clone());
    let mut sequence = 0;
    let (mut w, mut h) = (1920, 1080);
    let mut quality = 87;
    let mut try_hw = true;
    #[cfg(test)]
    if std::env::var_os("LC_MOTION_SOFTWARE").is_some() {
        try_hw = false;
    }
    let mut try_sw = true;
    'source: loop {
        let mut src = create(w, h)?;
        let revision = pipe.geometry.fetch_add(1, Ordering::SeqCst) + 1;
        let (width, height) = src.size();
        let mut avc = if a.progress.jpeg.load(Ordering::Acquire) {
            None
        } else {
            try_hw
                .then(|| win::Avc::new(true, true, width, height))
                .flatten()
                .or_else(|| {
                    try_sw
                        .then(|| win::Avc::new(true, false, width, height))
                        .flatten()
                })
        };
        let hardware = avc.as_ref().is_some_and(|c| c.hardware);
        let mut cadence = Cadence::new(avc.as_ref().is_some_and(|c| c.fps == 60), hardware);
        let mut deadline = Instant::now();
        let mut slow = 0;
        // Some decoders retain one access unit. Send one more after a still
        // interval so that even a completely idle desktop becomes usable.
        let mut tail = None;
        while !a.stop.is_cancelled() {
            if avc.is_some() && a.progress.jpeg.load(Ordering::Acquire) {
                continue 'source;
            }
            if tx.capacity() == 0 {
                thread::sleep(Duration::from_millis(1));
                continue;
            }
            let start = Instant::now();
            let bgra = match src.next(&pipe.pointer)? {
                win::CaptureState::Changed => break,
                win::CaptureState::Frame(bgra) => {
                    tail = avc
                        .as_ref()
                        .map(|_| Instant::now() + Duration::from_millis(32));
                    bgra
                }
                win::CaptureState::Still(bgra) if tail.is_some_and(|t| Instant::now() >= t) => {
                    tail = None;
                    bgra
                }
                win::CaptureState::Still(_) => {
                    // DXGI waits for changes, GDI polls. Avoid busy polling.
                    thread::sleep(Duration::from_millis(12).saturating_sub(start.elapsed()));
                    continue;
                }
            };
            if a.stop.is_cancelled() {
                return Ok(());
            }
            let encode_start = Instant::now();
            let (codec, data) = if let Some(encoder) = avc.as_mut() {
                match encoder.process(bgra) {
                    Ok(data) => (Codec::H264, data),
                    Err(_) => {
                        if hardware {
                            try_hw = false;
                        } else {
                            try_sw = false;
                        }
                        continue 'source;
                    }
                }
            } else {
                (Codec::Jpeg, lc_media::encode(bgra, width, height, quality)?)
            };
            let interval = cadence.next(encode_start.elapsed());
            sequence += 1;
            let header = FrameHeader {
                session: a.session,
                sequence,
                width,
                height,
                revision,
                codec,
            };
            tx.blocking_send(Pixels { header, data })
                .map_err(|_| anyhow!("Stream closed."))?;
            if start.elapsed().as_millis() > 45 {
                slow += 1
            } else {
                slow = 0;
            }
            if slow >= 12 {
                if avc.is_none() && quality > 74 {
                    quality = 74;
                    slow = 0;
                } else if w > 1280 {
                    w = 1280;
                    h = 720;
                    break;
                }
            }
            // Use absolute deadlines so scheduler jitter doesn't compound;
            // reset after idle periods or a slow frame instead of bursting.
            deadline += interval;
            if deadline <= start {
                deadline = start + interval;
            }
            thread::sleep(deadline.saturating_duration_since(Instant::now()));
        }
        if a.stop.is_cancelled() {
            return Ok(());
        }
    }
}
fn decode_stream(pipe: Arc<Pipe>, mut rx: mpsc::Receiver<Pixels>) -> Result<()> {
    let mut avc: Option<win::Avc> = None;
    let mut revision = 0;
    let mut buffered = 0;
    let _guard = Guard(pipe.shared.stop.clone());
    let progress = &pipe.shared.progress;
    while let Some(frame) = rx.blocking_recv() {
        if pipe.shared.stop.is_cancelled() {
            break;
        }
        let h = frame.header;
        if h.revision != revision {
            revision = h.revision;
            buffered = 0;
            if h.codec == Codec::H264 && !progress.jpeg.load(Ordering::Acquire) {
                avc = win::Avc::new(false, true, h.width, h.height)
                    .or_else(|| win::Avc::new(false, false, h.width, h.height));
            }
            if h.codec == Codec::Jpeg {
                progress.message("Using JPEG video fallback");
            }
        }
        let pixels = match h.codec {
            Codec::Jpeg => lc_media::decode(&frame.data, h.width, h.height)?,
            Codec::H264 => {
                if progress.jpeg.load(Ordering::Acquire) {
                    continue;
                }
                let decoded = avc.as_mut().and_then(|c| c.process(&frame.data).ok());
                match decoded {
                    Some(v) if !v.is_empty() => {
                        buffered = 0;
                        v
                    }
                    Some(_) if buffered == 0 => {
                        buffered += 1;
                        continue;
                    }
                    _ => {
                        avc = None;
                        progress.jpeg.store(true, Ordering::Release);
                        progress.downgrade.store(true, Ordering::Release);
                        continue;
                    }
                }
            }
        };
        *pipe.latest.lock().unwrap() = Some(Pixels {
            header: h,
            data: pixels,
        });
    }
    Ok(())
}

async fn host(
    pipe: Arc<Pipe>,
    out: SendStream,
    input: RecvStream,
    events: mpsc::Sender<Event>,
) -> Result<()> {
    let (tx, rx) = mpsc::channel(1);
    let p = pipe.clone();
    tokio::task::spawn_blocking(move || capture(p, tx, win::Capture::new));
    host_stream(pipe, out, input, events, rx).await
}
async fn host_stream(
    pipe: Arc<Pipe>,
    mut out: SendStream,
    mut input: RecvStream,
    events: mpsc::Sender<Event>,
    mut rx: mpsc::Receiver<Pixels>,
) -> Result<()> {
    let sid = pipe.shared.session;
    let video = async {
        while let Some(frame) = rx.recv().await {
            lan::send(&mut out, &frame.header).await?;
            lan::bytes(&mut out, &frame.data, MAX_FRAME).await?;
            pipe.shared.progress.performance.frame(&frame.header);
            pipe.seen.store(true, Ordering::Release);
        }
        Ok::<(), anyhow::Error>(())
    };
    let keys = async {
        let mut last = 0;
        loop {
            let v: Input = lan::recv(&mut input).await?;
            ensure!(v.session == sid && v.sequence == last + 1);
            last = v.sequence;
            v.event.validate()?;
            events
                .send(v.event)
                .await
                .map_err(|_| anyhow!("Input closed."))?;
        }
        #[allow(unreachable_code)]
        Ok::<(), anyhow::Error>(())
    };
    tokio::select! {r=video=>r,r=keys=>r}
}
async fn viewer(
    pipe: Arc<Pipe>,
    mut out: SendStream,
    mut input: RecvStream,
    mut events: mpsc::Receiver<Event>,
) -> Result<()> {
    let sid = pipe.shared.session;
    let video = async {
        let mut seq = 0;
        let (tx, rx) = mpsc::channel(2);
        let p = pipe.clone();
        tokio::task::spawn_blocking(move || decode_stream(p, rx));
        loop {
            let h: FrameHeader = lan::recv(&mut input).await?;
            ensure!(
                h.session == sid
                    && h.sequence == seq + 1
                    && h.revision > 0
                    && h.width <= 1920
                    && h.height <= 1080
            );
            seq = h.sequence;
            let data = lan::read_bytes(&mut input, MAX_FRAME).await?;
            tx.send(Pixels { header: h, data })
                .await
                .map_err(|_| anyhow!("Decoder stopped."))?;
        }
        #[allow(unreachable_code)]
        Ok::<(), anyhow::Error>(())
    };
    let keys = async {
        let mut seq = 0;
        let mut ctrl = false;
        while let Some(mut e) = events.recv().await {
            if e.kind == 1 {
                tokio::task::yield_now().await;
                let mut extra = None;
                while let Ok(next) = events.try_recv() {
                    if next.kind == 1 {
                        e = next
                    } else {
                        extra = Some(next);
                        break;
                    }
                }
                seq += 1;
                lan::send(
                    &mut out,
                    &Input {
                        session: sid,
                        sequence: seq,
                        event: e,
                    },
                )
                .await?;
                if let Some(next) = extra {
                    e = next
                } else {
                    continue;
                }
            }
            if e.kind == 4 && e.data == 17 {
                ctrl = e.flags & 1 == 0
            }
            if e.kind == 5 {
                ctrl = false;
            }
            if ctrl && e.kind == 4 && e.data == 86 && e.flags & 1 == 0 {
                // Allow a fresh clipboard generation to be acknowledged before Ctrl+V.
                let at = Instant::now();
                let p = &pipe.shared.progress;
                while !p.paste_ready(win::sequence()) && at.elapsed() < Duration::from_millis(650) {
                    sleep(Duration::from_millis(8)).await;
                }
                if !p.paste_ready(win::sequence()) {
                    if !p.sending.load(Ordering::Acquire) && !p.receiving.load(Ordering::Acquire) {
                        p.message("Clipboard pending. Wait and paste again.");
                    }
                    continue;
                }
                if p.copy_failed.load(Ordering::Acquire) {
                    p.message("Clipboard copy failed. Copy again before pasting.");
                    continue;
                }
            }
            seq += 1;
            lan::send(
                &mut out,
                &Input {
                    session: sid,
                    sequence: seq,
                    event: e,
                },
            )
            .await?;
            pipe.shared.progress.performance.input(e.kind, e.flags);
        }
        Ok::<(), anyhow::Error>(())
    };
    tokio::select! {r=video=>r,r=keys=>r}
}
async fn heartbeat(mut link: Link, p: &Progress) -> Result<()> {
    let sid = link.claim.request;
    let writer = async {
        loop {
            let msg = if p.downgrade.swap(false, Ordering::AcqRel) {
                Signal::UseJpeg(sid)
            } else if p.restricted.swap(false, Ordering::AcqRel) {
                Signal::InputRestricted(sid)
            } else {
                Signal::Ping(sid)
            };
            lan::send(&mut link.tx, &msg).await?;
            sleep(Duration::from_millis(650)).await;
        }
        #[allow(unreachable_code)]
        Ok::<(), anyhow::Error>(())
    };
    let reader = async {
        loop {
            match timeout(Duration::from_secs(3), lan::recv(&mut link.rx)).await?? {
                Signal::Ping(id) if id == sid => (),
                Signal::Stop(id) if id == sid => return Ok(()),
                Signal::UseJpeg(id) if id == sid => p.jpeg.store(true, Ordering::Release),
                Signal::InputRestricted(id) if id == sid => {
                    p.message("Input blocked. Close protected windows on the host.")
                }
                _ => bail!("Unexpected session message."),
            }
        }
    };
    tokio::select! {r=writer=>r,r=reader=>r}
}
// The second unidirectional stream is optional and opens only after the
// original input/video streams. A legacy peer never opts in, so it keeps its
// embedded cursor. Clipboard transfers use bidirectional streams.
async fn pointer_stream(conn: &quinn::Connection, pipe: &Pipe) -> Result<()> {
    const REQUEST: &[u8] = b"LC-pointer-1";
    if pipe.shared.host {
        let mut request = conn.accept_uni().await?;
        ensure!(request.read_to_end(REQUEST.len()).await? == REQUEST);
        let mut out = conn.open_uni().await?;
        out.set_priority(40)?;
        let mut changes = pipe.pointer.subscribe();
        loop {
            changes.changed().await?;
            let shape = *changes.borrow_and_update();
            out.write_all(&[shape]).await?;
        }
    } else {
        let mut request = conn.open_uni().await?;
        request.write_all(REQUEST).await?;
        request.finish()?;
        let mut shapes = conn.accept_uni().await?;
        let mut next = [0];
        loop {
            shapes.read_exact(&mut next).await?;
            ensure!(next[0] <= 14, "Invalid pointer shape");
            pipe.pointer.send_replace(next[0]);
        }
    }
}
async fn open_streams(conn: &quinn::Connection, host: bool) -> Result<(SendStream, RecvStream)> {
    let mut out = conn.open_uni().await?;
    out.set_priority(if host { 5 } else { 50 })?;
    out.write_all(&[1]).await?;
    let mut incoming = timeout(HANG, conn.accept_uni()).await??;
    let mut tag = [0];
    timeout(HANG, incoming.read_exact(&mut tag)).await??;
    ensure!(tag == [1]);
    Ok((out, incoming))
}
pub(super) async fn run(hub: &Hub, a: &Active, mut link: Link) -> Result<bool> {
    let conn = link.conn.clone();
    let pipe = Pipe::new(a.clone());
    let (tx, rx) = mpsc::channel(256);
    let (keys, events) = mpsc::channel(256);
    let (start, started) = oneshot::channel();
    let win = pipe.clone();
    let window = tokio::task::spawn_blocking(move || win.window(rx, keys, start));
    let stream = async {
        timeout(HANG, started).await??;
        if a.host {
            ensure!(!a.stop.is_cancelled() && win::unlocked());
            link.reply(Answer::Ready {
                codec: Codec::H264,
                clipboard: true,
                input: true,
            })
            .await?;
        }
        let (out, incoming) = open_streams(&conn, a.host).await?;
        let interacting = async {
            if a.host {
                host(pipe.clone(), out, incoming, tx).await
            } else {
                viewer(pipe.clone(), out, incoming, events).await
            }
        };
        let progress = async {
            timeout(HANG, async {
                while !pipe.seen.load(Ordering::Acquire) {
                    sleep(Duration::from_millis(10)).await;
                }
            })
            .await?;
            if let Some(active) = &mut hub.live.lock().unwrap().active {
                active.phase = "Connected".into();
            }
            hub.changed("session_changed");
            clipboard::bridge(a, &conn, &hub.folder).await
        };
        tokio::select! {
            r=interacting=>r,
            r=heartbeat(link,&a.progress)=>r,
            r=pointer_stream(&conn,&pipe)=>r,
            r=progress=>r
        }
    };
    let result = tokio::select! {biased;_=a.stop.cancelled()=>Ok(()),r=stream=>r};
    let reason = conn.close_reason();
    let normal = matches!(&reason,Some(quinn::ConnectionError::ApplicationClosed(c))if c.error_code==0u32.into());
    let interrupted = pipe.seen.load(Ordering::Acquire)
        && !normal
        && result.is_err()
        && (reason.is_some()
            || result
                .as_ref()
                .err()
                .is_some_and(|e| e.is::<tokio::time::error::Elapsed>()));
    a.stop.cancel();
    conn.close((if interrupted { 1u32 } else { 0u32 }).into(), b"end");
    let _ = timeout(Duration::from_millis(900), window).await;
    if result.is_err() && !normal && !interrupted {
        bail!("Session could not continue. Check the display and try again.")
    }
    Ok(interrupted)
}

// Post-handshake transport test with no desktop, viewer window, or input injection.
// Use the real frame reader, decoder and event validator with in-memory endpoints.
#[cfg(test)]
pub(super) async fn synthetic_stream(grant: Id, controller: Link, receiver: Link) -> Result<()> {
    let sid = controller.claim.request;
    assert_eq!(sid, receiver.claim.request);
    let new_pipe = |host| Pipe::new(Active::new(grant, host, "test".into(), sid));
    let send = new_pipe(true);
    let show = new_pipe(false);
    let ((up, down), (video, input)) = tokio::try_join!(
        open_streams(&controller.conn, false),
        open_streams(&receiver.conn, true)
    )?;
    let (source, frames) = mpsc::channel(1);
    let (keys, events) = mpsc::channel(2);
    let (sink, mut received) = mpsc::channel(2);
    let check = async {
        timeout(Duration::from_secs(2), async {
            while send.pointer.receiver_count() == 0 {
                sleep(Duration::from_millis(1)).await;
            }
            let mut pointer = show.pointer.subscribe();
            for shape in [1, 2, 14, 0] {
                send.pointer.send_replace(shape);
                pointer.changed().await.unwrap();
                assert_eq!(*pointer.borrow_and_update(), shape);
            }
        })
        .await?;
        for i in 1..=3u64 {
            let (width, height) = if i == 1 { (320, 180) } else { (640, 360) };
            let image = [38u8 * i as u8, 91, 210, 255].repeat((width * height) as usize);
            let data = lc_media::encode(&image, width, height, 90)?;
            source
                .send(Pixels {
                    data,
                    header: FrameHeader {
                        session: sid,
                        sequence: i,
                        width,
                        height,
                        revision: i,
                        codec: Codec::Jpeg,
                    },
                })
                .await
                .map_err(|_| anyhow!("Frame channel closed"))?;
            let frame = loop {
                if let Some(next) = show.latest.lock().unwrap().take() {
                    break next;
                }
                sleep(Duration::from_millis(5)).await;
            };
            assert_eq!(frame.header.sequence, i);
            assert_eq!(frame.data.len(), image.len());
            assert!(frame
                .data
                .iter()
                .zip(image)
                .all(|(a, b)| a.abs_diff(b) <= 4));
            let motion = Event {
                kind: 1,
                x: 32400,
                y: 27200,
                data: 0,
                flags: 0,
                revision: i,
            };
            keys.send(motion).await?;
            assert_eq!(received.recv().await, Some(motion));
            // Button down, drag, up, wheel in both directions, then a letter
            // and Ctrl+C / Ctrl+V. Keep key-up and release ordering exact.
            show.shared
                .progress
                .clipboard_sent
                .store(win::sequence() as u64, Ordering::Release);
            for (kind, data, flags) in [
                (2, 1, 0),
                (1, 0, 0),
                (2, 1, 1),
                (2, 2, 0),
                (2, 2, 1),
                (3, -120, 0),
                (3, 120, 1),
                (4, 65, 0),
                (4, 65, 1),
                (4, 17, 0),
                (4, 67, 0),
                (4, 67, 1),
                (4, 86, 0),
                (4, 86, 1),
                (4, 17, 1),
                (4, 37, 2),
                (4, 37, 3),
                (4, 16, 0),
                (5, 0, 0),
            ] {
                let event = Event {
                    kind,
                    data,
                    flags,
                    x: if kind == 1 { 45800 } else { 0 },
                    y: 0,
                    revision: i,
                };
                keys.send(event).await?;
                assert_eq!(received.recv().await, Some(event));
            }
        }
        assert!(send.seen.load(Ordering::Acquire));
        Ok::<(), anyhow::Error>(())
    };
    tokio::select! {biased;
        result=check=>result,
        result=pointer_stream(&controller.conn,&show)=>result,
        result=pointer_stream(&receiver.conn,&send)=>result,
        result=host_stream(send.clone(),video,input,sink,frames)=>{result?;bail!("Test sender stopped early")},
        result=viewer(show.clone(),up,down,events)=>{result?;bail!("Test receiver stopped early")},
    }
}
