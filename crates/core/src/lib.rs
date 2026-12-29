mod clipboard;
mod coordinator;
mod nearby;
pub use nearby::NetworkDevice;
mod network;
pub use network::Nearby;
use network::{Network, NetworkInfo};
const INVITE_SECONDS: u32 = 300;
mod session;

use anyhow::{anyhow, ensure, Result};
use lc_lan::{Discovery, Identity};
use lc_protocol::*;
use lc_storage::{Access, Saved, Store};
use lc_windows as win;
use qrcode::{Color, QrCode};
use serde::Serialize;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

#[derive(Serialize)]
pub struct Device {
    pub id: String,
    pub grant: String,
    pub name: String,
    pub status: Status,
    pub hint: String,
    pub last_ip: Option<std::net::Ipv4Addr>,
    pub nearby_ip: Option<std::net::Ipv4Addr>,
}
#[derive(Serialize, Clone)]
pub struct Pair {
    pub request: String,
    pub incoming: bool,
    pub id: String,
    pub name: String,
    pub code: String,
    pub step: String,
    #[serde(rename = "remaining_ms", serialize_with = "remaining_ms")]
    deadline: Option<Instant>,
}
// A refocus or UI refresh must not restart the time available to confirm.
fn remaining_ms<S: serde::Serializer>(
    end: &Option<Instant>,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    let remaining = end
        .map(|at| at.saturating_duration_since(Instant::now()))
        .unwrap_or_default();
    serializer.serialize_u64(remaining.as_millis() as u64)
}
enum Notice {
    Info(String),
    PairFailed(String),
}
#[derive(Serialize, Clone)]
pub struct ActiveInfo {
    pub grant: String,
    pub host: bool,
    pub name: String,
    pub phase: String,
}
#[derive(Serialize)]
pub struct Snapshot {
    pub revision: u64,
    pub id: String,
    pub name: String,
    pub paused: bool,
    pub startup: bool,
    pub lan: bool,
    pub outbound: bool,
    pub adapters: Vec<NetworkInfo>,
    pub nearby: Vec<Nearby>,
    pub network_devices: Vec<NetworkDevice>,
    pub automatic_discovery: bool,
    pub remembered_lans: usize,
    pub devices: Vec<Device>,
    pub access: Vec<Access>,
    pub pair: Option<Pair>,
    pub active: Option<ActiveInfo>,
    pub last_session: Option<session::SessionStats>,
    pub notice: Option<String>,
    pub retry_pairing: bool,
    pub explained: bool,
}
#[derive(Serialize)]
pub struct Invitation {
    pub size: usize,
    pub modules: Vec<bool>,
    pub seconds: u32,
}
struct Pending {
    view: Pair,
    decision: Option<oneshot::Sender<bool>>,
    stop: CancellationToken,
}
#[derive(Clone)]
struct Active {
    grant: Id,
    host: bool,
    name: String,
    phase: String,
    stop: CancellationToken,
    session: Id,
    focus: Arc<std::sync::atomic::AtomicBool>,
    progress: Arc<session::Progress>,
}
impl Active {
    fn new(grant: Id, host: bool, name: String, session: Id) -> Self {
        Self {
            grant,
            host,
            name,
            session,
            phase: "Connecting".into(),
            stop: CancellationToken::new(),
            focus: Default::default(),
            progress: Default::default(),
        }
    }
}
#[derive(Default)]
struct Live {
    resume: Option<(Id, oneshot::Sender<lc_lan::Link>)>,
    statuses: HashMap<Id, (Status, u8)>,
    direct: HashMap<Id, Arc<Network>>,
    pair: Option<Pending>,
    active: Option<Active>,
    last_session: Option<session::SessionStats>,
    notice: Option<Notice>,
    last_prompt: Option<Instant>,
    invite: Option<(Id, Instant)>,
    paused: bool,
    lan: bool,
    adapters: Vec<win::Adapter>,
    trusted: Vec<win::Adapter>,
    remembered: std::collections::HashSet<String>,
    automatic_discovery: bool,
    visible: bool,
    nearby: nearby::Directory,
    refreshed_lans: Vec<(win::Adapter, Instant)>,
    listening: Vec<win::Adapter>,
    search: Option<network::Search>,
    last_search: Option<Instant>,
}
pub type Notify = Box<dyn Fn(&str, u64) + Send + Sync>;
pub struct Hub {
    me: Identity,
    db: Mutex<Store>,
    live: Mutex<Live>,
    network: Mutex<Option<Arc<Network>>>,
    revision: AtomicU64,
    notify: Notify,
    shutdown: CancellationToken,
    folder: PathBuf,
}
fn parse(s: &str) -> Result<Id> {
    Ok(*uuid::Uuid::parse_str(s)?.as_bytes())
}
impl Hub {
    pub fn load(folder: PathBuf, notify: Notify) -> Result<Arc<Self>> {
        std::fs::create_dir_all(&folder)?;
        let db = Store::open(&folder.join("devices.db"))?;
        let name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows PC".into());
        let me = if let Some(record) = db.identity()? {
            let id = Identity::new(&name, win::secret(false, &record.protected)?)?;
            ensure!(
                id.key == record.key,
                "Identity mismatch. Incoming access disabled."
            );
            id
        } else {
            let key = Identity::generate()?;
            let sealed = win::secret(true, &key)?;
            let me = Identity::new(&name, key)?;
            db.save_identity(me.key, &sealed)?;
            me
        };
        let paused = db.preferences()?.0;
        let remembered = db.remembered_lans()?;
        let automatic_discovery = db.automatic_discovery()?;
        Ok(Arc::new(Self {
            me,
            db: Mutex::new(db),
            live: Mutex::new(Live {
                paused,
                remembered,
                automatic_discovery,
                ..Default::default()
            }),
            network: Mutex::new(None),
            revision: AtomicU64::new(1),
            notify,
            shutdown: CancellationToken::new(),
            folder,
        }))
    }
    fn changed(&self, topic: &str) {
        (self.notify)(topic, self.revision.fetch_add(1, Ordering::SeqCst) + 1);
    }
    fn notice(&self, message: impl Into<String>) {
        self.live.lock().unwrap().notice = Some(Notice::Info(message.into()));
        self.changed("device_changed")
    }
    pub fn dismiss(&self) {
        self.live.lock().unwrap().notice = None;
        self.changed("device_changed")
    }
    pub fn snapshot(&self) -> Result<Snapshot> {
        let live = self.live.lock().unwrap();
        let db = self.db.lock().unwrap();
        let devices: Vec<Device> = db
            .saved(false)?
            .into_iter()
            .map(|s| {
                let mut status = live
                    .statuses
                    .get(&s.grant)
                    .map(|v| v.0)
                    .unwrap_or(Status::Checking);
                let available = live.lan || live.direct.contains_key(&s.grant);
                if !available {
                    status = Status::Offline
                }
                if s.pending && available {
                    status = Status::Checking
                }
                if live
                    .active
                    .as_ref()
                    .is_some_and(|a| !a.host && a.grant == s.grant && a.phase != "Connected")
                {
                    status = Status::Connecting
                }
                let nearby_ip =
                    if matches!(status, Status::Offline | Status::Checking) && !s.pending {
                        live.nearby.address_for(s.key)
                    } else {
                        None
                    };
                Device {
                    id: public_id(&s.key),
                    nearby_ip,
                    grant: token(s.grant),
                    name: s.name,
                    status,
                    hint: if nearby_ip.is_some() {
                        "Double-click to verify this nearby computer and connect.".into()
                    } else if status == Status::Offline && !s.pending {
                        "Double-click to reconnect using this computer’s local IP.".into()
                    } else {
                        status.reason().into()
                    },
                    last_ip: if matches!(status, Status::Offline | Status::Locked) && !s.pending {
                        s.addr
                            .parse::<std::net::SocketAddrV4>()
                            .ok()
                            .map(|addr| *addr.ip())
                            .filter(|ip| ip.is_private())
                    } else {
                        None
                    },
                }
            })
            .collect();
        Ok(Snapshot {
            revision: self.revision.load(Ordering::SeqCst),
            id: self.me.id(),
            name: self.me.name.clone(),
            paused: live.paused,
            startup: win::startup(None),
            lan: live.lan,
            outbound: !live.direct.is_empty(),
            adapters: live
                .adapters
                .iter()
                .map(|a| NetworkInfo::new(a, &live))
                .collect(),
            nearby: live.nearby.unsaved(&devices),
            network_devices: live.nearby.network_devices(),
            automatic_discovery: live.automatic_discovery,
            remembered_lans: live.remembered.len(),
            devices,
            access: db.access()?,
            pair: live.pair.as_ref().map(|p| p.view.clone()),
            last_session: live.last_session.clone(),
            active: live.active.as_ref().map(|a| ActiveInfo {
                grant: token(a.grant),
                name: a.name.clone(),
                host: a.host,
                phase: a.phase.clone(),
            }),
            notice: live.notice.as_ref().map(|n| match n {
                Notice::Info(msg) | Notice::PairFailed(msg) => msg.clone(),
            }),
            retry_pairing: matches!(live.notice, Some(Notice::PairFailed(_))),
            explained: db.preferences()?.1,
        })
    }
    pub fn invite(&self) -> Result<Invitation> {
        let id = nonce();
        let mut live = self.live.lock().unwrap();
        ensure!(
            !live.active.as_ref().is_some_and(|a| a.host),
            "Stop sharing first."
        );
        live.invite = Some((
            id,
            Instant::now() + Duration::from_secs(INVITE_SECONDS.into()),
        ));
        let payload = format!(
            "lc://pair?v={VERSION}&id={}&fp={}&ref={}",
            self.me.id(),
            fingerprint(&self.me.key),
            token(id)
        );
        let qr = QrCode::new(payload)?;
        Ok(Invitation {
            size: qr.width(),
            modules: qr
                .to_colors()
                .into_iter()
                .map(|c| c == Color::Dark)
                .collect(),
            seconds: INVITE_SECONDS,
        })
    }
    pub fn dismiss_invite(&self) {
        self.live.lock().unwrap().invite = None;
    }
    pub fn explained(&self) -> bool {
        self.db.lock().unwrap().preferences().is_ok_and(|v| v.1)
    }
    pub fn explain(&self) -> Result<()> {
        self.db.lock().unwrap().explain()
    }
    pub fn startup(&self, value: bool) -> Result<()> {
        ensure!(!self.hosting(), "Stop sharing first.");
        ensure!(
            win::startup(Some(value)) == value,
            "Windows did not update startup. Check Startup Apps."
        );
        self.changed("device_changed");
        Ok(())
    }
    pub fn hosting(&self) -> bool {
        self.live
            .lock()
            .unwrap()
            .active
            .as_ref()
            .is_some_and(|a| a.host)
    }
    pub fn paused(&self) -> bool {
        self.live.lock().unwrap().paused
    }
    pub fn pause(&self, value: bool) -> Result<()> {
        {
            let mut live = self.live.lock().unwrap();
            if value {
                if let Some(a) = &live.active {
                    if a.host {
                        a.stop.cancel();
                    }
                }
                if let Some(p) = &live.pair {
                    if p.view.incoming {
                        p.stop.cancel();
                    }
                }
            } else {
                ensure!(
                    !live.active.as_ref().is_some_and(|a| a.host),
                    "Stop sharing first."
                );
            }
            self.db.lock().unwrap().pause(value)?;
            live.paused = value;
        }
        self.changed("device_changed");
        Ok(())
    }
    pub fn rename(&self, grant: &str, name: &str) -> Result<()> {
        ensure!(!self.hosting(), "Stop sharing first.");
        self.db.lock().unwrap().rename(parse(grant)?, name)?;
        self.changed("device_changed");
        Ok(())
    }
    pub fn remove(&self, grant: &str) -> Result<()> {
        let id = parse(grant)?;
        {
            let mut l = self.live.lock().unwrap();
            if let Some(a) = &l.active {
                ensure!(!a.host, "Stop sharing first.");
                if a.grant == id {
                    a.stop.cancel();
                }
            }
            self.db.lock().unwrap().remove(id)?;
            l.statuses.remove(&id);
        }
        self.notice("Removed here. Remote removal pending.");
        Ok(())
    }
    pub fn revoke(&self, grant: &str) -> Result<()> {
        let g = parse(grant)?;
        {
            let live = self.live.lock().unwrap();
            if let Some(a) = &live.active {
                if a.host && a.grant == g {
                    a.stop.cancel();
                }
            }
            self.db.lock().unwrap().revoke_local(g)?;
        }
        self.changed("grant_revoked");
        Ok(())
    }
    pub fn decide(&self, request: &str, yes: bool) -> Result<()> {
        let mut live = self.live.lock().unwrap();
        let pair = live
            .pair
            .as_mut()
            .filter(|p| p.view.request == request)
            .ok_or_else(|| anyhow!("Pairing has expired."))?;
        if !yes {
            pair.stop.cancel();
            return Ok(());
        }
        ensure!(
            pair.view.step == "verify"
                && pair.view.deadline.is_some_and(|at| Instant::now() < at)
                && win::unlocked()
                && !pair.stop.is_cancelled(),
            "Pairing is no longer available."
        );
        let tx = pair
            .decision
            .take()
            .ok_or_else(|| anyhow!("Already answered."))?;
        pair.view.step = "waiting".into();
        let _ = tx.send(true);
        drop(live);
        self.changed("pairing_changed");
        Ok(())
    }
    pub fn cancel_incoming_prompt(&self) {
        if let Some(p) = &self.live.lock().unwrap().pair {
            if p.view.incoming {
                p.stop.cancel();
            }
        }
    }
    pub fn disconnect(&self) {
        if let Some(a) = &self.live.lock().unwrap().active {
            a.stop.cancel()
        }
    }
    pub fn cancel_transfer(&self) {
        if let Some(a) = &self.live.lock().unwrap().active {
            a.progress.cancel()
        }
    }
    pub fn quit(&self) {
        self.shutdown.cancel();
        self.disconnect();
        if let Some(p) = &self.live.lock().unwrap().pair {
            p.stop.cancel();
        }
        for net in self.live.lock().unwrap().direct.values() {
            net.close();
        }
        if let Some(net) = self.network.lock().unwrap().take() {
            net.close();
        }
    }
    fn saved(&self, g: Id) -> Result<Saved> {
        self.db
            .lock()
            .unwrap()
            .saved(false)?
            .into_iter()
            .find(|s| s.grant == g && !s.pending)
            .ok_or_else(|| anyhow!("Access was removed or pairing is incomplete."))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn qr_and_restart() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Hub::load(dir.path().into(), Box::new(|_, _| {})).unwrap();
        let app = open();
        let id = app.me.id();
        let qr = app.invite().unwrap();
        let n = (qr.size + 8) * 5;
        let mut image = rqrr::PreparedImage::prepare_from_bitmap(n, n, |x, y| {
            let (x, y) = (x / 5, y / 5);
            x >= 4
                && y >= 4
                && x < qr.size + 4
                && y < qr.size + 4
                && qr.modules[(y - 4) * qr.size + x - 4]
        });
        let payload = image.detect_grids()[0].decode().unwrap().1;
        let invite = app.live.lock().unwrap().invite.unwrap();
        assert_eq!(
            payload,
            format!(
                "lc://pair?v=1&id={id}&fp={}&ref={}",
                fingerprint(&app.me.key),
                token(invite.0)
            )
        );
        assert_eq!(qr.seconds, 300);
        assert!((295..=300).contains(&invite.1.duration_since(Instant::now()).as_secs()));
        assert_ne!(qr.modules, app.invite().unwrap().modules);
        app.dismiss_invite();
        assert!(app.live.lock().unwrap().invite.is_none());
        drop(app);
        assert_eq!(id, open().me.id());
    }
}

#[cfg(test)]
mod loopback;
