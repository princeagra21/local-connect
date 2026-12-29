use super::*;
use lc_lan::{self as lan, Link, Target};
use std::net::{Ipv4Addr, SocketAddr};
use tokio::{
    task::{JoinHandle, JoinSet},
    time::{sleep, timeout},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Nearby {
    pub id: String,
    pub ip: Ipv4Addr,
    pub local_ip: Ipv4Addr,
    pub name: Option<String>,
    pub via: &'static str,
}

pub(super) struct Search {
    adapter: win::Adapter,
    when: Instant,
    targets: Vec<Target>,
}
impl Search {
    fn rows(&self) -> Vec<Nearby> {
        let mut rows: Vec<_> = self
            .targets
            .iter()
            .filter_map(|t| {
                let SocketAddr::V4(addr) = t.addr else {
                    return None;
                };
                Some(Nearby {
                    id: public_id(&t.key),
                    ip: *addr.ip(),
                    local_ip: self.adapter.ip,
                    name: t.display.clone(),
                    via: self.adapter.kind,
                })
            })
            .collect();
        rows.sort_by_key(|p| (p.ip, p.id.clone()));
        rows.dedup_by(|a, b| a.ip == b.ip && a.id == b.id);
        rows
    }
    pub(super) fn hints(&self, id: &str, ip: Ipv4Addr, adapters: &[win::Adapter]) -> Vec<Target> {
        if self.when.elapsed() > Duration::from_secs(90) || !adapters.contains(&self.adapter) {
            return Vec::new();
        }
        self.targets
            .iter()
            .filter(|t| t.addr.ip() == ip && public_id(&t.key) == id)
            .cloned()
            .collect()
    }
}

#[derive(Serialize)]
pub struct NetworkInfo {
    pub ip: Ipv4Addr,
    prefix: u32,
    index: u32,
    kind: &'static str,
    alias: String,
    profile: &'static str,
    enabled: bool,
    automatic: bool,
    rememberable: bool,
    pub listening: bool,
    // Opaque local token prevents a stale UI selection trusting a replacement network.
    network: String,
}
impl NetworkInfo {
    pub(super) fn new(a: &win::Adapter, live: &Live) -> Self {
        Self {
            ip: a.ip,
            prefix: a.prefix,
            index: a.index,
            kind: a.kind,
            alias: a.alias.clone(),
            profile: a.profile,
            enabled: live.enabled(a),
            rememberable: scope(a).is_some(),
            automatic: a.automatic,
            listening: live.listening.contains(a),
            network: token(a.identity),
        }
    }
}

// Do not remember an IP alone. A different Wi-Fi often uses the same subnet.
// The host portion can change during a normal DHCP renewal on this LAN.
fn scope(a: &win::Adapter) -> Option<String> {
    if a.automatic
        || a.identity == [0; 16]
        || !matches!(a.profile, "Public" | "Domain")
        || !a.ip.is_private()
        || !(8..=30).contains(&a.prefix)
    {
        return None;
    }
    let subnet = u32::from(a.ip) & (u32::MAX << (32 - a.prefix));
    Some(format!(
        "{}|{}|{}|{subnet}/{}",
        token(a.identity),
        a.kind,
        a.profile,
        a.prefix
    ))
}
impl Live {
    pub(super) fn enabled(&self, a: &win::Adapter) -> bool {
        a.automatic
            || self.trusted.contains(a)
            || scope(a).is_some_and(|s| self.remembered.contains(&s))
    }
}

struct Route {
    adapter: win::Adapter,
    endpoint: quinn::Endpoint,
    discovery: Option<Discovery>,
    responder: Option<JoinHandle<()>>,
}
impl Route {
    fn open(hub: &Arc<Hub>, adapter: win::Adapter) -> Result<Self> {
        let ip = adapter.ip;
        let prefix = adapter.prefix;
        let endpoint = hub
            .me
            .endpoint(ip, 47181)
            .or_else(|_| hub.me.endpoint(ip, 0))?;
        let port = endpoint.local_addr()?.port();
        let responder = lan::respond(&hub.me, ip, prefix, port).ok();
        let discovery = Discovery::new(&hub.me, ip, prefix, port).ok();
        ensure!(
            discovery.is_some() || responder.is_some(),
            "Cannot listen for device requests on this adapter."
        );
        tokio::spawn(hub.clone().listen(endpoint.clone(), ip, prefix));
        Ok(Self {
            adapter,
            endpoint,
            discovery,
            responder,
        })
    }
    fn close(&self) {
        if let Some(r) = &self.responder {
            r.abort();
        }
        self.endpoint.close(1u32.into(), b"network closed");
    }
}
impl Drop for Route {
    fn drop(&mut self) {
        self.close();
    }
}

pub(super) struct Network {
    // For an explicitly entered address on a controller, a client-only socket
    // can only talk to that peer. No passive discovery, inbound service or grant.
    pub(super) only: Option<Ipv4Addr>,
    paths: Vec<Arc<Route>>,
}

impl Hub {
    pub fn firewall_hint(&self, ip: Ipv4Addr) -> Result<(u16, bool, &'static str)> {
        let adapter = {
            let live = self.live.lock().unwrap();
            ensure!(
                live.active.is_none() && live.pair.is_none(),
                Status::Busy.reason()
            );
            live.adapters
                .iter()
                .find(|a| a.ip == ip)
                .cloned()
                .ok_or_else(|| anyhow!("Network changed. Check this LAN again."))?
        };
        let route = self
            .network
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|n| n.paths.iter().find(|p| p.adapter == adapter))
            .cloned();
        let port = route
            .as_ref()
            .and_then(|p| p.endpoint.local_addr().ok())
            .map_or(47181, |p| p.port());
        let lookup = route
            .as_ref()
            .is_some_and(|p| p.responder.as_ref().is_some_and(|r| !r.is_finished()));
        Ok((port, lookup, win::rule_hint(adapter.profile, port)))
    }
    // A Local Connect question on a current adapter. Direct mode is limited to
    // a single valid unicast address on that subnet and the app's fixed port.
    pub async fn find_pcs(
        &self,
        index: u32,
        ip: Ipv4Addr,
        network: &str,
        id: Option<&str>,
        direct: Option<&str>,
    ) -> Result<Vec<Nearby>> {
        let direct = direct
            .map(|s| s.trim().parse::<Ipv4Addr>())
            .transpose()
            .map_err(|_| {
                anyhow!("Enter just the other PC’s IPv4 address, without a slash or port.")
            })?;
        ensure!(
            direct.is_none() || id.is_none(),
            "Choose an ID or a direct address."
        );
        let id = id.map(normalize).transpose()?;
        ensure!(
            id.as_ref().is_none_or(|v| *v != self.me.id()),
            "Enter the ID from the other PC."
        );
        let adapter = {
            let mut live = self.live.lock().unwrap();
            ensure!(
                live.active.is_none() && live.pair.is_none(),
                Status::Busy.reason()
            );
            let adapter = live
                .adapters
                .iter()
                .find(|a| a.index == index && a.ip == ip && token(a.identity) == network)
                .cloned()
                .ok_or_else(|| anyhow!("Network changed. Select it again."))?;
            if let Some(peer) = direct {
                ensure!(
                    !live.adapters.iter().any(|a| a.ip == peer),
                    "That is this PC’s address. Enter the other computer’s Wi-Fi or Ethernet IP."
                );
                ensure!(lan::on_link(ip,adapter.prefix,(peer,47182).into()),
                    "{peer} is outside the selected LAN ({ip}/{}). Check the Wi-Fi subnet or choose another network.",adapter.prefix);
            }
            ensure!(
                live.last_search
                    .is_none_or(|at| at.elapsed() >= Duration::from_secs(2)),
                "A search just started. Try again in a moment."
            );
            live.last_search = Some(Instant::now());
            adapter
        };
        let mut targets = match direct {
            Some(peer) => lan::browse_at(ip, adapter.prefix, peer).await?,
            None => lan::nearby(ip, adapter.prefix, id.as_deref()).await?,
        };
        let mut live = self.live.lock().unwrap();
        ensure!(
            live.adapters.contains(&adapter) && !self.shutdown.is_cancelled(),
            "Network changed. Select it again."
        );
        ensure!(
            live.active.is_none() && live.pair.is_none(),
            Status::Busy.reason()
        );
        if direct.is_none() {
            // A short, new mDNS browser can miss a still-announced service.
            // Also use this adapter's ongoing DNS-SD view and recent UDP replies.
            let mut existing = live.nearby.recent_on(&adapter);
            if let Some(net) = self.network.lock().unwrap().as_ref() {
                existing.extend(
                    net.advertised()
                        .into_iter()
                        .filter(|(a, _)| a == &adapter)
                        .map(|(_, t)| t),
                );
            }
            for t in existing {
                if targets.len() >= 128 {
                    break;
                }
                if id.as_ref().is_none_or(|v| public_id(&t.key) == *v)
                    && !targets
                        .iter()
                        .any(|hit| hit.addr == t.addr && hit.key == t.key)
                {
                    targets.push(t);
                }
            }
        }
        targets
            .retain(|t| t.key != self.me.key && !live.adapters.iter().any(|a| a.ip == t.addr.ip()));
        if id.is_some() {
            lan::validate_targets(&targets, None)?;
        }
        if direct.is_some() && live.visible && live.automatic_discovery {
            live.nearby.record_search(&adapter, &targets);
        }
        let search = Search {
            adapter,
            targets,
            when: Instant::now(),
        };
        let rows = search.rows();
        live.search = Some(search);
        Ok(rows)
    }
    pub fn set_network(
        &self,
        index: u32,
        ip: Ipv4Addr,
        network: String,
        value: bool,
    ) -> Result<()> {
        let mut live = self.live.lock().unwrap();
        ensure!(
            live.active.is_none() && live.pair.is_none(),
            "Finish the current session or pairing first."
        );
        let adapter = live
            .adapters
            .iter()
            .find(|a| {
                a.ip == ip && a.index == index && token(a.identity) == network && !a.automatic
            })
            .cloned()
            .ok_or_else(|| anyhow!("Network changed. Check Settings again."))?;
        if let Some(scope) = scope(&adapter) {
            self.db.lock().unwrap().remember_lan(&scope, value)?;
            if value {
                live.remembered.insert(scope);
            } else {
                live.remembered.remove(&scope);
            }
        } else {
            live.trusted.retain(|a| a != &adapter);
            if value {
                live.trusted.push(adapter);
            }
        }
        live.nearby.reset();
        drop(live);
        self.changed("device_changed");
        Ok(())
    }
    pub fn forget_lans(&self) -> Result<()> {
        let mut live = self.live.lock().unwrap();
        ensure!(
            live.active.is_none() && live.pair.is_none(),
            Status::Busy.reason()
        );
        self.db.lock().unwrap().forget_lans()?;
        live.remembered.clear();
        live.trusted.clear();
        live.nearby.reset();
        drop(live);
        self.changed("device_changed");
        Ok(())
    }
    pub(super) fn update_networks(
        self: &Arc<Self>,
        adapters: Vec<win::Adapter>,
        unlocked: bool,
        retry: bool,
    ) -> bool {
        let (enabled, changed, refresh) = {
            let mut live = self.live.lock().unwrap();
            live.trusted.retain(|a| adapters.contains(a));
            let enabled: Vec<_> = adapters
                .iter()
                .filter(|a| live.enabled(a))
                .cloned()
                .collect();
            let changed = live.adapters != adapters;
            if changed {
                live.nearby.reset();
                live.search = None;
                live.direct.retain(|_, net| {
                    if net.paths.iter().all(|p| adapters.contains(&p.adapter)) {
                        true
                    } else {
                        net.close();
                        false
                    }
                });
                if let Some(p) = &live.pair {
                    p.stop.cancel();
                }
            }
            live.adapters = adapters;
            let refresh = live.listening.iter().any(|a| !enabled.contains(a))
                || (live.listening != enabled
                    && (retry || changed || live.listening.len() < enabled.len()));
            if !unlocked {
                if let Some(a) = &live.active {
                    a.stop.cancel();
                }
                if let Some(p) = &live.pair {
                    p.stop.cancel();
                }
            }
            (enabled, changed, refresh)
        };
        if !refresh {
            if changed {
                self.changed("device_changed");
            }
            return false;
        }
        let mut paths = Vec::new();
        let old = self.network.lock().unwrap().clone();
        if let Some(old) = &old {
            for path in &old.paths {
                if !enabled.contains(&path.adapter) {
                    path.close();
                }
            }
        }
        for adapter in &enabled {
            let existing = old
                .as_ref()
                .and_then(|n| n.paths.iter().find(|p| p.adapter == *adapter))
                .cloned();
            if let Some(route) =
                existing.or_else(|| Route::open(self, adapter.clone()).ok().map(Arc::new))
            {
                paths.push(route);
            }
        }
        let listening: Vec<_> = paths.iter().map(|p| p.adapter.clone()).collect();
        let mut live = self.live.lock().unwrap();
        if self.shutdown.is_cancelled() {
            return false;
        }
        // A user may have forgotten a LAN while its sockets were opening.
        if live
            .adapters
            .iter()
            .filter(|a| live.enabled(a))
            .ne(enabled.iter())
        {
            return false;
        }
        if live.listening == listening && !changed {
            return false;
        }
        if let Some(p) = &live.pair {
            p.stop.cancel();
        }
        live.listening = listening;
        live.lan = !paths.is_empty();
        live.statuses.clear();
        *self.network.lock().unwrap() = if live.lan {
            Some(Arc::new(Network { paths, only: None }))
        } else {
            None
        };
        drop(live);
        self.changed("device_changed");
        true
    }
}

impl Network {
    pub(super) fn advertised(&self) -> Vec<(win::Adapter, Target)> {
        self.paths
            .iter()
            .filter_map(|r| r.discovery.as_ref().map(|d| (r, d)))
            .flat_map(|(r, d)| {
                d.neighbors()
                    .into_iter()
                    .map(move |t| (r.adapter.clone(), t))
            })
            .collect()
    }
    // Used only for the isolated post-discovery integration test. No LAN paths.
    #[cfg(test)]
    pub(super) fn test_client() -> Arc<Self> {
        Arc::new(Self {
            only: Some(Ipv4Addr::LOCALHOST),
            paths: Vec::new(),
        })
    }
    pub(super) fn outbound(adapters: &[win::Adapter], peer: Ipv4Addr) -> Result<Arc<Self>> {
        ensure!(!adapters.is_empty(), "Connect to Ethernet or Wi-Fi first.");
        ensure!(
            !adapters.iter().any(|a| a.ip == peer),
            "Enter the other computer’s local IP."
        );
        let mut paths = Vec::new();
        let mut matched = false;
        for a in adapters
            .iter()
            .filter(|a| lan::on_link(a.ip, a.prefix, (peer, 47182).into()))
        {
            matched = true;
            if let Ok(endpoint) = quinn::Endpoint::client((a.ip, 0).into()) {
                paths.push(Arc::new(Route {
                    adapter: a.clone(),
                    endpoint,
                    discovery: None,
                    responder: None,
                }));
            }
        }
        if !matched {
            let local = adapters
                .iter()
                .min_by_key(|a| a.kind == "Hyper-V")
                .expect("nonempty adapter list");
            anyhow::bail!(
                "{peer} is outside the usable local subnets. This PC uses {} {}/{}. Check the other PC’s IP in My ID and use the same LAN.",
                local.kind, local.ip, local.prefix
            );
        }
        ensure!(
            !paths.is_empty(),
            "Could not open a local UDP socket. Check the network connection and retry."
        );
        Ok(Arc::new(Self {
            paths,
            only: Some(peer),
        }))
    }
    pub(super) fn close(&self) {
        for p in &self.paths {
            p.close()
        }
    }
    fn accepts(&self, path: &Route, addr: SocketAddr) -> bool {
        self.only.is_none_or(|ip| ip == addr.ip())
            && lan::on_link(path.adapter.ip, path.adapter.prefix, addr)
            && !self.paths.iter().any(|p| p.adapter.ip == addr.ip())
    }
    pub(super) fn direct(&self, address: Option<&str>) -> Result<Option<Ipv4Addr>> {
        let Some(txt) = address.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        let ip: Ipv4Addr = txt
            .parse()
            .map_err(|_| anyhow!("Enter the IPv4 address shown in My ID on the other PC."))?;
        ensure!(self.paths.iter().any(|p|self.accepts(p,(ip,47182).into())),
         "Use the other PC’s address on an enabled local subnet. Check Networks in Settings on both PCs.");
        Ok(Some(ip))
    }
    async fn candidates(
        &self,
        id: &str,
        direct: Option<Ipv4Addr>,
        saved: Option<&Saved>,
        query: bool,
    ) -> Result<Vec<(usize, Target)>> {
        let direct = self.only.or(direct);
        let pin = saved.map(|s| &s.key);
        let mut hits = Vec::new();
        let mut queries = JoinSet::new();
        for (i, path) in self.paths.iter().enumerate() {
            let (ip, prefix) = (path.adapter.ip, path.adapter.prefix);
            if direct.is_some_and(|v| !self.accepts(path, (v, 47182).into())) {
                continue;
            }
            if query {
                let id = id.to_owned();
                queries.spawn(async move {
                    (
                        i,
                        lan::lookup(ip, prefix, &id, direct)
                            .await
                            .unwrap_or_default(),
                    )
                });
            }
        }
        while let Some(reply) = queries.join_next().await {
            if let Ok((i, list)) = reply {
                hits.extend(list.into_iter().map(|t| (i, t)));
            }
        }
        for (i, path) in self.paths.iter().enumerate() {
            if let Some(d) = &path.discovery {
                hits.extend(d.find(id, pin)?.into_iter().map(|t| (i, t)));
            }
            if let Some(s) = saved {
                if let Ok(mut addr) = s.addr.parse::<SocketAddr>() {
                    // A user can supply a new local address after DHCP changes.
                    // Keep the previously verified key, certificate and port even
                    // if the router filters the discovery request.
                    if let Some(ip) = self.only {
                        addr.set_ip(ip.into());
                    }
                    hits.push((
                        i,
                        Target {
                            display: None,
                            addr,
                            cert: s.cert.clone(),
                            key: s.key,
                        },
                    ));
                }
            }
        }
        hits.retain(|(i, t)| {
            self.accepts(&self.paths[*i], t.addr) && direct.is_none_or(|a| a == t.addr.ip())
        });
        lan::validate_targets(
            &hits.iter().map(|(_, t)| t.clone()).collect::<Vec<_>>(),
            pin,
        )?;
        let mut seen = std::collections::HashSet::new();
        hits.retain(|(i, t)| seen.insert((*i, t.addr)));
        Ok(hits)
    }
    // Only the winning TLS handshake sends a signed application request. This keeps
    // simultaneous Wi-Fi and Ethernet responses from opening two approval dialogs.
    async fn connect_any(
        &self,
        me: &Identity,
        hits: Vec<(usize, Target)>,
        limit: Duration,
    ) -> Option<(quinn::Connection, Target)> {
        let mut attempts = JoinSet::new();
        for (i, t) in hits.into_iter().take(16) {
            let endpoint = self.paths[i].endpoint.clone();
            let key = me.key;
            attempts.spawn(async move {
                let c = lan::authenticate(&endpoint, key, &t).await.ok()?;
                Some((c, t))
            });
        }
        timeout(limit, async {
            while let Some(next) = attempts.join_next().await {
                if let Ok(Some(result)) = next {
                    return Some(result);
                }
            }
            None
        })
        .await
        .ok()
        .flatten()
    }
    pub(super) async fn pair(
        &self,
        me: &Identity,
        id: &str,
        direct: Option<Ipv4Addr>,
        hints: &[Target],
    ) -> Result<(Link, Target)> {
        let mut attempts = 0;
        for round in 0..9 {
            let mut hits = self.candidates(id, direct, None, round % 3 == 0).await?;
            if let Some(ip) = direct {
                for (i, path) in self.paths.iter().enumerate() {
                    for t in hints {
                        if t.addr.ip() == ip
                            && public_id(&t.key) == id
                            && self.accepts(path, t.addr)
                            && !hits
                                .iter()
                                .any(|(j, hit)| *j == i && hit.addr == t.addr && hit.key == t.key)
                        {
                            hits.push((i, t.clone()));
                        }
                    }
                }
                lan::validate_targets(
                    &hits.iter().map(|(_, t)| t.clone()).collect::<Vec<_>>(),
                    None,
                )?;
            }
            if !hits.is_empty() {
                attempts += 1;
                if let Some((c, t)) = self
                    .connect_any(me, hits, Duration::from_millis(1100))
                    .await
                {
                    return Ok((lan::claim_link(c, me, &t, Action::Pair).await?, t));
                }
                // Keep the specific firewall error inside client_pair's outer deadline.
                if attempts >= 3 {
                    break;
                }
            }
            sleep(Duration::from_millis(260)).await;
        }
        anyhow::bail!(if attempts > 0 {
            "PC found, but the secure session failed. On the other PC use My ID → Check firewall for the office LAN and confirm this copy is running."
        } else if direct.is_some() {
            "No reply at this IP. Check the physical LAN in My ID on the other PC, its firewall for this EXE, and Wi-Fi isolation."
        } else {
            "Computer unavailable. Check Networks in Settings on both PCs, then retry with the IP shown in My ID."
        })
    }
    pub(super) async fn saved(
        &self,
        me: &Identity,
        s: &Saved,
        action: Action,
        refresh: bool,
    ) -> Result<(Link, Target)> {
        let refresh = refresh
            || self.only.is_some_and(|ip| {
                s.addr
                    .parse::<SocketAddr>()
                    .is_ok_and(|addr| addr.ip() != ip)
            });
        let hits = self
            .candidates(&public_id(&s.key), None, Some(s), refresh)
            .await?;
        let (c, t) = self
            .connect_any(me, hits, Duration::from_millis(1000))
            .await
            .ok_or_else(|| anyhow!(Status::Offline.reason()))?;
        Ok((lan::claim_link(c, me, &t, action).await?, t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;
    fn adapter(kind: &'static str, ip: &str, prefix: u32, index: u32) -> win::Adapter {
        win::Adapter {
            ip: ip.parse().unwrap(),
            prefix,
            index,
            kind,
            alias: kind.into(),
            automatic: false,
            profile: "Public",
            identity: [index as u8; 16],
        }
    }
    fn route(me: &Identity, a: win::Adapter) -> Arc<Route> {
        Arc::new(Route {
            adapter: a,
            endpoint: me.endpoint(Ipv4Addr::LOCALHOST, 0).unwrap(),
            discovery: None,
            responder: None,
        })
    }
    #[test]
    fn search_results_are_short_lived_and_tied_to_the_current_lan() -> Result<()> {
        let peer = Identity::new("Office Wi-Fi", Identity::generate()?)?;
        let wired = adapter("Ethernet", "192.168.1.18", 24, 13);
        let target = Target {
            display: None,
            addr: "192.168.1.46:47181".parse()?,
            key: peer.key,
            cert: peer.cert.clone(),
        };
        let mut second = target.clone();
        second.addr.set_port(49900);
        let mut results = Search {
            adapter: wired.clone(),
            when: Instant::now(),
            targets: vec![target, second],
        };
        let rows = results.rows();
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.id, peer.id());
        let list = std::slice::from_ref(&wired);
        assert_eq!(results.hints(&row.id, row.ip, list).len(), 2);
        assert!(results.hints("000000000000", row.ip, list).is_empty());
        assert!(results
            .hints(&row.id, "192.168.1.47".parse()?, list)
            .is_empty());
        let mut replacement = wired.clone();
        replacement.identity = nonce();
        assert!(results.hints(&row.id, row.ip, &[replacement]).is_empty());
        results.when -= Duration::from_secs(91);
        assert!(results.hints(&row.id, row.ip, list).is_empty());
        Ok(())
    }
    #[tokio::test]
    async fn find_requires_a_current_adapter_and_never_grants_trust() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let hub = Hub::load(dir.path().into(), Box::new(|_, _| {}))?;
        let wired = adapter("Ethernet", "192.168.1.18", 24, 13);
        hub.update_networks(vec![wired.clone()], true, false);
        let token = token(wired.identity);
        assert!(hub
            .find_pcs(wired.index, wired.ip, "stale", None, None)
            .await
            .is_err());
        assert!(hub
            .find_pcs(wired.index, "192.168.1.99".parse()?, &token, None, None)
            .await
            .is_err());
        assert!(hub
            .find_pcs(wired.index, wired.ip, &token, Some("bad"), None)
            .await
            .is_err());
        assert!(hub
            .find_pcs(wired.index, wired.ip, &token, Some(&hub.me.id()), None)
            .await
            .is_err());
        for invalid in [
            "192.168.1.18",
            "192.168.1.0",
            "192.168.1.255",
            "192.168.2.10",
            "8.8.8.8",
            "192.168.1.44:80",
            "192.168.1.1/24",
            "192.168.1.4-20",
        ] {
            assert!(hub
                .find_pcs(wired.index, wired.ip, &token, None, Some(invalid))
                .await
                .is_err());
        }
        assert!(hub.live.lock().unwrap().last_search.is_none());
        let snapshot = hub.snapshot()?;
        assert!(!snapshot.lan && !snapshot.outbound && !snapshot.adapters[0].enabled);
        assert!(snapshot.pair.is_none() && snapshot.access.is_empty());
        Ok(())
    }
    #[tokio::test]
    async fn wired_wifi_and_vm_are_independent_routes() -> Result<()> {
        let me = Identity::new("Test", Identity::generate()?)?;
        let peer = Identity::new("Remote", Identity::generate()?)?;
        let net = Network {
            only: None,
            paths: vec![
                route(&me, adapter("Ethernet", "192.168.1.21", 24, 4)),
                route(&me, adapter("Wi-Fi", "192.168.1.31", 24, 5)),
                route(&me, adapter("Hyper-V", "172.22.48.1", 20, 6)),
            ],
        };
        assert!(net.direct(Some("  "))?.is_none());
        for invalid in [
            "127.0.0.1",
            "192.168.2.4",
            "192.168.1.31",
            "192.168.1.21",
            "172.22.64.1",
            "8.8.8.8",
            "10.0.0.2:47181",
            "::1",
        ] {
            assert!(net.direct(Some(invalid)).is_err());
        }
        for (addr, expected) in [("192.168.1.115", vec![0, 1]), ("172.22.55.101", vec![2])] {
            let saved = Saved {
                key: peer.key,
                cert: peer.cert.clone(),
                name: "Remote".into(),
                grant: nonce(),
                addr: format!("{addr}:47181"),
                pending: false,
            };
            let ip = net.direct(Some(addr))?;
            let hits = net.candidates(&peer.id(), ip, Some(&saved), false).await?;
            assert_eq!(hits.iter().map(|(i, _)| *i).collect::<Vec<_>>(), expected);
        }
        Ok(())
    }
    #[tokio::test]
    async fn wrong_subnet_points_to_the_office_adapter() -> Result<()> {
        let adapters = [
            adapter("Hyper-V", "172.22.48.1", 20, 4),
            adapter("Ethernet", "192.168.1.18", 24, 13),
        ];
        let msg = Network::outbound(&adapters, "192.168.2.52".parse()?)
            .err()
            .expect("different subnet")
            .to_string();
        assert!(msg.contains("Ethernet 192.168.1.18/24"));
        assert!(msg.contains("192.168.2.52"));
        assert!(Network::outbound(&[], "192.168.1.52".parse()?).is_err());
        Ok(())
    }
    #[tokio::test]
    async fn explicit_client_is_scoped_to_one_peer() -> Result<()> {
        let me = Identity::new("Test", Identity::generate()?)?;
        let a = adapter("Hyper-V", "172.22.55.20", 20, 4);
        let net = Network {
            only: Some("172.22.48.1".parse()?),
            paths: vec![route(&me, a.clone())],
        };
        assert!(net.direct(Some("172.22.48.1")).is_ok());
        assert!(net.direct(Some("172.22.48.2")).is_err());
        let peer = Identity::new("Moved", Identity::generate()?)?;
        let saved = Saved {
            key: peer.key,
            cert: peer.cert.clone(),
            name: "Moved".into(),
            grant: nonce(),
            addr: "172.22.48.7:47181".into(),
            pending: false,
        };
        let hits = net
            .candidates(&peer.id(), None, Some(&saved), false)
            .await?;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].1.addr, "172.22.48.1:47181".parse()?);
        assert_eq!(hits[0].1.key, peer.key);
        assert_eq!(hits[0].1.cert, peer.cert);
        assert!(Network::outbound(std::slice::from_ref(&a), a.ip).is_err());
        assert!(Network::outbound(&[a], "10.0.0.1".parse()?).is_err());
        Ok(())
    }
    #[test]
    fn lan_memory_requires_the_same_network_and_handles_dhcp_and_forget() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let start = || Hub::load(dir.path().into(), Box::new(|_, _| {}));
        let hub = start()?;
        let mut a = adapter("Wi-Fi", "192.168.1.21", 24, 4);
        hub.update_networks(vec![a.clone()], true, false);
        assert!(!hub.snapshot()?.adapters[0].enabled);
        let selection = token(a.identity);
        hub.set_network(a.index, a.ip, selection.clone(), true)?;
        assert!(hub.snapshot()?.adapters[0].enabled);
        assert_eq!(hub.snapshot()?.remembered_lans, 1);
        let trusted = a.clone();
        a.identity = nonce();
        hub.update_networks(vec![a.clone()], true, false);
        assert!(hub
            .set_network(a.index, a.ip, selection.clone(), true)
            .is_err());
        assert!(!hub.snapshot()?.adapters[0].enabled);
        assert!(!hub.snapshot()?.lan);
        drop(hub);
        let hub = start()?;
        let mut leased = trusted.clone();
        leased.ip = "192.168.1.90".parse()?;
        leased.index = 9;
        // Check the selection without ever opening incoming test sockets.
        let is_enabled = |a: &win::Adapter| hub.live.lock().unwrap().enabled(a);
        assert!(is_enabled(&leased));
        assert!(!is_enabled(&a));
        for other in [
            win::Adapter {
                ip: "192.168.2.90".parse()?,
                ..leased.clone()
            },
            win::Adapter {
                prefix: 23,
                ..leased.clone()
            },
            win::Adapter {
                kind: "Ethernet",
                ..leased.clone()
            },
            win::Adapter {
                profile: "Domain",
                ..leased.clone()
            },
        ] {
            assert!(!is_enabled(&other));
        }
        hub.live.lock().unwrap().adapters = vec![leased.clone()];
        hub.set_network(leased.index, leased.ip, selection, false)?;
        assert!(!is_enabled(&leased));
        drop(hub);
        assert!(!start()?.live.lock().unwrap().enabled(&trusted));
        Ok(())
    }
    #[test]
    fn unidentified_profile_stays_temporary_and_forget_all_survives_restart() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let start = || Hub::load(dir.path().into(), Box::new(|_, _| {}));
        let hub = start()?;
        let mut vm = adapter("Hyper-V", "172.27.16.2", 20, 8);
        vm.identity = [0; 16];
        vm.profile = "Unidentified";
        let a = adapter("Ethernet", "192.168.1.18", 24, 4);
        hub.update_networks(vec![vm.clone(), a.clone()], true, false);
        for nic in [&vm, &a] {
            hub.set_network(nic.index, nic.ip, token(nic.identity), true)?;
        }
        assert_eq!(hub.snapshot()?.remembered_lans, 1);
        assert!(hub.snapshot()?.adapters.iter().all(|v| v.enabled));
        hub.automatic_discovery(false)?;
        drop(hub);
        let hub = start()?;
        assert!(!hub.live.lock().unwrap().enabled(&vm));
        assert!(hub.live.lock().unwrap().enabled(&a));
        assert!(!hub.snapshot()?.automatic_discovery);
        hub.forget_lans()?;
        drop(hub);
        assert_eq!(start()?.snapshot()?.remembered_lans, 0);
        Ok(())
    }
    #[tokio::test]
    async fn reconnect_retains_only_verified_address_and_rejects_off_link() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let hub = Hub::load(dir.path().into(), Box::new(|_, _| {}))?;
        let peer = Identity::new("Saved", Identity::generate()?)?;
        let saved = Saved {
            key: peer.key,
            cert: peer.cert.clone(),
            addr: "172.22.48.1:47181".into(),
            grant: nonce(),
            name: "Saved".into(),
            pending: true,
        };
        let grant = token(saved.grant);
        hub.update_networks(vec![adapter("Hyper-V", "172.22.55.17", 20, 2)], true, false);
        hub.db.lock().unwrap().stage(&saved)?;
        assert!(hub.snapshot()?.devices[0].last_ip.is_none());
        assert!(hub.open(&grant, Some("172.22.48.1".parse()?)).is_err());
        hub.db.lock().unwrap().verified(saved.grant, &saved.addr)?;
        let row = hub.snapshot()?.devices.remove(0);
        assert_eq!(row.status, Status::Offline);
        assert_eq!(row.last_ip, Some("172.22.48.1".parse()?));
        for addr in ["172.22.55.17", "172.22.64.1", "1.1.1.1", "127.0.0.1"] {
            assert!(hub.open(&grant, Some(addr.parse()?)).is_err());
        }
        let state = hub.snapshot()?;
        assert!(!state.lan && !state.outbound && state.active.is_none());
        Ok(())
    }
    #[tokio::test]
    async fn second_endpoint_can_win_while_first_does_not_answer() -> Result<()> {
        let me = Identity::new("Test", Identity::generate()?)?;
        let peer = Identity::new("Remote", Identity::generate()?)?;
        let net = Network {
            only: None,
            paths: vec![
                route(&me, adapter("Wi-Fi", "192.168.1.2", 24, 4)),
                route(&me, adapter("Ethernet", "192.168.1.3", 24, 5)),
            ],
        };
        let silent = tokio::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let remote = peer.endpoint(Ipv4Addr::LOCALHOST, 0)?;
        let target = |addr| Target {
            display: None,
            addr,
            key: peer.key,
            cert: peer.cert.clone(),
        };
        let hits = vec![
            (0, target(silent.local_addr()?)),
            (1, target(remote.local_addr()?)),
        ];
        let (left, right) = tokio::join!(
            async {
                let (c, t) = net
                    .connect_any(&me, hits, Duration::from_secs(2))
                    .await
                    .ok_or_else(|| anyhow!("No connection"))?;
                assert_eq!(t.addr, remote.local_addr()?);
                lan::claim_link(c, &me, &t, Action::Pair).await
            },
            timeout(Duration::from_secs(3), async {
                lan::accept(remote.accept().await.unwrap().await?, &peer).await
            })
        );
        assert_eq!(left?.code()?, right??.code()?);
        Ok(())
    }
}
