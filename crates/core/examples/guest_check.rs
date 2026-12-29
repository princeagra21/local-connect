#![windows_subsystem = "windows"]
// Developer-only one-shot test of guest-to-host transport. The destination
// must be a specified on-link IPv4 peer on a Hyper-V interface. No listener,
// pairing, desktop access, grants, clipboard access or persistent storage.
use anyhow::{anyhow, ensure, Result};
use lc_lan as lan;
use lc_protocol::{nonce, normalize, Action, Answer, Status};
use std::{net::Ipv4Addr, time::Duration};
use tokio::time::timeout;
async fn check() -> Result<String> {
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
    let mut log = String::from("Hyper-V guest to host\nNo remote access requested.\n");
    let a = lan::Identity::new("VM transport test", lan::Identity::generate()?)?;
    let ep = quinn::Endpoint::client((path.ip, 0).into())?;
    for (label, addr) in [("LAN lookup", None), ("Direct IP", Some(peer))] {
        let candidates = lan::lookup(path.ip, path.prefix, &id, addr).await?;
        lan::validate_targets(&candidates, None)?;
        let Some(t) = candidates.iter().find(|v| v.addr.ip() == peer) else {
            log += &format!("\n{label} • no response");
            continue;
        };
        log += &format!("\n{label} • found host");
        let r = timeout(Duration::from_secs(3), async {
            let mut link = lan::dial(&ep, &a, t, Action::Probe(nonce())).await?;
            link.answer().await
        })
        .await;
        if let Ok(Ok(ans)) = r {
            ensure!(
                matches!(ans, Answer::State(Status::Revoked)),
                "Unexpected grant result"
            );
            log += "\n  PASS • TLS verified, unapproved access refused";
        } else {
            log += "\n  FAIL • authenticated request did not complete"
        }
    }
    Ok(log)
}
#[tokio::main]
async fn main() {
    let result = check().await.unwrap_or_else(|e| e.to_string());
    let text: Vec<u16> = result.encode_utf16().chain([0]).collect();
    let title: Vec<u16> = "Local Connect • Link check"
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
