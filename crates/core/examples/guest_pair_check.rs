#![windows_subsystem = "windows"]
// Disposable integration test. No Windows capture, viewer, input, clipboard or database.
// Only an on-link test PC may receive replies. This test cannot issue or accept grants.
use anyhow::{anyhow, ensure, Result};
use lc_lan as lan;
use lc_protocol::{normalize, Action, Answer, Status};
use std::{net::Ipv4Addr, time::Duration};
use tokio::time::timeout;

fn message(msg: &str) {
    let text: Vec<u16> = msg.encode_utf16().chain([0]).collect();
    let title: Vec<u16> = "Local Connect • Pairing test"
        .encode_utf16()
        .chain([0])
        .collect();
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(hwnd: usize, text: *const u16, title: *const u16, style: u32) -> i32;
    }
    unsafe {
        MessageBoxW(0, text.as_ptr(), title.as_ptr(), 0x40);
    }
}
async fn check() -> Result<()> {
    let peer: Ipv4Addr = option_env!("LC_TEST_IP")
        .ok_or_else(|| anyhow!("Set LC_TEST_IP at build time."))?
        .parse()?;
    let id = normalize(
        option_env!("LC_TEST_ID").ok_or_else(|| anyhow!("Set LC_TEST_ID at build time."))?,
    )?;
    let path = lc_windows::networks()
        .into_iter()
        .find(|a| a.kind == "Hyper-V" && lan::on_link(a.ip, a.prefix, (peer, 47182).into()))
        .ok_or_else(|| anyhow!("No matching Hyper-V network."))?;
    ensure!(lc_windows::unlocked(), "Guest session is locked.");
    let me = std::sync::Arc::new(lan::Identity::new(
        "VM link test (do not approve)",
        lan::Identity::generate()?,
    )?);
    let ep = me.endpoint(path.ip, 47181)?;
    let responder = lan::respond_scoped(
        &me,
        path.ip,
        path.prefix,
        ep.local_addr()?.port(),
        Some(peer),
    )?;
    let test_ep = ep.clone();
    let test_id = me.clone();
    let task = tokio::spawn(async move {
        while let Some(incoming) = test_ep.accept().await {
            if incoming.remote_address().ip() != peer {
                incoming.ignore();
                continue;
            }
            let id = test_id.clone();
            tokio::spawn(async move {
                let _ = timeout(Duration::from_secs(6), async {
                    let mut link = lan::accept(incoming.await?, &id).await?;
                    if matches!(link.claim.action, Action::Probe(_)) {
                        link.reply(Answer::State(Status::Revoked)).await?;
                        link.finish().await;
                    }
                    Ok::<(), anyhow::Error>(())
                })
                .await;
            });
        }
    });
    let list = lan::lookup(path.ip, path.prefix, &id, Some(peer)).await?;
    lan::validate_targets(&list, None)?;
    let t = list
        .first()
        .ok_or_else(|| anyhow!("Host did not answer."))?;
    let (mut link, ans) = timeout(Duration::from_secs(5), async {
        let mut link = lan::dial(&ep, &me, t, Action::Pair).await?;
        let reply = link.answer().await?;
        Ok::<_, anyhow::Error>((link, reply))
    })
    .await??;
    ensure!(
        matches!(ans, Answer::Verify(_)),
        "Host not ready for a pairing request."
    );
    let msg=format!("Test only. Do not approve this request.\nNo control or access can be granted.\n\nMatching code   {}\nTemporary probe ID   {}\n\nThe handshake closes in 45 seconds.\nClose this message when verification is finished.",link.code()?,me.id());
    let dialog = tokio::task::spawn_blocking(move || message(&msg));
    tokio::select! {_=tokio::time::sleep(Duration::from_secs(45))=>{},_=link.answer()=>{}}
    link.conn.close(0u32.into(), b"test complete");
    let _ = timeout(Duration::from_secs(45), dialog).await;
    task.abort();
    responder.abort();
    ep.close(0u32.into(), b"done");
    Ok(())
}
#[tokio::main]
async fn main() {
    if let Err(e) = check().await {
        message(&e.to_string());
    }
}
