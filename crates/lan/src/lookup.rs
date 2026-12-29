// ID-specific lookup alongside mDNS. Enabled adapters use both local
// multicast and directed broadcast. A direct address always stays unicast.
// Replies are discovery hints. They cannot substitute for TLS or consent.
use super::*;
use tokio::net::UdpSocket;
use tokio::time::{timeout_at, Instant};
const PORT: u16 = 47182;
const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 71, 82);
const SIZE: usize = 640;
const REQUEST: &[u8; 8] = b"LCLOOK01";
const BROWSE: &[u8; 8] = b"LCFIND01";
const RESPONSE: &[u8; 8] = b"LCINFO01";
const NAME: &[u8; 8] = b"LCNAME01";
fn question(challenge: Id) -> [u8; SIZE] {
    let mut buf = [0; SIZE];
    buf[..8].copy_from_slice(BROWSE);
    buf[20..36].copy_from_slice(&challenge);
    buf[36..44].copy_from_slice(NAME);
    buf
}
fn request(id: &str, challenge: Id) -> Result<[u8; SIZE]> {
    ensure!(normalize(id)? == id);
    let mut buf = [0; SIZE];
    buf[..8].copy_from_slice(REQUEST);
    buf[8..20].copy_from_slice(id.as_bytes());
    buf[20..36].copy_from_slice(&challenge);
    Ok(buf)
}
fn respond_to(buf: &mut [u8], id: &str, cert: &[u8], port: u16, name: &str) -> bool {
    if buf.len() != SIZE || cert.len() > SIZE - 40 || id.len() != 12 {
        return false;
    }
    let named = &buf[..8] == BROWSE && &buf[36..44] == NAME;
    if &buf[..8] == BROWSE && buf[8..20] == [0; 12] {
        buf[8..20].copy_from_slice(id.as_bytes());
    } else if &buf[..8] != REQUEST || &buf[8..20] != id.as_bytes() {
        return false;
    }
    buf[..8].copy_from_slice(RESPONSE);
    buf[36..38].copy_from_slice(&port.to_be_bytes());
    buf[38..40].copy_from_slice(&(cert.len() as u16).to_be_bytes());
    buf[40..40 + cert.len()].copy_from_slice(cert);
    buf[40 + cert.len()..].fill(0);
    // Optional extension in the previous zero padding. Older apps can still
    // read the ID, certificate and endpoint. Never echo arbitrary input.
    let start = 40 + cert.len();
    if named && name.len() <= 255 && start + 9 + name.len() <= SIZE {
        buf[start..start + 8].copy_from_slice(NAME);
        buf[start + 8] = name.len() as u8;
        buf[start + 9..start + 9 + name.len()].copy_from_slice(name.as_bytes());
    }
    true
}
fn display_name(rest: &[u8]) -> Option<String> {
    let rest = rest.strip_prefix(NAME)?;
    let len = usize::from(*rest.first()?);
    label(std::str::from_utf8(rest.get(1..1 + len)?).ok()?).ok()
}
fn parse(buf: &[u8], query: &[u8], addr: SocketAddr) -> Option<Target> {
    if buf.len() != SIZE
        || &buf[..8] != RESPONSE
        || query.len() != SIZE
        || buf[20..36] != query[20..36]
        || (&query[..8] != BROWSE && (&query[..8] != REQUEST || buf[8..20] != query[8..20]))
        || addr.port() != PORT
    {
        return None;
    }
    let port = u16::from_be_bytes(buf[36..38].try_into().ok()?);
    let len = u16::from_be_bytes(buf[38..40].try_into().ok()?) as usize;
    let cert = buf.get(40..40 + len)?.to_vec();
    let key = cert_key(&cert).ok()?;
    if port < 1024 || public_id(&key).as_bytes() != &buf[8..20] {
        return None;
    }
    Some(Target {
        display: display_name(&buf[40 + len..]),
        key,
        cert,
        addr: SocketAddr::new(addr.ip(), port),
    })
}
pub fn respond(
    me: &Identity,
    ip: Ipv4Addr,
    prefix: u32,
    port: u16,
) -> Result<tokio::task::JoinHandle<()>> {
    respond_scoped(me, ip, prefix, port, None)
}

pub fn respond_scoped(
    me: &Identity,
    ip: Ipv4Addr,
    prefix: u32,
    port: u16,
    allowed: Option<Ipv4Addr>,
) -> Result<tokio::task::JoinHandle<()>> {
    let socket = std::net::UdpSocket::bind((ip, PORT))?;
    if allowed.is_none() {
        // Some VLANs and virtual switches lack multicast. Keep direct
        // and broadcast replies available even if joining a group fails.
        let _ = socket.join_multicast_v4(&GROUP, &ip);
    }
    socket.set_nonblocking(true)?;
    let sock = UdpSocket::from_std(socket)?;
    let cert = me.cert.clone();
    let id = me.id();
    let name = me.name.clone();
    Ok(tokio::spawn(async move {
        let mut buf = [0; SIZE + 1];
        let mut count = 0;
        let mut start = Instant::now();
        loop {
            let (n, addr) = match sock.recv_from(&mut buf).await {
                Ok(r) => r,
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            };
            if start.elapsed() >= Duration::from_secs(1) {
                count = 0;
                start = Instant::now()
            }
            if count < 32
                && allowed.is_none_or(|v| v == addr.ip())
                && (allowed.is_none() || buf.get(..8) == Some(REQUEST))
                && on_link(ip, prefix, addr)
                && respond_to(&mut buf[..n], &id, &cert, port, &name)
            {
                count += 1;
                let _ = sock.send_to(&buf[..n], addr).await;
            }
        }
    }))
}
fn destinations(ip: Ipv4Addr, prefix: u32, direct: Option<Ipv4Addr>) -> Result<Vec<Ipv4Addr>> {
    ensure!(ip.is_private() && (8..=30).contains(&prefix));
    if let Some(v) = direct {
        ensure!(
            on_link(ip, prefix, (v, PORT).into()),
            "That IP is outside this local subnet."
        );
        Ok(vec![v])
    } else {
        Ok(vec![
            Ipv4Addr::from(u32::from(ip) | (u32::MAX >> prefix)),
            GROUP,
        ])
    }
}

fn multicast_interface(sock: &UdpSocket, ip: Ipv4Addr) -> std::io::Result<()> {
    sock.set_multicast_ttl_v4(1)?;
    socket2::SockRef::from(sock).set_multicast_if_v4(&ip)
}
pub async fn lookup(
    ip: Ipv4Addr,
    prefix: u32,
    id: &str,
    direct: Option<Ipv4Addr>,
) -> Result<Vec<Target>> {
    exchange(ip, prefix, Some(id), direct, &[]).await
}
pub async fn browse(ip: Ipv4Addr, prefix: u32) -> Result<Vec<Target>> {
    exchange(ip, prefix, None, None, &[]).await
}
/// Repeat the app's own discovery question directly to neighbors already
/// reported by Windows. Some access points suppress broadcast and multicast.
pub async fn browse_neighbors(
    ip: Ipv4Addr,
    prefix: u32,
    neighbors: &[Ipv4Addr],
) -> Result<Vec<Target>> {
    exchange(ip, prefix, None, None, neighbors).await
}
// Ask a single user-supplied, on-link address for its Local Connect identity.
// This has no broadcast fallback and never requests control.
pub async fn browse_at(ip: Ipv4Addr, prefix: u32, peer: Ipv4Addr) -> Result<Vec<Target>> {
    exchange(ip, prefix, None, Some(peer), &[]).await
}
async fn exchange(
    ip: Ipv4Addr,
    prefix: u32,
    id: Option<&str>,
    direct: Option<Ipv4Addr>,
    neighbors: &[Ipv4Addr],
) -> Result<Vec<Target>> {
    let mut destinations = destinations(ip, prefix, direct)?;
    let q = match id {
        Some(id) => request(id, nonce())?,
        None => question(nonce()),
    };
    let sock = UdpSocket::bind((ip, 0)).await?;
    if direct.is_none() {
        let broadcast = sock.set_broadcast(true).is_ok();
        let multicast = multicast_interface(&sock, ip).is_ok();
        destinations.retain(|d| if *d == GROUP { multicast } else { broadcast });
    }
    let start = Instant::now();
    let end = start + Duration::from_millis(if id.is_none() { 2200 } else { 380 });
    let mut deadline = start + Duration::from_millis(if id.is_none() { 720 } else { 150 });
    let transmit = || async {
        let mut sent = false;
        for &dest in &destinations {
            sent |= sock.send_to(&q, (dest, PORT)).await.is_ok();
        }
        sent
    };
    let initial = transmit().await;
    ensure!(
        initial || !neighbors.is_empty(),
        "Could not send the Local Connect request on this network."
    );
    let mut results: Vec<Target> = Vec::new();
    let mut bytes = [0; SIZE + 1];
    let limit = if id.is_none() { 128 } else { 12 };
    while Instant::now() < end && results.len() < limit {
        let (n, addr) = match timeout_at(deadline, sock.recv_from(&mut bytes)).await {
            Ok(Ok(packet)) => packet,
            Err(_) if deadline < end => {
                deadline = end;
                if results.is_empty() || id.is_none() {
                    let _ = transmit().await;
                }
                if direct.is_none() && id.is_none() {
                    for &neighbor in neighbors.iter().take(128) {
                        if on_link(ip, prefix, (neighbor, PORT).into())
                            && !results.iter().any(|t| t.addr.ip() == neighbor)
                        {
                            let _ = sock.send_to(&q, (neighbor, PORT)).await;
                        }
                    }
                }
                continue;
            }
            _ => break,
        };
        if !on_link(ip, prefix, addr) || direct.is_some_and(|v| v != addr.ip()) {
            continue;
        }
        if let Some(t) = parse(&bytes[..n], &q, addr) {
            if !results
                .iter()
                .any(|v: &Target| v.key == t.key && v.addr == t.addr)
            {
                results.push(t);
            }
            if direct.is_some() {
                break;
            }
        }
    }
    Ok(results)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn browse_checks_nonce_identity_and_packet_size() -> Result<()> {
        let peer = Identity::new("Office", Identity::generate()?)?;
        let other = Identity::new("Other", Identity::generate()?)?;
        let q = question(nonce());
        let mut r = q;
        let addr = "192.168.1.19:47182".parse()?;
        assert!(!respond_to(
            &mut r[..SIZE - 1],
            &peer.id(),
            &peer.cert,
            47181,
            &peer.name
        ));
        assert!(respond_to(
            &mut r,
            &peer.id(),
            &peer.cert,
            47181,
            &peer.name
        ));
        assert_eq!(parse(&r, &q, addr).unwrap().key, peer.key);
        assert_eq!(
            parse(&r, &q, addr).unwrap().display.as_deref(),
            Some("Office")
        );
        assert!(parse(&r, &question(nonce()), addr).is_none());
        assert!(parse(&r, &q, "192.168.1.19:47184".parse()?).is_none());
        assert!(parse(&r, &request(&other.id(), nonce())?, addr).is_none());
        r[8..20].copy_from_slice(other.id().as_bytes());
        assert!(parse(&r, &q, addr).is_none());
        Ok(())
    }
    #[test]
    fn names_are_optional_bounded_and_ignored_when_invalid() -> Result<()> {
        let pc = Identity::new("Boardroom", Identity::generate()?)?;
        let source = "192.168.1.19:47182".parse()?;
        let mut legacy = question(nonce());
        legacy[36..44].fill(0);
        let mut r = legacy;
        assert!(respond_to(&mut r, &pc.id(), &pc.cert, 47181, &pc.name));
        assert_eq!(parse(&r, &legacy, source).unwrap().display, None);
        for name in ["\n", "invalid\u{202e}alias", "N".repeat(65).as_str()] {
            let query = question(nonce());
            r = query;
            assert!(respond_to(&mut r, &pc.id(), &pc.cert, 47181, name));
            assert_eq!(parse(&r, &query, source).unwrap().display, None);
        }
        assert!(display_name(b"LCNAME01\xffshort").is_none());
        assert!(display_name(b"LCNAME01\x01\xff").is_none());
        Ok(())
    }
    #[test]
    fn multicast_and_broadcast_are_scoped_to_enabled_subnet() {
        let guest = Ipv4Addr::new(172, 21, 55, 105);
        let peer = Ipv4Addr::new(172, 21, 48, 1);
        assert_eq!(
            destinations(guest, 20, None).unwrap(),
            [Ipv4Addr::new(172, 21, 63, 255), GROUP]
        );
        assert_eq!(destinations(guest, 20, Some(peer)).unwrap(), [peer]);
        assert!(destinations(guest, 20, Some(Ipv4Addr::new(172, 21, 64, 1))).is_err());
        assert!(destinations(guest, 32, None).is_err());
    }
    #[tokio::test]
    #[ignore = "requires the Windows IPv4 loopback adapter"]
    async fn multicast_roundtrip_on_windows_loopback() -> Result<()> {
        let ip = Ipv4Addr::LOCALHOST;
        let listener = UdpSocket::bind((ip, 0)).await?;
        listener.join_multicast_v4(GROUP, ip)?;
        let sender = UdpSocket::bind((ip, 0)).await?;
        multicast_interface(&sender, ip)?;
        assert_eq!(sender.multicast_ttl_v4()?, 1);
        let target = Identity::new("test", Identity::generate()?)?;
        let query = request(&target.id(), nonce())?;
        sender
            .send_to(&query, (GROUP, listener.local_addr()?.port()))
            .await?;
        let mut bytes = [0; SIZE + 1];
        let (n, addr) =
            tokio::time::timeout(Duration::from_secs(2), listener.recv_from(&mut bytes)).await??;
        assert_eq!(addr, sender.local_addr()?);
        assert_eq!(&bytes[..n], &query);
        Ok(())
    }
    #[test]
    fn targeted_discovery_is_bound_to_id_and_challenge() {
        let a = Identity::new("A", Identity::generate().unwrap()).unwrap();
        let b = Identity::new("B", Identity::generate().unwrap()).unwrap();
        let q = request(&a.id(), nonce()).unwrap();
        let mut r = q;
        assert!(!respond_to(&mut r, &b.id(), &b.cert, 47181, &b.name));
        let addr: SocketAddr = "192.168.1.12:47182".parse().unwrap();
        assert!(respond_to(&mut r, &a.id(), &a.cert, 47181, &a.name));
        assert!(parse(&r, &q, addr).unwrap().display.is_none());
        assert_eq!(parse(&r, &q, addr).unwrap().key, a.key);
        assert!(parse(&r, &request(&a.id(), nonce()).unwrap(), addr).is_none());
        assert!(parse(&r[..70], &q, addr).is_none());
        r[38] = 255;
        assert!(parse(&r, &q, addr).is_none());
        let mut fake = q;
        assert!(respond_to(&mut fake, &a.id(), &b.cert, 47181, &a.name));
        assert!(parse(&fake, &q, addr).is_none());
    }
    #[tokio::test]
    #[ignore = "exchanges a Local Connect question and response on Windows loopback only"]
    async fn find_by_ip_wire_roundtrip_without_a_device_id() -> Result<()> {
        let pc = Identity::new("Office laptop", Identity::generate()?)?;
        let receiver = UdpSocket::bind((Ipv4Addr::LOCALHOST, PORT)).await?;
        let sender = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let q = question(nonce());
        assert_eq!(&q[8..20], &[0u8; 12]);
        sender.send_to(&q, receiver.local_addr()?).await?;
        let mut packet = [0; SIZE + 1];
        let (n, from) =
            tokio::time::timeout(Duration::from_secs(2), receiver.recv_from(&mut packet)).await??;
        assert_eq!(from, sender.local_addr()?);
        assert!(respond_to(
            &mut packet[..n],
            &pc.id(),
            &pc.cert,
            47181,
            &pc.name
        ));
        receiver.send_to(&packet[..n], from).await?;
        let (n, source) =
            tokio::time::timeout(Duration::from_secs(2), sender.recv_from(&mut packet)).await??;
        let hit = parse(&packet[..n], &q, source).expect("valid Local Connect reply");
        assert_eq!(hit.key, pc.key);
        assert_eq!(hit.display.as_deref(), Some("Office laptop"));
        assert_eq!(hit.addr.port(), 47181);
        Ok(())
    }
    #[tokio::test]
    async fn refuse_nonlocal_direct_ip() {
        for addr in ["192.168.3.7", "8.8.8.8", "127.0.0.1", "192.168.1.1"] {
            assert!(
                browse_at("192.168.1.1".parse().unwrap(), 24, addr.parse().unwrap())
                    .await
                    .is_err()
            );
            assert!(lookup(
                "192.168.1.1".parse().unwrap(),
                24,
                "7K3M9P2DR6TW",
                Some(addr.parse().unwrap())
            )
            .await
            .is_err());
        }
    }
}
