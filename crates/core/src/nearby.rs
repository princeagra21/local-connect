//! Local presence while Devices is visible. A Windows hint cannot become a grant.
use super::*;
use lc_lan::{on_link, Target};
use std::{
    collections::BTreeMap,
    net::{Ipv4Addr, SocketAddr},
};
mod inventory;
use inventory::Inventory;
pub use inventory::NetworkDevice;

const INTERVAL: Duration = Duration::from_secs(10);
const EXPIRY: Duration = Duration::from_secs(25);
const LIMIT: usize = 128;

#[cfg(test)]
mod tests;

struct Seen {
    adapter: win::Adapter,
    target: Target,
    at: Instant,
}
#[derive(Default)]
pub(super) struct Directory {
    generation: u64,
    stop: CancellationToken,
    last: Option<Instant>,
    replies: Vec<Seen>,
    rows: Vec<Nearby>,
    inventory: Inventory,
}
impl Directory {
    pub(super) fn recent_on(&self, adapter: &win::Adapter) -> Vec<Target> {
        self.replies
            .iter()
            .filter(|r| &r.adapter == adapter && r.at.elapsed() < EXPIRY)
            .map(|r| r.target.clone())
            .collect()
    }
    // A saved shortcut can use a fresh address only for the exact saved key.
    // This still requires a user action. TLS and the host verify the grant.
    pub(super) fn address_for(&self, key: Key) -> Option<Ipv4Addr> {
        let id = public_id(&key);
        let row = self.rows.iter().find(|r| r.id == id)?;
        self.replies
            .iter()
            .any(|r| r.at.elapsed() < EXPIRY && r.target.key == key && r.target.addr.ip() == row.ip)
            .then_some(row.ip)
    }
    pub(super) fn reset(&mut self) {
        self.stop.cancel();
        *self = Self {
            generation: self.generation.wrapping_add(1),
            ..Default::default()
        };
    }
    pub(super) fn unsaved(&self, devices: &[Device]) -> Vec<Nearby> {
        self.rows
            .iter()
            .filter(|pc| !devices.iter().any(|d| d.id == pc.id))
            .cloned()
            .collect()
    }
    pub(super) fn network_devices(&self) -> Vec<NetworkDevice> {
        self.inventory.visible(&self.rows)
    }
    pub(super) fn record_search(&mut self, adapter: &win::Adapter, hits: &[Target]) {
        self.record(self.generation, adapter, hits.to_vec());
    }
    pub(super) fn hints(&self, id: &str, ip: Ipv4Addr) -> Vec<Target> {
        self.replies
            .iter()
            .filter(|v| {
                v.at.elapsed() < EXPIRY
                    && v.target.addr.ip() == ip
                    && public_id(&v.target.key) == id
            })
            .map(|v| v.target.clone())
            .collect()
    }
    fn record(&mut self, generation: u64, adapter: &win::Adapter, targets: Vec<Target>) {
        if self.generation != generation {
            return;
        }
        let now = Instant::now();
        for target in targets.into_iter().take(LIMIT) {
            if !on_link(adapter.ip, adapter.prefix, target.addr) {
                continue;
            }
            // A fresh reply supersedes a previous lease on the same interface.
            self.replies
                .retain(|prev| prev.adapter != *adapter || prev.target.key != target.key);
            if self.replies.len() < LIMIT * 4 {
                self.replies.push(Seen {
                    adapter: adapter.clone(),
                    target,
                    at: now,
                });
            }
        }
    }
    fn refresh(
        &mut self,
        adapters: &[win::Adapter],
        me: Key,
        mdns: Vec<(win::Adapter, Target)>,
    ) -> bool {
        self.replies
            .retain(|r| r.at.elapsed() < EXPIRY && adapters.contains(&r.adapter));
        // Prefer a recent UDP answer and a physical LAN. Ambiguous public IDs
        // never get an automatic pairing shortcut.
        let mut choices = BTreeMap::new();
        for (a, t) in self
            .replies
            .iter()
            .map(|s| (&s.adapter, &s.target))
            .chain(mdns.iter().map(|(a, t)| (a, t)))
        {
            let SocketAddr::V4(addr) = t.addr else {
                continue;
            };
            if t.key == me
                || !adapters.contains(a)
                || adapters.iter().any(|own| own.ip == *addr.ip())
                || !on_link(a.ip, a.prefix, t.addr)
            {
                continue;
            }
            let id = public_id(&t.key);
            let (other, picked) = choices.entry(id).or_insert((t.key, Some((a, t))));
            if *other != t.key {
                *picked = None;
                continue;
            }
            if let Some((prev, _)) = *picked {
                if prev.kind == "Hyper-V" && a.kind != "Hyper-V" {
                    *picked = Some((a, t));
                }
            }
        }
        let mut rows: Vec<_> = choices
            .into_iter()
            .filter_map(|(id, (_, item))| {
                let (a, t) = item?;
                let SocketAddr::V4(addr) = t.addr else {
                    return None;
                };
                Some(Nearby {
                    id,
                    local_ip: a.ip,
                    ip: *addr.ip(),
                    name: t.display.clone(),
                    via: a.kind,
                })
            })
            .take(LIMIT)
            .collect();
        rows.sort_by_cached_key(|r| {
            (
                r.name.is_none(),
                r.name.as_deref().unwrap_or("").to_lowercase(),
            )
        });
        let changed = self.rows != rows || self.inventory.dirty;
        self.inventory.dirty = false;
        self.rows = rows;
        changed
    }
}

impl Hub {
    pub fn set_visible(&self, visible: bool) {
        let mut live = self.live.lock().unwrap();
        if live.visible == visible {
            return;
        }
        live.visible = visible;
        live.nearby.reset();
        drop(live);
        self.changed("device_changed");
    }
    pub fn automatic_discovery(&self, value: bool) -> Result<()> {
        let mut live = self.live.lock().unwrap();
        self.db.lock().unwrap().set_automatic_discovery(value)?;
        live.automatic_discovery = value;
        live.nearby.reset();
        drop(live);
        self.changed("device_changed");
        Ok(())
    }
    pub(super) fn poll_nearby(self: &Arc<Self>, unlocked: bool) {
        self.poll_with(unlocked, Self::browse_adapter)
    }
    fn poll_with<F>(
        self: &Arc<Self>,
        unlocked: bool,
        browse: impl Fn(Arc<Hub>, win::Adapter, u64) -> F + Copy + Send + 'static,
    ) where
        F: std::future::Future<Output = Result<Vec<Target>>> + Send,
    {
        let mut live = self.live.lock().unwrap();
        if !unlocked || !live.visible || !live.automatic_discovery || live.active.is_some() {
            let dirty = !live.nearby.rows.is_empty() || !live.nearby.inventory.is_empty();
            if dirty || live.nearby.last.is_some() {
                live.nearby.reset();
            }
            drop(live);
            if dirty {
                self.changed("device_changed");
            }
            return;
        }
        if live.pair.is_some() {
            return;
        }
        let advertised = self
            .network
            .lock()
            .unwrap()
            .as_ref()
            .map(|n| n.advertised())
            .unwrap_or_default();
        let mut adapters = live.adapters.clone();
        adapters.sort_by_key(|a| a.kind == "Hyper-V");
        let dirty = live.nearby.refresh(&adapters, self.me.key, advertised);
        if !adapters.is_empty() && live.nearby.last.is_none_or(|at| at.elapsed() >= INTERVAL) {
            live.nearby.last = Some(Instant::now());
            let generation = live.nearby.generation;
            for adapter in adapters.into_iter().take(8) {
                let stop = live.nearby.stop.clone();
                let hub = self.clone();
                tokio::spawn(async move {
                    // No registration or local identity in an outgoing question.
                    // A Public adapter has no responder until explicitly trusted.
                    let hits = tokio::select! {
                        biased;
                        _=stop.cancelled()=>return,
                        _=hub.shutdown.cancelled()=>return,
                        result=browse(hub.clone(), adapter.clone(), generation)=>result.unwrap_or_default()
                    };
                    let mut live = hub.live.lock().unwrap();
                    if live.adapters.contains(&adapter)
                        && live.visible
                        && live.automatic_discovery
                        && live.active.is_none()
                    {
                        live.nearby.record(generation, &adapter, hits);
                    }
                });
            }
        }
        drop(live);
        if dirty {
            self.changed("device_changed");
        }
    }
}
