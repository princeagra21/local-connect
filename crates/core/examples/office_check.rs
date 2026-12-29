//! User-initiated Local Connect discovery on physical Ethernet and Wi-Fi.
//! No paired database, real desktop, non-app service lookup or port sweep.
use anyhow::{ensure, Result};
use lc_lan::{Identity, Target};
use lc_protocol::{Action, Answer, Status};
use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent};
use std::{collections::HashSet, net::Ipv4Addr, time::Duration};

// A second, unregistered browser checks for the running app's own DNS-SD
// advertisement. The actual pairing UI must always filter this PC out.
async fn local_announcement(ip: Ipv4Addr) -> Result<bool> {
    let daemon = ServiceDaemon::new()?;
    daemon.disable_interface(IfKind::All)?;
    daemon.enable_interface(IfKind::Addr(ip.into()))?;
    let events = daemon.browse(lc_lan::SERVICE)?;
    let seen = tokio::time::timeout(Duration::from_millis(3700), async {
        while let Ok(event) = events.recv_async().await {
            if let ServiceEvent::ServiceResolved(s) = event {
                if s.get_addresses_v4().contains(&ip)
                    && s.get_property_val_str("id")
                        .is_some_and(|id| lc_protocol::normalize(id).is_ok())
                    && s.get_property_val_str("c0").is_some()
                {
                    return true;
                }
            }
        }
        false
    })
    .await
    .unwrap_or(false);
    let _ = daemon.shutdown();
    Ok(seen)
}

// Observe the local copy of our own app's multicast/broadcast request. A
// local echo is useful for diagnosing interface selection, not router delivery.
async fn discover(ip: Ipv4Addr, prefix: u32) -> Result<Vec<Target>> {
    let socket = tokio::net::UdpSocket::bind((ip, 47182)).await;
    let Ok(socket) = socket else {
        println!("Local delivery check skipped. UDP 47182 is already in use or unavailable.");
        println!(
            "Local app visible to a second mDNS browser: {}",
            local_announcement(ip).await?
        );
        return lc_lan::nearby(ip, prefix, None).await;
    };
    let joined = socket
        .join_multicast_v4(Ipv4Addr::new(239, 255, 71, 82), ip)
        .is_ok();
    let probe = async {
        let mut data = [0; 641];
        loop {
            let (n, src) = socket.recv_from(&mut data).await?;
            if src.ip() == ip && n == 640 && &data[..8] == b"LCFIND01" {
                return Ok::<_, std::io::Error>(());
            }
        }
    };
    let (result, echo) = tokio::join!(
        lc_lan::nearby(ip, prefix, None),
        tokio::time::timeout(Duration::from_millis(1800), probe)
    );
    println!(
        "Joined discovery group: {joined}. Local discovery packet received: {}",
        matches!(echo, Ok(Ok(())))
    );
    result
}

// Use two disposable endpoints at the PC's physical address. Only the local
// client socket is accepted. No desktop is attached or approval granted.
async fn check_transport(ip: Ipv4Addr) -> Result<()> {
    let viewer = Identity::new("Test sender", Identity::generate()?)?;
    let receiver = Identity::new("Test receiver", Identity::generate()?)?;
    let client = quinn::Endpoint::client((ip, 0).into())?;
    let server = receiver.endpoint(ip, 0)?;
    let target = Target {
        display: None,
        addr: server.local_addr()?,
        cert: receiver.cert.clone(),
        key: receiver.key,
    };
    let expected = client.local_addr()?;
    let (mut request, mut received) = tokio::try_join!(
        lc_lan::dial(&client, &viewer, &target, Action::Pair),
        async {
            let incoming = server
                .accept()
                .await
                .ok_or_else(|| anyhow::anyhow!("Local endpoint closed"))?;
            ensure!(incoming.remote_address() == expected);
            lc_lan::accept(incoming.await?, &receiver).await
        }
    )?;
    ensure!(received.claim.key == viewer.key && received.code()? == request.code()?);
    received.reply(Answer::State(Status::Denied)).await?;
    ensure!(matches!(
        request.answer().await?,
        Answer::State(Status::Denied)
    ));
    println!("PASS  Two local endpoints bound to {}. Matching code and denial over QUIC. No remote network hop.",ip);
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let adapters = lc_windows::networks();
    let own: HashSet<_> = adapters
        .iter()
        .map(|a| std::net::IpAddr::V4(a.ip))
        .collect();
    let mut count = 0;
    for a in adapters
        .iter()
        .filter(|a| matches!(a.kind, "Ethernet" | "Wi-Fi"))
    {
        count += 1;
        println!(
            "{} /{}  profile={}  automatic_listener={}",
            a.kind, a.prefix, a.profile, a.automatic
        );
        println!(
            "UDP rule hint for this diagnostic executable: {}",
            lc_windows::rule_hint(a.profile, 47181)
        );
        let peers = discover(a.ip, a.prefix).await?;
        let distinct: HashSet<_> = peers
            .iter()
            .filter(|p| !own.contains(&p.addr.ip()))
            .map(|p| p.key)
            .collect();
        println!(
            "Remote Local Connect identities seen via mDNS or app discovery: {}",
            distinct.len()
        );
        tokio::time::timeout(Duration::from_secs(5), check_transport(a.ip)).await??;
    }
    ensure!(count > 0, "No supported physical IPv4 LAN is up");
    Ok(())
}
