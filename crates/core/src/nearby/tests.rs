use super::*;

fn nic(kind: &'static str, addr: &str, index: u32) -> win::Adapter {
    win::Adapter {
        kind,
        ip: addr.parse().unwrap(),
        prefix: 24,
        index,
        alias: kind.into(),
        automatic: false,
        profile: "Public",
        identity: [index as u8; 16],
    }
}
fn target(pc: &Identity, addr: &str) -> Target {
    Target {
        addr: addr.parse().unwrap(),
        key: pc.key,
        cert: pc.cert.clone(),
        display: Some(pc.name.clone()),
    }
}

// Opt-in Windows integration check. Outgoing discovery only, no listener,
// grant, clipboard, control or stored app identity. Report aggregate results.
#[tokio::test]
#[ignore = "run on the test LAN with LC_CHECK_NETWORK=1"]
async fn current_lan_presence() -> Result<()> {
    if std::env::var_os("LC_CHECK_NETWORK").is_none() {
        return Ok(());
    }
    let tmp = tempfile::tempdir()?;
    let hub = Hub::load(tmp.path().to_owned(), Box::new(|_, _| {}))?;
    let adapters = win::networks();
    ensure!(!adapters.is_empty(), "No test adapter");
    hub.live.lock().unwrap().adapters = adapters.clone();
    hub.set_visible(true);
    for _ in 0..12 {
        hub.poll_nearby(true);
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let snap = hub.snapshot()?;
    for adapter in adapters {
        let visible = snap
            .network_devices
            .iter()
            .filter(|p| p.local_ip == adapter.ip)
            .collect::<Vec<_>>();
        let named = visible
            .iter()
            .filter_map(|p| p.name.as_deref())
            .collect::<Vec<_>>();
        let pc = named
            .iter()
            .filter(|n| {
                n.to_ascii_lowercase().starts_with("desktop")
                    || n.to_ascii_lowercase().starts_with("laptop")
            })
            .count();
        let ready = snap
            .nearby
            .iter()
            .filter(|p| p.local_ip == adapter.ip)
            .count();
        println!(
            "{} network rows {}, named {}, PC name hints {}, Local Connect {}",
            adapter.kind,
            visible.len(),
            named.len(),
            pc,
            ready
        );
    }
    ensure!(snap.devices.is_empty() && snap.access.is_empty() && snap.pair.is_none());
    hub.set_visible(false);
    ensure!(hub.snapshot()?.network_devices.is_empty());
    Ok(())
}

#[test]
fn arrival_refresh_departure_and_network_change() -> Result<()> {
    let peer = Identity::new("Workstation", Identity::generate()?)?;
    let mut dir = Directory::default();
    let wired = nic("Ethernet", "192.168.1.8", 3);
    let vm = nic("Hyper-V", "172.22.48.1", 7);
    let nics = [vm.clone(), wired.clone()];
    let first = target(&peer, "172.22.48.2:47181");
    let second = target(&peer, "192.168.1.52:47181");
    dir.record(0, &vm, vec![first.clone()]);
    dir.record(0, &wired, vec![second.clone(), second.clone()]);
    let mdns = vec![(vm.clone(), first), (wired.clone(), second)];
    assert!(dir.refresh(&nics, [7; 32], mdns.clone()));
    assert!(!dir.refresh(&nics, [7; 32], mdns));
    let rows = dir.unsaved(&[]);
    assert_eq!(dir.recent_on(&wired).len(), 1);
    assert_eq!(dir.recent_on(&vm).len(), 1);
    assert_eq!(rows[0].local_ip, wired.ip);
    assert_eq!(rows.len(), 1);
    let r = &rows[0];
    assert_eq!(r.via, "Ethernet");
    assert_eq!(r.name.as_deref(), Some("Workstation"));
    assert_eq!(dir.hints(&r.id, r.ip).len(), 1);
    let saved = Device {
        nearby_ip: None,
        id: peer.id(),
        grant: "saved".into(),
        name: "Own label".into(),
        status: Status::Online,
        hint: String::new(),
        last_ip: None,
    };
    assert!(dir.unsaved(&[saved]).is_empty());
    let moved = target(&peer, "192.168.1.99:47181");
    dir.record(0, &wired, vec![moved.clone()]);
    assert!(dir.refresh(&nics, [7; 32], vec![]));
    assert_eq!(dir.rows[0].ip.to_string(), "192.168.1.99");
    assert_eq!(dir.address_for(peer.key), Some("192.168.1.99".parse()?));
    assert_eq!(dir.address_for([7; 32]), None);
    assert!(dir.hints(&r.id, r.ip).is_empty());
    for reply in &mut dir.replies {
        reply.at -= EXPIRY;
    }
    assert!(dir.refresh(&nics, [7; 32], vec![]));
    assert!(dir.rows.is_empty());
    assert_eq!(dir.address_for(peer.key), None);
    assert!(dir.recent_on(&wired).is_empty());
    let old = dir.stop.clone();
    dir.reset();
    assert!(old.is_cancelled());
    dir.record(0, &wired, vec![moved]);
    assert!(!dir.refresh(&nics, [7; 32], vec![]));
    assert!(dir.rows.is_empty());
    Ok(())
}
#[test]
fn auto_list_excludes_self_and_wrong_lan_and_creates_no_grant() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let hub = Hub::load(dir.path().to_owned(), Box::new(|_, _| {}))?;
    let a = nic("Ethernet", "192.168.1.18", 3);
    let peer = Identity::new("Wi-Fi PC", Identity::generate()?)?;
    let nics = vec![a.clone()];
    hub.update_networks(nics.clone(), true, false);
    hub.set_visible(true);
    {
        let mut live = hub.live.lock().unwrap();
        let gen = live.nearby.generation;
        live.nearby.record(
            gen,
            &a,
            vec![
                target(&hub.me, "192.168.1.10:47181"),
                target(&peer, "192.168.1.18:47181"),
                target(&peer, "172.22.48.3:47181"),
                target(&peer, "192.168.1.60:47181"),
            ],
        );
        live.nearby.last = Some(Instant::now());
    }
    hub.poll_nearby(true);
    let snapshot = hub.snapshot()?;
    assert_eq!(snapshot.nearby.len(), 1);
    assert_eq!(snapshot.nearby[0].id, peer.id());
    assert!(snapshot.access.is_empty() && snapshot.devices.is_empty() && snapshot.pair.is_none());
    assert!(!snapshot.lan && !snapshot.outbound && !hub.live.lock().unwrap().enabled(&a));
    // A remembered peer can be used from an outgoing-only controller after
    // its lease changes. The row is still unverified until the peer answers.
    let saved = Saved {
        key: peer.key,
        cert: peer.cert.clone(),
        name: "My office PC".into(),
        addr: "192.168.1.25:47181".into(),
        grant: nonce(),
        pending: true,
    };
    hub.db.lock().unwrap().stage(&saved)?;
    assert!(hub.snapshot()?.devices[0].nearby_ip.is_none());
    hub.db.lock().unwrap().verified(saved.grant, &saved.addr)?;
    let snapshot = hub.snapshot()?;
    assert!(snapshot.nearby.is_empty());
    let entry = &snapshot.devices[0];
    assert_eq!(entry.status, Status::Offline);
    assert_eq!(entry.nearby_ip, Some("192.168.1.60".parse()?));
    assert_eq!(entry.last_ip, Some("192.168.1.25".parse()?));
    hub.set_visible(false);
    assert!(hub.snapshot()?.devices[0].nearby_ip.is_none());
    assert!(hub.snapshot()?.nearby.is_empty());
    hub.poll_nearby(true);
    assert!(hub.live.lock().unwrap().nearby.last.is_none());
    Ok(())
}
#[test]
fn mdns_only_peers_follow_service_arrival_and_removal() -> Result<()> {
    let mut dir = Directory::default();
    let wifi = nic("Wi-Fi", "192.168.1.21", 6);
    let peer = Identity::new("Legacy", Identity::generate()?)?;
    let mut answer = target(&peer, "192.168.1.60:47181");
    answer.display = None;
    let nics = [wifi.clone()];
    assert!(dir.refresh(&nics, [7; 32], vec![(wifi, answer)]));
    assert_eq!(dir.rows.len(), 1);
    assert!(dir.rows[0].name.is_none());
    assert!(dir.refresh(&nics, [7; 32], vec![]));
    assert!(dir.rows.is_empty());
    Ok(())
}

#[tokio::test]
async fn startup_browses_ethernet_wifi_and_virtual_switch_without_enabling_incoming() -> Result<()>
{
    use std::sync::atomic::AtomicUsize;
    static REQUESTS: AtomicUsize = AtomicUsize::new(0);
    async fn reply(_: Arc<Hub>, adapter: win::Adapter, _: u64) -> Result<Vec<Target>> {
        assert_eq!(adapter.prefix, 24);
        REQUESTS.fetch_add(1, Ordering::Relaxed);
        let pc = Identity::new("Accounts PC", Identity::generate()?)?;
        let addr = match adapter.ip.octets()[2] {
            1 => "192.168.1.62:47181",
            2 => "192.168.2.22:47181",
            48 => "172.22.48.2:47181",
            _ => panic!("Unexpected adapter"),
        };
        Ok(vec![target(&pc, addr)])
    }
    let tmp = tempfile::tempdir()?;
    let hub = Hub::load(tmp.path().to_owned(), Box::new(|_, _| {}))?;
    hub.update_networks(
        vec![
            nic("Ethernet", "192.168.1.18", 1),
            nic("Wi-Fi", "192.168.2.25", 2),
            nic("Hyper-V", "172.22.48.1", 3),
        ],
        true,
        false,
    );
    hub.poll_with(true, reply);
    hub.set_visible(true);
    hub.poll_with(false, reply);
    assert!(hub.live.lock().unwrap().nearby.last.is_none());
    hub.poll_with(true, reply);
    tokio::task::yield_now().await;
    hub.poll_with(true, reply);
    let s = hub.snapshot()?;
    assert_eq!(s.nearby.len(), 3);
    assert_eq!(REQUESTS.load(Ordering::Relaxed), 3);
    assert!(s.pair.is_none() && s.access.is_empty() && !s.lan);
    assert!(hub.live.lock().unwrap().last_search.is_none());
    hub.automatic_discovery(false)?;
    hub.poll_with(true, reply);
    assert!(hub.snapshot()?.nearby.is_empty());
    assert!(hub.live.lock().unwrap().nearby.last.is_none());
    Ok(())
}
