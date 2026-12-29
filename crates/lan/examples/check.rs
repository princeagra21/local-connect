//! Connectivity test for one known Local Connect installation on the same LAN.
//! No grant, pairing request, input, clipboard or desktop capture.
use anyhow::{ensure, Result};
use lc_lan as lan;
use lc_protocol::{nonce, normalize, Action, Answer, Status};
use std::{net::Ipv4Addr, time::Duration};
use tokio::time::timeout;
#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    ensure!(
        args.len() == 4,
        "Usage: check LOCAL_IP PREFIX PEER_IP PEER_ID"
    );
    let ip: Ipv4Addr = args[0].parse()?;
    let bits: u32 = args[1].parse()?;
    let peer: Ipv4Addr = args[2].parse()?;
    let id = normalize(&args[3])?;
    ensure!(
        lan::on_link(ip, bits, (peer, 47182).into()),
        "Choose an on-link private IPv4 address"
    );
    let a = lan::Identity::new("Connection check", lan::Identity::generate()?)?;
    let ep = quinn::Endpoint::client((ip, 0).into())?;
    for (label, addr) in [("LAN broadcast", None), ("Direct IP", Some(peer))] {
        let targets = lan::lookup(ip, bits, &id, addr).await?;
        lan::validate_targets(&targets, None)?;
        let Some(t) = targets.iter().find(|t| t.addr.ip() == peer) else {
            println!("{label}: no matching response");
            continue;
        };
        println!("{label}: received matching discovery reply");
        let response = timeout(Duration::from_secs(3), async {
            let mut link = lan::dial(&ep, &a, t, Action::Probe(nonce())).await?;
            link.answer().await
        })
        .await;
        match response {
            Ok(Ok(Answer::State(Status::Revoked))) => {
                println!("{label}: QUIC/TLS authenticated and unknown grant correctly rejected")
            }
            Ok(Ok(_)) => anyhow::bail!("Unexpected status from a peer with no matching grant"),
            Ok(Err(e)) => println!("{label}: transport error {e}"),
            Err(_) => println!("{label}: handshake timed out"),
        }
    }
    Ok(())
}
