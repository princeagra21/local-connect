use super::*;

use lc_lan as lan;
use quinn::{Connection, RecvStream, SendStream};
use ring::digest::{Context, SHA256};
use std::{
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path},
    sync::atomic::AtomicBool,
};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncWriteExt},
    time::{sleep, timeout},
};
use win::Copied;

const OFFER_LIMIT: usize = MAX_TEXT + 4096;
const CLIP_WAIT: Duration = Duration::from_millis(1200);
struct Busy<'a>(&'a AtomicBool);
impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release)
    }
}
fn busy(flag: &AtomicBool) -> Busy<'_> {
    flag.store(true, Ordering::Release);
    Busy(flag)
}
fn regular(p: &Path) -> Result<(FileMeta, File)> {
    use std::path::Prefix;
    let mut components = p.components();
    let drive = match components.next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => win::local_drive(letter),
            _ => false,
        },
        _ => false,
    };
    ensure!(drive && p.is_absolute(), "Copy files from a local drive.");
    ensure!(
        components.all(|c| matches!(c, Component::Normal(_) | Component::RootDir)),
        "Select files directly in Explorer."
    );
    let name = p
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow!("Invalid file name."))?
        .to_string();
    validate_files(&[FileMeta {
        name: name.clone(),
        size: 0,
    }])?;
    for parent in p.ancestors().skip(1) {
        ensure!(
            parent.symlink_metadata()?.file_attributes() & 0x400 == 0,
            "Copy regular files outside linked folders."
        )
    }
    let meta = p.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.file_attributes() & 0x400 == 0,
        "Select regular files in Explorer."
    );
    let file = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .custom_flags(0x00200000)
        .open(p)
        .map_err(|_| anyhow!("Cannot read file. Close it and copy again."))?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.file_attributes() & 0x400 == 0,
        "Only regular files can be copied."
    );
    Ok((
        FileMeta {
            name,
            size: meta.len(),
        },
        File::from_std(file),
    ))
}
struct Stage {
    folder: PathBuf,
    paths: Vec<PathBuf>,
    owned: Option<u32>,
}
impl Stage {
    fn expired(&mut self) -> bool {
        let (Some(seq), Some(first)) = (&mut self.owned, self.paths.first()) else {
            return false;
        };
        *seq != win::sequence() && !win::drop_live(seq, first)
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        if let Some(seq) = self.owned {
            let _ = win::publish(seq, &Copied::Ignore);
        }
        for path in &self.paths {
            let _ = std::fs::remove_file(path);
        }
        let _ = std::fs::remove_dir(&self.folder);
    }
}
fn check(a: &Active, epoch: u64, clip: u32) -> Result<()> {
    ensure!(
        !a.stop.is_cancelled()
            && a.progress.generation.load(Ordering::SeqCst) == epoch
            && win::sequence() == clip,
        "Copy cancelled."
    );
    Ok(())
}
pub(super) async fn outbound(
    a: &Active,
    conn: &Connection,
    clip: u32,
    sequence: u64,
    copy: Copied,
) -> Result<()> {
    let p = &a.progress;
    let epoch = p.generation.load(Ordering::SeqCst);
    let _sending = busy(&p.sending);
    let mut files = vec![];
    let mut total = 0;
    let content = match copy {
        Copied::Text(text) => Content::Text(text),
        Copied::Paths(paths) => {
            p.transfer(0, 0);
            let mut metas = vec![];
            for path in paths {
                check(a, epoch, clip)?;
                let (meta, file) = tokio::task::spawn_blocking(move || regular(&path)).await??;
                files.push((meta.size, file));
                metas.push(meta);
            }
            total = validate_files(&metas)?;
            Content::Files(metas)
        }
        _ => return Ok(()),
    };
    let (mut tx, mut ack) = conn.open_bi().await?;
    tx.set_priority(-10)?;
    let offer = Clipboard {
        session: a.session,
        sequence,
        content,
    };
    check(a, epoch, clip)?;
    lan::bytes(&mut tx, &encode(&offer, OFFER_LIMIT)?, OFFER_LIMIT).await?;
    let mut done = 0;
    let mut buf = vec![0; CHUNK];
    let file_count = files.len();
    for (size, mut f) in files {
        let mut remaining = size;
        let mut hash = Context::new(&SHA256);
        while remaining > 0 {
            check(a, epoch, clip)?;
            let chunk = &mut buf[..remaining.min(CHUNK as u64) as usize];
            f.read_exact(chunk).await?;
            hash.update(chunk);
            timeout(Duration::from_secs(8), tx.write_all(chunk)).await??;
            remaining -= chunk.len() as u64;
            done += chunk.len() as u64;
            p.transfer(done, total);
        }
        tx.write_all(hash.finish().as_ref()).await?;
    }
    tx.finish()?;
    ensure!(
        timeout(Duration::from_secs(10), lan::recv::<u64>(&mut ack)).await?? == sequence,
        "Transfer unconfirmed. Copy again."
    );
    p.copied(true, file_count);
    if file_count > 0 {
        p.message("Files ready. Paste in Explorer.")
    }
    Ok(())
}
async fn read_generation(cur: u32) -> Result<(u32, Copied)> {
    let since = Instant::now();
    loop {
        let reading = tokio::task::spawn_blocking(move || win::read(cur)).await??;
        if !matches!(reading.1, Copied::Retry) {
            return Ok(reading);
        }
        ensure!(since.elapsed() < CLIP_WAIT, "Clipboard busy. Copy again.");
        sleep(Duration::from_millis(20)).await;
    }
}
async fn send_changes(a: &Active, conn: &Connection, mut prev: u32) -> Result<()> {
    let p = &a.progress;
    let mut seq = 0;
    p.clipboard_sent.store(prev as u64, Ordering::Release);
    loop {
        sleep(Duration::from_millis(65)).await;
        let cur = win::sequence();
        if cur == 0 || cur == prev {
            continue;
        }
        let mut observed = cur;
        let result = match read_generation(cur).await {
            Ok((_, Copied::Ignore)) => Ok(()),
            Ok((rendered, copy)) => {
                observed = rendered;
                seq += 1;
                outbound(a, conn, rendered, seq, copy).await
            }
            Err(e) => Err(e),
        };
        p.copy_failed.store(result.is_err(), Ordering::Release);
        if let Err(e) = result {
            // Keep native errors and file paths out of session overlays.
            if let Some(msg) = e.downcast_ref::<&'static str>() {
                p.message(msg);
            } else {
                p.message("Copy interrupted. Check the other PC and retry.");
            }
        }
        prev = observed;
        p.clipboard_sent.store(observed as u64, Ordering::Release);
    }
}
async fn publish_ready(
    a: &Active,
    epoch: u64,
    clip: u32,
    copy: &Copied,
    mut publish: impl FnMut(u32, &Copied) -> Result<Option<u32>>,
) -> Result<u32> {
    let since = Instant::now();
    loop {
        check(a, epoch, clip)?;
        if let Some(seq) = publish(clip, copy)? {
            return Ok(seq);
        }
        ensure!(since.elapsed() < CLIP_WAIT, "Clipboard busy. Copy again.");
        sleep(Duration::from_millis(20)).await;
    }
}
async fn receive_offer(
    a: &Active,
    folder: &Path,
    mut ack: SendStream,
    mut rx: RecvStream,
    seq: &mut u64,
    stage: &mut Option<Stage>,
    publish: impl FnMut(u32, &Copied) -> Result<Option<u32>>,
) -> Result<()> {
    let p = &a.progress;
    let epoch = p.generation.load(Ordering::SeqCst);
    let clip = win::sequence();
    let _receiving = busy(&p.receiving);
    let offer: Clipboard = decode(
        &timeout(
            Duration::from_secs(5),
            lan::read_bytes(&mut rx, OFFER_LIMIT),
        )
        .await??,
        OFFER_LIMIT,
    )?;
    ensure!(
        offer.session == a.session && offer.sequence > *seq && !p.sending.load(Ordering::Acquire),
        "Another copy is active. Copy again."
    );
    *seq = offer.sequence;
    let mut temp = None;
    let copy = match offer.content {
        Content::Text(t) => {
            ensure!(t.len() <= MAX_TEXT && !t.contains('\0'));
            Copied::Text(t)
        }
        Content::Files(files) => {
            let total = validate_files(&files)?;
            p.transfer(0, total);
            let mut done = 0;
            let dir = folder.join(format!("copy-{}", token(nonce())));
            std::fs::create_dir(&dir)?;
            let mut staging = Stage {
                folder: dir,
                paths: vec![],
                owned: None,
            };
            let mut buf = vec![0; CHUNK];
            for meta in files {
                let path = staging.folder.join(meta.name);
                ensure!(
                    path.parent() == Some(staging.folder.as_path()),
                    "Invalid file name."
                );
                let mut f = File::from_std(
                    std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .share_mode(0)
                        .open(&path)?,
                );
                staging.paths.push(path);
                let mut remaining = meta.size;
                let mut hash = Context::new(&SHA256);
                while remaining > 0 {
                    check(a, epoch, clip)?;
                    let chunk = &mut buf[..remaining.min(CHUNK as u64) as usize];
                    timeout(Duration::from_secs(8), rx.read_exact(chunk)).await??;
                    hash.update(chunk);
                    f.write_all(chunk).await?;
                    remaining -= chunk.len() as u64;
                    done += chunk.len() as u64;
                    p.transfer(done, total);
                }
                f.flush().await?;
                let mut digest = [0; 32];
                timeout(Duration::from_secs(8), rx.read_exact(&mut digest)).await??;
                ensure!(
                    hash.finish().as_ref() == digest && f.metadata().await?.len() == meta.size,
                    "File verification failed."
                );
            }
            let paths = staging.paths.clone();
            temp = Some(staging);
            Copied::Paths(paths)
        }
    };
    ensure!(
        timeout(Duration::from_secs(2), rx.read(&mut [0]))
            .await??
            .is_none(),
        "File verification failed."
    );
    let written = publish_ready(a, epoch, clip, &copy, publish).await?;
    p.copied(false, temp.as_ref().map_or(0, |s| s.paths.len()));
    if let Some(data) = &mut temp {
        data.owned = Some(written);
        p.message("Files ready. Paste in Explorer.")
    }
    *stage = temp;
    lan::send(&mut ack, seq).await?;
    ack.finish()?;
    Ok(())
}
async fn receive_changes(a: &Active, conn: &Connection, folder: &Path) -> Result<()> {
    let mut stage: Option<Stage> = None;
    let mut seq = 0;
    loop {
        tokio::select! {
            r=conn.accept_bi()=>{
                let (tx,rx)=r?;
                if let Err(e) = receive_offer(a,folder,tx,rx,&mut seq,&mut stage,win::publish).await {
                    a.progress.message(e.downcast_ref::<&'static str>().copied()
                        .unwrap_or("Copy interrupted. Check free space and retry."));
                }
            }
            _=sleep(Duration::from_millis(300))=>{
                if stage.as_mut().is_some_and(Stage::expired) { stage = None; }
            }
        }
    }
}
pub(super) async fn bridge(a: &Active, conn: &Connection, folder: &Path) -> Result<()> {
    let prev = win::sequence();
    tokio::select! {r=send_changes(a,conn,prev)=>r,r=receive_changes(a,conn,folder)=>r}
}
// Exercise both directions with the real clipboard streams but publish into
// a test assertion, never into the Windows clipboard of a developer.
#[cfg(test)]
pub(super) async fn exercise(
    a: &Active,
    b: &Active,
    left: &Connection,
    right: &Connection,
) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let sample = temp.path().join("परीक्षण 012.bin");
    let data = (0..=255u8)
        .cycle()
        .take(4 * 1024 * 1024 + 17)
        .collect::<Vec<_>>();
    std::fs::write(&sample, &data)?;
    for (source, dest, sender, receiver) in [(a, b, left, right), (b, a, right, left)] {
        let mut last = 0;
        let mut stage = None;
        let s = if source.host {
            "PC नमस्ते\r\n012 📌"
        } else {
            "VM नमस्ते\r\n012 📌"
        };
        for (n, payload) in [Copied::Text(s.into()), Copied::Paths(vec![sample.clone()])]
            .into_iter()
            .enumerate()
        {
            let send = outbound(source, sender, win::sequence(), (n + 1) as u64, payload);
            let receive = async {
                let (tx, rx) = receiver.accept_bi().await?;
                receive_offer(
                    dest,
                    temp.path(),
                    tx,
                    rx,
                    &mut last,
                    &mut stage,
                    |_, content| {
                        match (n, content) {
                            (0, Copied::Text(t)) => assert_eq!(t, s),
                            (1, Copied::Paths(paths)) => {
                                assert_eq!(paths.len(), 1);
                                assert_eq!(paths[0].file_name(), sample.file_name());
                                ensure!(std::fs::read(&paths[0])? == data);
                            }
                            _ => anyhow::bail!("Unexpected test clipboard payload"),
                        }
                        Ok(Some(0))
                    },
                )
                .await
            };
            let result = tokio::try_join!(send, receive);
            if let Some(value) = stage.as_mut() {
                value.owned = None;
            }
            result?;
        }
        drop(stage);
        assert_eq!(std::fs::read_dir(temp.path())?.count(), 1);
    }
    eprintln!(
        "Verified both directions during video: Unicode text, filenames and {} bytes per file",
        data.len()
    );
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn files_over_quic() -> Result<()> {
        use lc_lan::{Identity, Target};
        use std::net::Ipv4Addr;
        let temp = tempfile::tempdir()?;
        let a = Identity::new("A", Identity::generate()?)?;
        let b = Identity::new("B", Identity::generate()?)?;
        let ea = a.endpoint(Ipv4Addr::LOCALHOST, 0)?;
        let eb = b.endpoint(Ipv4Addr::LOCALHOST, 0)?;
        let target = Target {
            display: None,
            addr: eb.local_addr()?,
            cert: b.cert.clone(),
            key: b.key,
        };
        let (client, server) =
            tokio::join!(lan::dial(&ea, &a, &target, Action::Open(nonce())), async {
                lan::accept(eb.accept().await.unwrap().await?, &b).await
            });
        let (client, server) = (client?, server?);
        let sender = Active::new(nonce(), false, "A".into(), client.claim.request);
        let receiver = Active::new(sender.grant, true, "B".into(), client.claim.request);
        let one = temp.path().join("हिन्दी.txt");
        let two = temp.path().join("second.bin");
        std::fs::write(&one, "A\r\nहिन्दी")?;
        std::fs::write(
            &two,
            (0..=255u8).cycle().take(CHUNK * 3 + 7).collect::<Vec<u8>>(),
        )?;
        let empty = temp.path().join("empty.bin");
        std::fs::write(&empty, b"")?;
        let files = vec![one, two, empty];
        let mut last = 0;
        let send = outbound(
            &sender,
            &client.conn,
            win::sequence(),
            1,
            Copied::Paths(files.clone()),
        );
        let receive = async {
            let (tx, rx) = server.conn.accept_bi().await?;
            let mut stage = None;
            let mut attempts = 0;
            receive_offer(
                &receiver,
                temp.path(),
                tx,
                rx,
                &mut last,
                &mut stage,
                |_, data| {
                    let Copied::Paths(paths) = data else { panic!() };
                    assert_eq!(paths.len(), 3);
                    for (i, path) in paths.iter().enumerate() {
                        assert_eq!(files[i].file_name(), path.file_name());
                        assert_eq!(std::fs::read(path)?, std::fs::read(&files[i])?);
                    }
                    attempts += 1;
                    Ok((attempts == 3).then_some(0))
                },
            )
            .await?;
            if let Some(mut files) = stage {
                files.owned = None;
            }
            assert_eq!(attempts, 3);
            Ok::<(), anyhow::Error>(())
        };
        timeout(Duration::from_secs(4), async {
            tokio::try_join!(send, receive)
        })
        .await??;
        assert_eq!(std::fs::read_dir(temp.path())?.count(), 3);
        Ok(())
    }
    #[tokio::test]
    async fn busy_clipboard_stops_on_cancel_or_replacement() {
        let active = Active::new(nonce(), true, "A".into(), nonce());
        let copy = Copied::Text("fixture".into());
        let seq = win::sequence();
        let mut attempts = 0;
        let result = publish_ready(&active, 0, seq, &copy, |_, _| {
            attempts += 1;
            active.progress.cancel();
            Ok(None)
        })
        .await;
        assert!(result.is_err());
        assert_eq!(attempts, 1);
        let stale = win::sequence().wrapping_sub(1);
        let result = publish_ready(&active, 1, stale, &copy, |_, _| {
            panic!("Cannot replace a newer clipboard")
        })
        .await;
        assert!(result.is_err());
    }
    #[test]
    fn handles() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("demo.txt");
        std::fs::write(&path, b"hello").unwrap();
        assert_eq!(regular(&path).unwrap().0.size, 5);
        assert_eq!(regular(&path.canonicalize().unwrap()).unwrap().0.size, 5);
        assert!(regular(dir.path()).is_err());
        assert!(regular(Path::new(r"\\server\x\test.txt")).is_err());
    }
    #[test]
    fn cleanup_only_owned() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("partial");
        let b = dir.path().join("other");
        std::fs::write(&a, b"").unwrap();
        std::fs::write(&b, b"").unwrap();
        drop(Stage {
            folder: dir.path().into(),
            paths: vec![a.clone()],
            owned: None,
        });
        assert!(!a.exists() && b.exists());
    }
}
