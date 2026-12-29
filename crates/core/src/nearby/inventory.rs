use super::*;
use tokio::sync::Semaphore;

/// Local display metadata. No ID, key or port is accepted from this source.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NetworkDevice {
    pub ip: Ipv4Addr,
    pub local_ip: Ipv4Addr,
    pub via: &'static str,
    pub name: Option<String>,
    pub reachable: bool,
    pub permanent: bool,
}

struct Entry {
    item: NetworkDevice,
    last_name: Option<Instant>,
}

#[derive(Default)]
pub(super) struct Inventory {
    entries: BTreeMap<(Ipv4Addr, Ipv4Addr), Entry>,
    pub(super) dirty: bool,
}

impl Inventory {
    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(super) fn visible(&self, ready: &[Nearby]) -> Vec<NetworkDevice> {
        let mut result = BTreeMap::new();
        for e in self.entries.values() {
            let row = &e.item;
            let vm = row.via == "Hyper-V";
            // An app reply supersedes a hint even when this PC has Wi-Fi
            // and Ethernet on the same LAN. Keep NAT guest addresses separate.
            if ready
                .iter()
                .any(|pc| pc.ip == row.ip && (pc.via == "Hyper-V") == vm)
            {
                continue;
            }
            let prev = result.entry((vm, row.ip)).or_insert(row);
            if (row.name.is_some(), row.reachable) > (prev.name.is_some(), prev.reachable) {
                *prev = row;
            }
        }
        result.into_values().cloned().collect()
    }

    fn replace(&mut self, adapter: &win::Adapter, items: &[NetworkDevice]) -> Vec<Ipv4Addr> {
        let mut lookup = Vec::new();
        let count = self.entries.len();
        self.entries.retain(|(local, ip), _| {
            *local != adapter.ip || items.iter().any(|item| item.ip == *ip)
        });
        self.dirty |= self.entries.len() != count;
        for row in items {
            let e = self
                .entries
                .entry((row.local_ip, row.ip))
                .or_insert_with(|| {
                    self.dirty = true;
                    Entry {
                        item: row.clone(),
                        last_name: None,
                    }
                });
            if (e.item.reachable, e.item.permanent) != (row.reachable, row.permanent) {
                e.item.reachable = row.reachable;
                e.item.permanent = row.permanent;
                self.dirty = true;
            }
            let ttl = if e.item.name.is_some() { 90 } else { 30 };
            if e.last_name.is_none_or(|at| at.elapsed().as_secs() >= ttl) {
                lookup.push(row.ip);
            }
        }
        lookup
    }
}

// DnsQueryEx can block. Limit simultaneous native calls even when the Devices
// window is rapidly opened and closed. Old generations can never update a row.
static NAME_SLOTS: Semaphore = Semaphore::const_new(8);
static REFRESH_SLOTS: Semaphore = Semaphore::const_new(8);

fn missing_neighbors(live: &Live, adapter: &win::Adapter, known: &[Ipv4Addr]) -> Vec<Ipv4Addr> {
    if !live.enabled(adapter)
        || !matches!(adapter.kind, "Ethernet" | "Wi-Fi")
        || !(24..=30).contains(&adapter.prefix)
        || !adapter.ip.is_private()
    {
        return Vec::new();
    }
    let mask = u32::MAX << (32 - adapter.prefix);
    let base = u32::from(adapter.ip) & mask;
    ((base + 1)..(base | !mask))
        .map(Ipv4Addr::from)
        .filter(|ip| !live.adapters.iter().any(|own| own.ip == *ip) && !known.contains(ip))
        .collect()
}

impl Hub {
    // A newly started PC can have only its router in the Windows table.
    // Limit active refresh to a connected, trusted physical LAN. No arbitrary
    // ranges, port checks, remote login, or VM /20 enumeration.
    fn refresh_lan(self: &Arc<Self>, adapter: &win::Adapter, known: &[Ipv4Addr], generation: u64) {
        let (missing, stop) = {
            let mut live = self.live.lock().unwrap();
            live.refreshed_lans
                .retain(|(_, t)| t.elapsed() < Duration::from_secs(120));
            if live.nearby.generation != generation
                || live.refreshed_lans.iter().any(|(a, _)| a == adapter)
            {
                return;
            }
            let missing = missing_neighbors(&live, adapter, known);
            if missing.is_empty() {
                return;
            }
            live.refreshed_lans.push((adapter.clone(), Instant::now()));
            (missing, live.nearby.stop.clone())
        };
        let hub = self.clone();
        let adapter = adapter.clone();
        tokio::spawn(async move {
            for part in missing.chunks(8) {
                {
                    let live = hub.live.lock().unwrap();
                    if generation != live.nearby.generation
                        || !live.automatic_discovery
                        || !live.visible
                        || !live.enabled(&adapter)
                        || live.active.is_some()
                        || live.pair.is_some()
                    {
                        return;
                    }
                }
                let mut batch = tokio::task::JoinSet::new();
                for &ip in part {
                    let Ok(slot) = (tokio::select! {
                        biased;
                        _=stop.cancelled()=>return,
                        _=hub.shutdown.cancelled()=>return,
                        slot=REFRESH_SLOTS.acquire()=>slot
                    }) else {
                        return;
                    };
                    let nic = adapter.clone();
                    batch.spawn_blocking(move || {
                        let _slot = slot;
                        win::refresh_lan_neighbor(&nic, ip);
                    });
                }
                while batch.join_next().await.is_some() {}
                tokio::time::sleep(Duration::from_millis(60)).await;
            }
            let mut live = hub.live.lock().unwrap();
            if generation == live.nearby.generation {
                live.nearby.last = None;
            }
        });
    }

    pub(super) async fn browse_adapter(
        self: Arc<Self>,
        adapter: win::Adapter,
        generation: u64,
    ) -> Result<Vec<Target>> {
        let nic = adapter.clone();
        let mut neighbors = tokio::task::spawn_blocking(move || win::neighbors(&nic))
            .await
            .unwrap_or_default();
        let ip = adapter.ip;
        let (names, stop) = {
            let mut live = self.live.lock().unwrap();
            if generation != live.nearby.generation
                || !live.adapters.contains(&adapter)
                || live.pair.is_some()
                || live.active.is_some()
            {
                return Ok(Vec::new());
            }
            neighbors.retain(|n| {
                on_link(ip, adapter.prefix, (n.ip, 47182).into())
                    && !live.adapters.iter().any(|own| own.ip == n.ip)
            });
            neighbors.sort_by_key(|n| (!n.reachable, n.ip));
            neighbors.dedup_by_key(|n| n.ip);
            neighbors.truncate(LIMIT);
            let items = neighbors
                .iter()
                .map(|n| NetworkDevice {
                    ip: n.ip,
                    local_ip: ip,
                    via: adapter.kind,
                    name: None,
                    reachable: n.reachable,
                    permanent: n.permanent,
                })
                .collect::<Vec<_>>();
            let names = live.nearby.inventory.replace(&adapter, &items);
            (names, live.nearby.stop.clone())
        };
        let known: Vec<_> = neighbors.iter().map(|n| n.ip).collect();
        self.refresh_lan(&adapter, &known, generation);
        for neighbor in neighbors.into_iter().filter(|n| names.contains(&n.ip)) {
            let hub = self.clone();
            let stop = stop.clone();
            tokio::spawn(async move {
                let Ok(slot) = (tokio::select! {
                    biased;
                    _ = stop.cancelled() => return,
                    _ = hub.shutdown.cancelled() => return,
                    slot = NAME_SLOTS.acquire() => slot
                }) else {
                    return;
                };
                {
                    let mut live = hub.live.lock().unwrap();
                    if live.nearby.generation != generation
                        || live.active.is_some()
                        || live.pair.is_some()
                    {
                        return;
                    }
                    let Some(e) = live.nearby.inventory.entries.get_mut(&(ip, neighbor.ip)) else {
                        return;
                    };
                    if e.last_name.is_some_and(|at| at.elapsed().as_secs() < 30) {
                        return;
                    }
                    e.last_name = Some(Instant::now());
                }
                let name = tokio::task::spawn_blocking(move || {
                    let _slot = slot;
                    neighbor.display_name()
                })
                .await
                .unwrap_or_default();
                let mut live = hub.live.lock().unwrap();
                if generation != live.nearby.generation {
                    return;
                }
                let inv = &mut live.nearby.inventory;
                if let Some(e) = inv.entries.get_mut(&(ip, neighbor.ip)) {
                    if e.item.name != name {
                        e.item.name = name;
                        inv.dirty = true;
                    }
                }
            });
        }
        lc_lan::browse_neighbors(ip, adapter.prefix, &known).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn nic(kind: &'static str, index: u32, ip: &str) -> win::Adapter {
        win::Adapter {
            ip: ip.parse().unwrap(),
            prefix: 24,
            index,
            kind,
            alias: kind.into(),
            automatic: false,
            profile: "Public",
            identity: [index as u8; 16],
        }
    }

    #[test]
    fn cold_start_is_scoped_and_respects_trust() -> Result<()> {
        let wired = nic("Ethernet", 1, "192.168.1.18");
        let wifi = nic("Wi-Fi", 2, "192.168.1.63");
        let vm = nic("Hyper-V", 3, "172.27.16.1");
        let mut live = Live {
            adapters: vec![wired.clone(), wifi.clone(), vm.clone()],
            ..Default::default()
        };
        assert!(missing_neighbors(&live, &wired, &[]).is_empty());
        live.trusted = live.adapters.clone();
        let existing = "192.168.1.40".parse::<Ipv4Addr>()?;
        let ips = missing_neighbors(&live, &wired, &[existing]);
        assert_eq!(ips.len(), 251);
        assert!(ips
            .iter()
            .all(|ip| on_link(wired.ip, 24, (*ip, 47182).into())
                && *ip != wifi.ip
                && *ip != existing));
        assert!(missing_neighbors(&live, &vm, &[]).is_empty());
        for (addr, bits) in [
            ("192.168.1.18", 23),
            ("192.168.1.18", 31),
            ("192.0.2.1", 24),
        ] {
            let other = win::Adapter {
                ip: addr.parse()?,
                prefix: bits,
                automatic: true,
                ..wired.clone()
            };
            assert!(missing_neighbors(&live, &other, &[]).is_empty());
        }
        Ok(())
    }

    #[test]
    fn windows_rows_never_grant_access_and_are_replaced_by_actual_app_replies() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let hub = Hub::load(tmp.path().to_owned(), Box::new(|_, _| {}))?;
        let wired = nic("Ethernet", 1, "192.168.1.18");
        let wifi = nic("Wi-Fi", 2, "192.168.1.63");
        let vm = nic("Hyper-V", 3, "172.27.16.1");
        let adapters = vec![wired.clone(), wifi.clone(), vm.clone()];
        hub.update_networks(adapters.clone(), true, false);
        hub.set_visible(true);
        let peer = Identity::new("Approved only after pairing", Identity::generate()?)?;
        let address = "192.168.1.69".parse::<Ipv4Addr>()?;
        {
            let mut live = hub.live.lock().unwrap();
            for a in &adapters {
                let guest = a.kind == "Hyper-V";
                let item = NetworkDevice {
                    ip: if guest {
                        "172.27.16.82".parse()?
                    } else {
                        address
                    },
                    local_ip: a.ip,
                    via: a.kind,
                    name: Some(peer.id()),
                    reachable: !guest,
                    permanent: guest,
                };
                live.nearby.inventory.replace(a, &[item]);
            }
        }
        let s = hub.snapshot()?;
        assert_eq!(s.network_devices.len(), 2);
        assert!(
            s.nearby.is_empty() && s.devices.is_empty() && s.pair.is_none() && s.access.is_empty()
        );
        {
            let mut live = hub.live.lock().unwrap();
            let target = Target {
                key: peer.key,
                addr: (address, 47181).into(),
                cert: peer.cert.clone(),
                display: Some(peer.name.clone()),
            };
            live.nearby.record_search(&wired, &[target]);
            live.nearby.refresh(&adapters, hub.me.key, vec![]);
        }
        let s = hub.snapshot()?;
        assert_eq!(s.network_devices.len(), 1);
        assert_eq!(s.network_devices[0].via, "Hyper-V");
        assert_eq!(s.nearby.len(), 1);
        assert_eq!(s.nearby[0].id, peer.id());
        assert!(s.pair.is_none() && s.access.is_empty());
        {
            let mut live = hub.live.lock().unwrap();
            live.nearby.replies[0].at -= EXPIRY;
            live.nearby.refresh(&adapters, hub.me.key, vec![]);
        }
        assert_eq!(hub.snapshot()?.network_devices.len(), 2);
        assert!(hub.snapshot()?.nearby.is_empty());
        hub.automatic_discovery(false)?;
        assert!(hub.snapshot()?.network_devices.is_empty());
        Ok(())
    }
}
