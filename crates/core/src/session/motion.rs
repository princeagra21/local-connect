//! Windows motion benchmark. No user desktop, OS injection or clipboard writes.
//! The bar code inside each moving frame measures actual decoded content age
//! even when an H.264 transform retains a picture or the viewer skips a frame.
use super::*;
use std::net::Ipv4Addr;

struct IdleScene {
    data: Vec<u8>,
    first: bool,
}
impl Source for IdleScene {
    fn size(&self) -> (u32, u32) {
        (640, 360)
    }
    fn next(&mut self) -> Result<win::CaptureState<'_>> {
        Ok(if std::mem::take(&mut self.first) {
            win::CaptureState::Frame(&self.data)
        } else {
            win::CaptureState::Still(&self.data)
        })
    }
}
#[tokio::test]
#[ignore = "requires Windows Media Foundation for the last-picture check"]
async fn one_picture_drains_once_then_goes_idle() -> Result<()> {
    let sender = pipe(true, nonce(), nonce());
    let _stop = Guard(sender.shared.stop.clone());
    let host = sender.clone();
    let (source, mut frames) = mpsc::channel(1);
    let worker = tokio::task::spawn_blocking(move || {
        capture(host, source, |_, _| {
            Ok(IdleScene {
                data: [37u8, 79, 162, 255].repeat(640 * 360),
                first: true,
            })
        })
    });
    let mut decoder = win::Avc::new(false, false, 640, 360).unwrap();
    let mut seen = false;
    for sequence in 1..=2 {
        let frame = timeout(Duration::from_secs(4), frames.recv())
            .await?
            .unwrap();
        assert_eq!(frame.header.codec, Codec::H264);
        assert_eq!(frame.header.sequence, sequence);
        let decoded = decoder.process(&frame.data)?;
        if !decoded.is_empty() {
            assert!(decoded[..3]
                .iter()
                .zip([37u8, 79, 162])
                .all(|(a, b)| a.abs_diff(b) < 10));
            seen = true;
        }
    }
    assert!(seen);
    assert!(timeout(Duration::from_millis(200), frames.recv())
        .await
        .is_err());
    sender.shared.stop.cancel();
    worker.await??;
    Ok(())
}

struct Scene {
    bgra: Vec<u8>,
    stamps: Arc<Mutex<Vec<Instant>>>,
    size: (u32, u32),
}
impl Source for Scene {
    fn size(&self) -> (u32, u32) {
        self.size
    }
    fn next(&mut self) -> Result<win::CaptureState<'_>> {
        let mut times = self.stamps.lock().unwrap();
        let n = times.len();
        times.push(Instant::now());
        drop(times);
        let w = self.size.0 as usize;
        let h = self.size.1 as usize;
        let x = (n * 10) % (w - 384);
        for y in 0..h {
            let row = &mut self.bgra[y * w * 4..(y + 1) * w * 4];
            if y < 32 {
                for bit in 0..16 {
                    row[bit * 128..(bit + 1) * 128].fill(if n & (1 << bit) == 0 {
                        16
                    } else {
                        235
                    });
                }
            } else if (100..540).contains(&y) {
                row.fill(44);
                row[x * 4..(x + 360) * 4].fill(if (y + 4 * n) % 28 < 6 { 98 } else { 239 });
            } else if y > 600 {
                row[160..4 * (w - 60)].fill(if (y + 4 * n) % 48 < 8 { 44 } else { 122 });
            }
        }
        Ok(win::CaptureState::Frame(&self.bgra))
    }
}
fn pipe(host: bool, sid: Id, g: Id) -> Arc<Pipe> {
    Arc::new(Pipe {
        shared: Active::new(g, host, "motion".into(), sid),
        geometry: Default::default(),
        ready: Default::default(),
        latest: Default::default(),
        seen: Default::default(),
    })
}
fn percentile(v: &[f64], p: usize) -> f64 {
    let mut sorted = v.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[(sorted.len() * p).div_ceil(100) - 1]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "local H.264 motion benchmark with Windows Media Foundation"]
async fn moving_desktop() -> Result<()> {
    let a = Identity::new("viewer", Identity::generate()?)?;
    let b = Identity::new("screen", Identity::generate()?)?;
    let ea = a.endpoint(Ipv4Addr::LOCALHOST, 0)?;
    let eb = b.endpoint(Ipv4Addr::LOCALHOST, 0)?;
    let target = lan::Target {
        display: None,
        addr: eb.local_addr()?,
        cert: b.cert.clone(),
        key: b.key,
    };
    let g = nonce();
    let (client, server) = tokio::try_join!(lan::dial(&ea, &a, &target, Action::Open(g)), async {
        lan::accept(eb.accept().await.unwrap().await?, &b).await
    })?;
    let sid = client.claim.request;
    let sender = pipe(true, sid, g);
    let show = pipe(false, sid, g);
    let ((up, down), (video, input)) = tokio::try_join!(
        open_streams(&client.conn, false),
        open_streams(&server.conn, true)
    )?;
    let (source, frames) = mpsc::channel(1);
    let (keys, events) = mpsc::channel(256);
    let (sink, mut received) = mpsc::channel(256);
    let stamps = Arc::new(Mutex::new(Vec::new()));
    let log = stamps.clone();
    let host = sender.clone();
    let producer = tokio::task::spawn_blocking(move || {
        capture(host, source, |w, h| {
            Ok(Scene {
                size: (w as u32, h as u32),
                bgra: vec![255; (w * h * 4) as usize],
                stamps: log.clone(),
            })
        })
    });
    let seconds = std::env::var("LC_MOTION_SECONDS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(6)
        .clamp(2, 300);
    let measure = async {
        let mut samples = vec![];
        let mut intervals = vec![];
        let mut keys_ms = vec![];
        let mut begin = None;
        let mut previous = Instant::now();
        let mut last = None;
        let mut first = 0;
        let mut peak = Duration::ZERO;
        loop {
            let frame = show.latest.lock().unwrap().take();
            let Some(picture) = frame else {
                sleep(Duration::from_millis(1)).await;
                continue;
            };
            let at = Instant::now();
            let h = picture.header;
            ensure!(h.codec == Codec::H264, "Unexpected JPEG fallback");
            let base = 16 * h.width as usize * 4;
            let mark = (0..16).fold(0, |n, i| {
                n | (usize::from(picture.data[base + i * 128 + 64] > 128) << i)
            });
            let stamp = {
                let log = stamps.lock().unwrap();
                ensure!(
                    mark < log.len() && last.is_none_or(|p| mark > p),
                    "Corrupt or stale picture {mark}, prev {last:?}"
                );
                log[mark]
            };
            last = Some(mark);
            let age = at.duration_since(stamp).as_secs_f64() * 1000.;
            if mark < 15 {
                continue;
            }
            if begin.is_none() {
                begin = Some(at);
                previous = at;
                first = mark;
                continue;
            }
            samples.push(age);
            let interval = at - previous;
            peak = peak.max(interval);
            intervals.push(interval.as_secs_f64() * 1000.);
            previous = at;
            let e = Event {
                kind: 1,
                x: mark as i32,
                y: 4580,
                flags: 0,
                data: 0,
                revision: h.revision,
            };
            let start = Instant::now();
            keys.send(e).await?;
            assert_eq!(received.recv().await, Some(e));
            keys_ms.push(start.elapsed().as_secs_f64() * 1000.);
            let elapsed = (at - begin.unwrap()).as_secs_f64();
            if elapsed >= seconds as f64 {
                eprintln!("MOTION {}x{} H264 QUIC seconds={:.2} decoded_samples={} source_delta={} fps={:.2} frame_gap_ms_p50={:.2} p95={:.2} max={:.2} age_ms_p50={:.2} p95={:.2} input_transport_ms_p95={:.2}",
                    h.width,h.height,elapsed,samples.len(),mark-first,samples.len() as f64/elapsed,
                    percentile(&intervals,50),percentile(&intervals,95),peak.as_secs_f64()*1000.,
                    percentile(&samples,50),percentile(&samples,95),percentile(&keys_ms,95));
                ensure!(samples.len() >= 20);
                return Ok::<(), anyhow::Error>(());
            }
        }
    };
    let traffic = async {
        if std::env::var_os("LC_MOTION_COPY").is_some() {
            sleep(Duration::from_millis(1000)).await;
            clipboard::exercise(&show.shared, &sender.shared, &client.conn, &server.conn).await?;
        }
        Ok::<(), anyhow::Error>(())
    };
    let check = async { tokio::try_join!(measure, traffic).map(|_| ()) };
    let result = tokio::select! {
        result=timeout(Duration::from_secs(seconds+12),check)=>result?,
        result=host_stream(sender.clone(),video,input,sink,frames)=>{result?;bail!("Sender stopped early")},
        result=viewer(show.clone(),up,down,events)=>{result?;bail!("Viewer stopped early")},
    };
    sender.shared.stop.cancel();
    show.shared.stop.cancel();
    let _ = producer.await?;
    result
}
