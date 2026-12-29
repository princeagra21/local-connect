use super::*;
use anyhow::bail;
use lc_lan::{self as lan, Link};
use std::sync::atomic::Ordering;
use tokio::{
    sync::Semaphore,
    time::{sleep, timeout},
};

const SECOND: Duration = Duration::from_secs(1);
const CONSENT: Duration = Duration::from_secs(60);
impl Pending {
    fn outgoing(request: String, id: String, stop: CancellationToken) -> Self {
        Self {
            view: Pair {
                request,
                id,
                incoming: false,
                name: String::new(),
                code: String::new(),
                step: "looking".into(),
                deadline: None,
            },
            decision: None,
            stop,
        }
    }
}
impl Hub {
    fn net(&self) -> Result<Arc<Network>> {
        self.network.lock().unwrap().clone().ok_or_else(|| {
            anyhow!("Open Settings and enable a trusted local network on both computers.")
        })
    }
    fn grant_net(&self, grant: Id) -> Result<Arc<Network>> {
        if let Some(net) = self.live.lock().unwrap().direct.get(&grant).cloned() {
            return Ok(net);
        }
        self.net()
    }
    pub async fn run(self: Arc<Self>) {
        let mut ticks = 0u32;
        loop {
            if self.shutdown.is_cancelled() {
                break;
            }
            let (adapters, unlocked) =
                tokio::task::spawn_blocking(|| (win::networks(), win::unlocked()))
                    .await
                    .unwrap_or_default();
            if self.update_networks(adapters, unlocked, ticks.is_multiple_of(10)) {
                ticks = 0;
            }
            self.poll_nearby(unlocked);
            if ticks.is_multiple_of(10) {
                let expired = self.db.lock().unwrap().expire_pending().unwrap_or(0);
                if expired > 0 {
                    self.notice("Pairing confirmation expired. Add the computer again.");
                }
            }
            if ticks.is_multiple_of(2) {
                self.check_devices(ticks % 20 == 10);
            }
            ticks = ticks.wrapping_add(1);
            tokio::select! {_=self.shutdown.cancelled()=>break,_=sleep(SECOND)=>{}}
        }
    }
    pub(super) async fn listen(
        self: Arc<Self>,
        endpoint: quinn::Endpoint,
        ip: std::net::Ipv4Addr,
        prefix: u32,
    ) {
        let slots = Arc::new(Semaphore::new(16));
        while let Some(incoming) = endpoint.accept().await {
            if !lan::on_link(ip, prefix, incoming.remote_address()) {
                incoming.ignore();
                continue;
            }
            let Ok(permit) = slots.clone().try_acquire_owned() else {
                incoming.refuse();
                continue;
            };
            let hub = self.clone();
            tokio::spawn(async move {
                let _permit = permit;
                if let Ok(Ok(link)) = timeout(3 * SECOND, async {
                    lan::accept(incoming.await?, &hub.me).await
                })
                .await
                {
                    let _ = hub.route(link).await;
                }
            });
        }
    }
    fn readiness(&self, live: &Live, key: Key, grant: Id) -> Result<Status> {
        if !self.db.lock().unwrap().allowed(key, grant)? {
            return Ok(Status::Revoked);
        }
        if live.paused {
            return Ok(Status::Paused);
        }
        if !win::unlocked() {
            return Ok(Status::Locked);
        }
        if live.active.is_some() || live.pair.is_some() {
            return Ok(Status::Busy);
        }
        Ok(Status::Online)
    }
    pub(super) async fn route(self: Arc<Self>, mut link: Link) -> Result<()> {
        let key = link.claim.key;
        let result = match link.claim.action {
            Action::Pair => return self.host_pair(link).await,
            Action::Probe(grant) => self.readiness(&self.live.lock().unwrap(), key, grant)?,
            Action::Remove(grant) => {
                let live = self.live.lock().unwrap();
                if let Some(a) = &live.active {
                    if a.host && a.grant == grant && self.db.lock().unwrap().allowed(key, grant)? {
                        a.stop.cancel();
                    }
                }
                self.db.lock().unwrap().revoke(key, grant)?;
                drop(live);
                self.changed("grant_revoked");
                Status::Revoked
            }
            Action::Resume { grant, previous } => {
                let mut live = self.live.lock().unwrap();
                let state = self.readiness(&live, key, grant)?;
                if state != Status::Busy
                    || !live.active.as_ref().is_some_and(|a| {
                        a.host
                            && a.grant == grant
                            && !a.stop.is_cancelled()
                            && a.session == previous
                    })
                {
                    Status::Denied
                } else if live.resume.as_ref().is_some_and(|slot| slot.0 == previous) {
                    let (_, tx) = live.resume.take().unwrap();
                    let _ = tx.send(link);
                    return Ok(());
                } else {
                    Status::Busy
                }
            }
            Action::Open(grant) => {
                let (status, active) = {
                    let mut live = self.live.lock().unwrap();
                    let status = self.readiness(&live, key, grant)?;
                    let mut active = None;
                    if status == Status::Online {
                        // Use the name verified at consent rather than an unverified new alias.
                        let name = self
                            .db
                            .lock()
                            .unwrap()
                            .access()?
                            .into_iter()
                            .find(|a| a.grant == token(grant))
                            .ok_or_else(|| anyhow!("Grant missing."))?
                            .name;
                        let a = Active::new(grant, true, name, link.claim.request);
                        live.active = Some(a.clone());
                        active = Some(a);
                    }
                    (status, active)
                };
                if let Some(active) = active {
                    self.changed("session_changed");
                    return self.run_session(active, link, key).await;
                }
                status
            }
        };
        link.reply(Answer::State(result)).await?;
        link.finish().await;
        Ok(())
    }
    fn check_devices(self: &Arc<Self>, rediscover: bool) {
        if self.net().is_err() && self.live.lock().unwrap().direct.is_empty() {
            return;
        }
        for removal in [false, true] {
            let list = self.db.lock().unwrap().saved(removal).unwrap_or_default();
            for saved in list {
                if saved.pending && self.live.lock().unwrap().pair.is_some() {
                    continue;
                }
                if !removal
                    && self
                        .live
                        .lock()
                        .unwrap()
                        .active
                        .as_ref()
                        .is_some_and(|a| !a.host && a.grant == saved.grant)
                {
                    continue;
                }
                let hub = self.clone();
                let Ok(net) = self.grant_net(saved.grant) else {
                    continue;
                };
                tokio::spawn(async move {
                    let id = saved.grant;
                    let action = if removal {
                        Action::Remove(id)
                    } else {
                        Action::Probe(id)
                    };
                    let refresh = rediscover
                        && hub
                            .live
                            .lock()
                            .unwrap()
                            .statuses
                            .get(&id)
                            .is_none_or(|(s, _)| matches!(s, Status::Checking | Status::Offline));
                    let result = timeout(Duration::from_millis(1750), async {
                        let (mut link, t) = net.saved(&hub.me, &saved, action, refresh).await?;
                        Ok::<_, anyhow::Error>((link.answer().await?, t))
                    })
                    .await;
                    let status = match result {
                        Ok(Ok((Answer::State(s), t))) => {
                            if !removal {
                                let mut db = hub.db.lock().unwrap();
                                if s == Status::Revoked && saved.pending {
                                    let _ = db.remove(id);
                                }
                                if matches!(
                                    s,
                                    Status::Online | Status::Busy | Status::Paused | Status::Locked
                                ) {
                                    let _ = db.verified(id, &t.addr.to_string());
                                }
                            }
                            s
                        }
                        Ok(Err(e)) if e.to_string() == Status::Changed.reason() => Status::Changed,
                        _ => Status::Offline,
                    };
                    if removal {
                        let ok = status == Status::Revoked;
                        let _ = hub.db.lock().unwrap().removed(id, ok);
                        if ok {
                            hub.live.lock().unwrap().direct.remove(&id);
                            hub.notice("Remote access removed.");
                        }
                    } else if hub
                        .grant_net(id)
                        .is_ok_and(|active| Arc::ptr_eq(&active, &net))
                    {
                        let mut live = hub.live.lock().unwrap();
                        let entry = live.statuses.entry(id).or_insert((Status::Checking, 0));
                        if status == Status::Offline {
                            entry.1 = entry.1.saturating_add(1);
                            if entry.1 < 3 {
                                return;
                            }
                        } else {
                            entry.1 = 0;
                        }
                        let dirty = entry.0 != status || saved.pending;
                        entry.0 = status;
                        drop(live);
                        if dirty {
                            hub.changed("device_changed");
                        }
                    }
                });
            }
        }
    }
    fn end_pair(&self, request: &str, err: Option<String>) {
        let mut l = self.live.lock().unwrap();
        if l.pair.as_ref().is_some_and(|p| p.view.request == request) {
            l.pair = None;
            l.notice = err.map(Notice::PairFailed);
        }
        drop(l);
        self.changed("pairing_changed");
    }
    fn accept_request(
        &self,
        link: &Link,
    ) -> Result<(CancellationToken, oneshot::Receiver<bool>), Status> {
        let mut live = self.live.lock().unwrap();
        if live.paused {
            return Err(Status::Paused);
        }
        if !win::unlocked() {
            return Err(Status::Locked);
        }
        if live.active.is_some()
            || live.pair.is_some()
            || live.last_prompt.is_some_and(|at| at.elapsed() < 8 * SECOND)
        {
            return Err(Status::Busy);
        }
        let code = link.code().map_err(|_| Status::Denied)?;
        let stop = CancellationToken::new();
        let (tx, rx) = oneshot::channel();
        live.last_prompt = Some(Instant::now());
        live.pair = Some(Pending {
            view: Pair {
                request: token(link.claim.request),
                incoming: true,
                id: public_id(&link.claim.key),
                name: link.claim.name.clone(),
                step: "verify".into(),
                deadline: Some(Instant::now() + CONSENT),
                code,
            },
            decision: Some(tx),
            stop: stop.clone(),
        });
        Ok((stop, rx))
    }
    async fn host_pair(&self, mut link: Link) -> Result<()> {
        let request = link.claim.request;
        let (stop, rx) = match self.accept_request(&link) {
            Ok(res) => res,
            Err(s) => {
                link.reply(Answer::State(s)).await?;
                link.finish().await;
                return Ok(());
            }
        };
        self.changed("incoming_request");
        let conn = link.conn.clone();
        let consent = async {
            link.reply(Answer::Verify(self.me.name.clone())).await?;
            let (local, remote) = tokio::try_join!(
                async { rx.await.map_err(anyhow::Error::from) },
                lan::recv::<Confirm>(&mut link.rx)
            )?;
            ensure!(local && remote == Confirm::Match(request));
            let grant = nonce();
            link.reply(Answer::Offer(grant)).await?;
            ensure!(lan::recv::<Confirm>(&mut link.rx).await? == Confirm::Commit(request, grant));
            Ok::<Id, anyhow::Error>(grant)
        };
        let result = tokio::select! {biased;
            _=stop.cancelled()=>None,
            _=conn.closed()=>None,
            r=timeout(CONSENT,consent)=>r.ok().and_then(Result::ok)
        };
        let granted = result.filter(|g| {
            let live = self.live.lock().unwrap();
            !stop.is_cancelled()
                && !live.paused
                && live.active.is_none()
                && win::unlocked()
                && self
                    .db
                    .lock()
                    .unwrap()
                    .allow(link.claim.key, &link.claim.name, *g)
                    .is_ok()
        });
        let waiting = self
            .live
            .lock()
            .unwrap()
            .pair
            .as_ref()
            .is_some_and(|p| p.view.step == "waiting");
        self.end_pair(&token(request), None);
        if granted.is_some() {
            self.notice("Paired. Start the session on the other PC. Manage its access in My ID.");
        } else if waiting && !stop.is_cancelled() {
            self.notice("Pairing ended before both computers confirmed. No access was saved.");
        }
        link.reply(
            granted
                .map(Answer::Granted)
                .unwrap_or(Answer::State(Status::Denied)),
        )
        .await?;
        link.finish().await;
        Ok(())
    }
    pub fn begin(self: &Arc<Self>, id: &str, address: Option<&str>) -> Result<Option<String>> {
        let id = normalize(id)?;
        ensure!(
            id != self.me.id(),
            "This is your own ID. Use My ID on the other computer."
        );
        let stop = CancellationToken::new();
        let request = token(nonce());
        let direct = address
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::parse::<std::net::Ipv4Addr>)
            .transpose()
            .map_err(|_| anyhow!("Enter the IPv4 address from My ID on the other PC."))?;
        let net;
        {
            let mut live = self.live.lock().unwrap();
            ensure!(
                live.pair.is_none() && live.active.is_none(),
                Status::Busy.reason()
            );
            let saved = self
                .db
                .lock()
                .unwrap()
                .saved(false)?
                .into_iter()
                .find(|s| public_id(&s.key) == id);
            if let Some(ip) = direct {
                ensure!(
                    !live.adapters.iter().any(|a| a.ip == ip),
                    "Enter the other PC’s address."
                );
                net = match self.net() {
                    Ok(n) if n.direct(address).is_ok() && saved.is_none() => n,
                    _ => Network::outbound(&live.adapters, ip)?,
                };
            } else if let Some(s) = &saved {
                return Ok(Some(token(s.grant)));
            } else {
                net = self.net()?;
            }
            if let Some(s) = saved {
                live.statuses.remove(&s.grant);
                live.direct.insert(s.grant, net);
                drop(live);
                self.changed("device_changed");
                return Ok(Some(token(s.grant)));
            }
            live.notice = None;
            live.pair = Some(Pending::outgoing(request.clone(), id.clone(), stop.clone()));
        }
        self.changed("pairing_changed");
        let hub = self.clone();
        tokio::spawn(async move {
            let outcome = tokio::select! {biased;
                _=stop.cancelled()=>None,
                r=hub.client_pair(&id,direct,net)=>r.err().map(|e|e.to_string())
            };
            hub.end_pair(&request, outcome);
        });
        Ok(None)
    }
    async fn client_pair(
        &self,
        id: &str,
        direct: Option<std::net::Ipv4Addr>,
        net: Arc<Network>,
    ) -> Result<()> {
        let hints = {
            let live = self.live.lock().unwrap();
            let mut targets = direct
                .and_then(|ip| {
                    live.search
                        .as_ref()
                        .map(|s| s.hints(id, ip, &live.adapters))
                })
                .unwrap_or_default();
            if let Some(ip) = direct {
                targets.extend(live.nearby.hints(id, ip));
            }
            targets
        };
        let (link, t) = timeout(9 * SECOND, net.pair(&self.me, id, direct, &hints))
            .await
            .map_err(|_| anyhow!(Status::Offline.reason()))??;
        self.confirm_peer(link, t, net).await
    }
    async fn confirm_peer(&self, mut link: Link, t: lan::Target, net: Arc<Network>) -> Result<()> {
        let (mut link, name) = timeout(5 * SECOND, async {
            match link.answer().await? {
                Answer::Verify(n) => Ok((link, label(&n)?)),
                Answer::State(s) => bail!(s.reason()),
                _ => bail!("Unexpected pairing reply."),
            }
        })
        .await
        .map_err(|_| anyhow!(Status::Offline.reason()))??;
        let (tx, rx) = oneshot::channel();
        {
            let mut l = self.live.lock().unwrap();
            let p = l.pair.as_mut().ok_or_else(|| anyhow!("Pairing closed."))?;
            ensure!(
                !p.view.incoming
                    && p.view.step == "looking"
                    && p.view.id == public_id(&t.key)
                    && !p.stop.is_cancelled(),
                "Pairing request changed. Check the ID and try again."
            );
            p.view.name = name.clone();
            p.view.code = link.code()?;
            p.view.step = "verify".into();
            p.view.deadline = Some(Instant::now() + CONSENT);
            p.decision = Some(tx);
        }
        self.changed("pairing_changed");
        timeout(CONSENT, async {
            tokio::select! {
                r=rx=>ensure!(r?),
                _=link.answer()=>bail!(Status::Denied.reason())
            }
            let req = link.claim.request;
            lan::send(&mut link.tx, &Confirm::Match(req)).await?;
            let Answer::Offer(grant) = link.answer().await? else {
                bail!(Status::Denied.reason())
            };
            self.db.lock().unwrap().stage(&Saved {
                key: t.key,
                grant,
                name,
                addr: t.addr.to_string(),
                cert: t.cert,
                pending: true,
            })?;
            if net.only.is_some() {
                let mut live = self.live.lock().unwrap();
                ensure!(live.pair.as_ref().is_some_and(|p| !p.stop.is_cancelled()));
                live.direct.insert(grant, net.clone());
            }
            lan::send(&mut link.tx, &Confirm::Commit(req, grant)).await?;
            match link.answer().await? {
                Answer::Granted(g) if grant == g => {
                    self.db.lock().unwrap().verified(g, &t.addr.to_string())?
                }
                _ => {
                    self.db.lock().unwrap().remove(grant)?;
                    self.live.lock().unwrap().direct.remove(&grant);
                    bail!(Status::Denied.reason())
                }
            }
            Ok::<(), anyhow::Error>(())
        })
        .await
        .map_err(|_| anyhow!(Status::Denied.reason()))?
    }
    // A locked Windows desktop cannot be shared by this user-mode process.
    // Confirm the displayed LAN address using a fresh authenticated probe.
    // The separate Windows client still has to authenticate the RDP endpoint.
    pub async fn locked_target(
        &self,
        grant: &str,
        displayed: std::net::Ipv4Addr,
    ) -> Result<std::net::Ipv4Addr> {
        let id = parse(grant)?;
        let check = || -> Result<Saved> {
            let live = self.live.lock().unwrap();
            ensure!(
                live.active.is_none() && live.pair.is_none(),
                Status::Busy.reason()
            );
            ensure!(
                live.statuses
                    .get(&id)
                    .is_some_and(|v| v.0 == Status::Locked),
                "Status changed. Open this computer again."
            );
            let saved = self.saved(id)?;
            ensure!(
                displayed.is_private()
                    && saved
                        .addr
                        .parse::<std::net::SocketAddrV4>()
                        .is_ok_and(|a| *a.ip() == displayed),
                "Address changed. Check the computer again."
            );
            Ok(saved)
        };
        let saved = check()?;
        let net = self.grant_net(id)?;
        let (answer, target) = timeout(4 * SECOND, async {
            let (mut link, target) = net
                .saved(&self.me, &saved, Action::Probe(id), false)
                .await?;
            Ok::<_, anyhow::Error>((link.answer().await?, target))
        })
        .await
        .map_err(|_| anyhow!(Status::Offline.reason()))??;
        ensure!(
            matches!(answer, Answer::State(Status::Locked))
                && target.addr.ip() == displayed
                && target.key == saved.key
                && Arc::ptr_eq(&self.grant_net(id)?, &net)
                && check()?.key == saved.key
                && win::unlocked(),
            "The computer or its status changed. Check Devices again."
        );
        Ok(displayed)
    }
    pub fn open(self: &Arc<Self>, grant: &str, address: Option<std::net::Ipv4Addr>) -> Result<()> {
        let g = parse(grant)?;
        let active = {
            let mut l = self.live.lock().unwrap();
            if let Some(a) = &l.active {
                ensure!(a.grant == g && !a.host, Status::Busy.reason());
                a.focus.store(true, Ordering::Release);
                return Ok(());
            }
            ensure!(l.pair.is_none(), Status::Busy.reason());
            let saved = self.saved(g)?;
            let status = l.statuses.get(&g).map(|v| v.0).unwrap_or(Status::Checking);
            if let Some(ip) = address {
                // A deliberate reconnect to one known computer, without enabling
                // discovery or listening on the controller's public interface.
                ensure!(
                    matches!(status, Status::Offline | Status::Online | Status::Checking),
                    status.reason()
                );
                let route = Network::outbound(&l.adapters, ip)?;
                l.direct.insert(g, route);
                l.statuses.remove(&g);
            } else {
                ensure!(
                    (l.lan || l.direct.contains_key(&g))
                        && matches!(status, Status::Online | Status::Checking),
                    status.reason()
                );
            }
            l.notice = None;
            let a = Active::new(g, false, saved.name, nonce());
            l.active = Some(a.clone());
            a
        };
        self.changed("session_changed");
        let hub = self.clone();
        tokio::spawn(async move {
            let result = tokio::select! {
                _=active.stop.cancelled()=>Ok(()),
                result=timeout(7*SECOND,hub.connect(&active))=>match result{
                    Ok(Ok((link,key)))=>{let _=hub.run_session(active,link,key).await;return},
                    Ok(Err(e))=>Err(e),
                    Err(_)=>Err(anyhow!(Status::Offline.reason()))
                }
            };
            hub.clear_active(&active, result.err().map(|e| e.to_string()));
        });
        Ok(())
    }
    async fn connect(&self, a: &Active) -> Result<(Link, Key)> {
        let s = self.saved(a.grant)?;
        let net = self.grant_net(a.grant)?;
        let (mut link, target) = net
            .saved(&self.me, &s, Action::Open(a.grant), net.only.is_some())
            .await?;
        match link.answer().await? {
            Answer::Ready {
                codec: Codec::H264 | Codec::Jpeg,
                input: true,
                clipboard: true,
            } => {
                self.db
                    .lock()
                    .unwrap()
                    .verified(a.grant, &target.addr.to_string())?;
                Ok((link, s.key))
            }
            Answer::State(s) => bail!(s.reason()),
            _ => bail!(Status::Update.reason()),
        }
    }
    fn clear_active(&self, a: &Active, error: Option<String>) {
        a.stop.cancel();
        let mut live = self.live.lock().unwrap();
        if let Some(stats) = a.progress.summary(a.host) {
            live.last_session = Some(stats);
        }
        live.active = None;
        live.resume = None;
        if !a.host {
            live.statuses.remove(&a.grant);
        }
        if let Some(msg) = error {
            live.notice = Some(Notice::Info(msg));
        }
        drop(live);
        self.changed("session_changed")
    }

    async fn resume(&self, a: &Active) -> Result<Link> {
        if a.host {
            let (tx, rx) = oneshot::channel();
            self.live.lock().unwrap().resume = Some((a.session, tx));
            let cancel = a.stop.clone();
            let guard = cancel.child_token();
            let alive = guard.clone();
            let name = a.name.clone();
            let window = tokio::task::spawn_blocking(move || {
                let Ok(w) = win::Surface::create(true, &name) else {
                    cancel.cancel();
                    return;
                };
                w.note("Reconnecting… Input and clipboard paused");
                while !alive.is_cancelled() {
                    if w.pump(false).is_err() || !win::unlocked() {
                        cancel.cancel();
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(45));
                }
            });
            let received = rx.await;
            guard.cancel();
            let _ = window.await;
            ensure!(!a.stop.is_cancelled() && win::unlocked());
            return Ok(received?);
        }
        // Resume can never create a new session. The host must have a live
        // recovery slot for exactly the previous connection and grant.
        loop {
            sleep(Duration::from_millis(400)).await;
            ensure!(win::unlocked());
            let saved = self.saved(a.grant)?;
            let Ok(net) = self.grant_net(a.grant) else {
                continue;
            };

            let action = Action::Resume {
                grant: a.grant,
                previous: a.session,
            };
            let Ok(Ok((mut link, _))) =
                timeout(2 * SECOND, net.saved(&self.me, &saved, action, true)).await
            else {
                continue;
            };
            match timeout(2 * SECOND, link.answer()).await {
                Ok(Ok(Answer::Ready {
                    clipboard: true,
                    input: true,
                    ..
                })) => return Ok(link),
                Ok(Ok(Answer::State(Status::Busy))) => continue,
                _ => bail!("Session ended. Open the computer again when it is available."),
            }
        }
    }
    async fn run_session(&self, mut a: Active, mut link: Link, key: Key) -> Result<()> {
        let error = loop {
            if a.stop.is_cancelled() {
                break None;
            }
            let sid = link.claim.request;
            a.session = sid;
            a.progress = Default::default();
            a.phase = "Connecting".into();
            self.live.lock().unwrap().active = Some(a.clone());
            let _ = self.db.lock().unwrap().start(sid, key, a.host, a.grant);
            let conn = link.conn.clone();
            let mut attempt = a.clone();
            attempt.stop = a.stop.child_token();
            let result = session::run(self, &attempt, link).await;
            let stats = conn.stats().udp_tx.bytes + conn.stats().udp_rx.bytes;
            let _ = self.db.lock().unwrap().end(
                sid,
                if matches!(result, Ok(false)) {
                    "closed"
                } else {
                    "interrupted"
                },
                stats,
            );
            match result {
                Ok(false) => break None,
                Err(e) => break Some(e.to_string()),
                Ok(true) => (),
            }
            if a.stop.is_cancelled() {
                break None;
            }
            if let Some(s) = self.live.lock().unwrap().active.as_mut() {
                s.phase = "Reconnecting".into();
            }
            self.changed("session_changed");
            let retry = tokio::select! {biased;
                _=a.stop.cancelled()=>break None,
                r=timeout(10*SECOND,self.resume(&a))=>r
            };
            match retry {
                Ok(Ok(new)) => link = new,
                Ok(Err(e)) => break Some(e.to_string()),
                Err(_) => {
                    break Some(
                        "Could not reconnect within 10 seconds. Open the device again.".into(),
                    )
                }
            }
        };
        self.clear_active(&a, error);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[tokio::test]
    async fn locked_sign_in_requires_current_saved_grant_and_address() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let hub = Hub::load(dir.path().into(), Box::new(|_, _| {}))?;
        let peer = Identity::new("Guest PC", Identity::generate()?)?;
        let grant = nonce();
        let id = token(grant);
        let ip = Ipv4Addr::new(192, 168, 22, 30);
        let addr = format!("{ip}:47181");
        let set = |status| {
            let mut live = hub.live.lock().unwrap();
            live.lan = true;
            live.statuses.insert(grant, (status, 0));
        };
        set(Status::Locked);
        assert!(hub.locked_target(&id, ip).await.is_err());
        hub.db.lock().unwrap().stage(&Saved {
            grant,
            name: peer.name,
            key: peer.key,
            cert: peer.cert,
            addr: addr.clone(),
            pending: true,
        })?;
        assert!(hub.locked_target(&id, ip).await.is_err());
        hub.db.lock().unwrap().verified(grant, &addr)?;
        assert_eq!(hub.snapshot()?.devices[0].last_ip, Some(ip));
        assert!(hub
            .locked_target(&id, Ipv4Addr::new(192, 168, 22, 31))
            .await
            .unwrap_err()
            .to_string()
            .contains("Address changed"));
        for status in [
            Status::Revoked,
            Status::Busy,
            Status::Paused,
            Status::Online,
        ] {
            set(status);
            assert!(hub
                .locked_target(&id, ip)
                .await
                .unwrap_err()
                .to_string()
                .contains("Status changed"));
        }
        set(Status::Locked);
        // Even a verified saved entry needs a fresh network probe.
        assert!(hub.locked_target(&id, ip).await.is_err());
        assert!(hub.snapshot()?.active.is_none());
        Ok(())
    }

    // Both pairing state machines, disposable Windows user data, localhost only.
    // No LAN discovery, native desktop access, OS input or clipboard in this test.
    #[tokio::test]
    #[ignore = "requires unlocked Windows session for the ordinary consent checks"]
    async fn two_profiles_pair_restart_and_stream() -> Result<()> {
        ensure!(win::unlocked());
        let temp = tempfile::tempdir()?;
        let load = |name: &str| Hub::load(temp.path().join(name), Box::new(|_, _| {}));
        let host = load("receiver")?;
        let client = load("controller")?;
        let server = host.me.endpoint(Ipv4Addr::LOCALHOST, 0)?;
        let ep = quinn::Endpoint::client((Ipv4Addr::LOCALHOST, 0).into())?;
        let target = lan::Target {
            display: None,
            addr: server.local_addr()?,
            key: host.me.key,
            cert: host.me.cert.clone(),
        };
        let req = token(nonce());
        client.live.lock().unwrap().pair = Some(Pending::outgoing(
            req.clone(),
            host.me.id(),
            CancellationToken::new(),
        ));
        timeout(8 * SECOND, async {
            let left = async {
                let link = lan::dial(&ep, &client.me, &target, Action::Pair).await?;
                client
                    .confirm_peer(link, target.clone(), Network::test_client())
                    .await?;
                client.end_pair(&req, None);
                Ok::<(), anyhow::Error>(())
            };
            let right = async {
                let link = lan::accept(server.accept().await.unwrap().await?, &host.me).await?;
                host.clone().route(link).await
            };
            let test_users = async {
                loop {
                    if let (Some(a), Some(b)) = (client.snapshot()?.pair, host.snapshot()?.pair) {
                        if a.step == "verify" && b.step == "verify" {
                            assert_eq!(a.code, b.code);
                            assert_eq!(a.id, host.me.id());
                            assert_eq!(b.id, client.me.id());
                            let ms = serde_json::to_value(&a)?["remaining_ms"].as_u64().unwrap();
                            assert!((1..=60000).contains(&ms));
                            host.decide(&b.request, true)?;
                            assert!(host.snapshot()?.access.is_empty());
                            assert_eq!(host.snapshot()?.pair.unwrap().step, "waiting");
                            client.decide(&a.request, true)?;
                            break;
                        }
                    }
                    sleep(Duration::from_millis(5)).await;
                }
                Ok::<(), anyhow::Error>(())
            };
            tokio::try_join!(left, right, test_users)
        })
        .await??;
        let row = client.snapshot()?;
        assert!(row.outbound && !row.lan && row.devices.len() == 1);
        let g = parse(&row.devices[0].grant)?;
        assert_eq!(host.snapshot()?.access[0].grant, token(g));
        assert_eq!(client.saved(g)?.key, host.me.key);
        drop(client);
        drop(host);

        let host = load("receiver")?;
        let client = load("controller")?;
        assert!(!client.snapshot()?.outbound);
        assert_eq!(client.saved(g)?.cert, target.cert);
        timeout(10 * SECOND, async {
            let (mut client_link, host_link) = tokio::try_join!(
                lan::dial(&ep, &client.me, &target, Action::Probe(g)),
                async { lan::accept(server.accept().await.unwrap().await?, &host.me).await }
            )?;
            let read = async {
                assert!(matches!(
                    client_link.answer().await?,
                    Answer::State(Status::Online)
                ));
                Ok::<(), anyhow::Error>(())
            };
            tokio::try_join!(read, host.clone().route(host_link))?;
            let (controller, receiver) = tokio::try_join!(
                lan::dial(&ep, &client.me, &target, Action::Open(g)),
                async { lan::accept(server.accept().await.unwrap().await?, &host.me).await }
            )?;
            assert_eq!(
                host.readiness(&host.live.lock().unwrap(), receiver.claim.key, g)?,
                Status::Online
            );
            session::synthetic_stream(g, controller, receiver).await?;
            host.revoke(&token(g))?;
            assert_eq!(
                host.readiness(&host.live.lock().unwrap(), client.me.key, g)?,
                Status::Revoked
            );
            Ok::<(), anyhow::Error>(())
        })
        .await??;
        Ok(())
    }
}
