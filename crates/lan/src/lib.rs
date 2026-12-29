use anyhow::{anyhow, bail, ensure, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use lc_protocol::*;
use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent, ServiceInfo};
use quinn::{
    crypto::rustls::{QuicClientConfig, QuicServerConfig},
    Connection, Endpoint, RecvStream, SendStream, TransportConfig,
};
use ring::signature::{self, KeyPair};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use serde::{de::DeserializeOwned, Serialize};
use std::{
    collections::HashMap,
    net::{Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex},
    time::Duration,
};
use zeroize::Zeroizing;

#[allow(deprecated)] // The selected Quinn rustls-ring provider supports the Ed25519 profile.
fn tls_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}
const HOST: &str = "peer.local-connect.invalid";
pub const SERVICE: &str = "_lcdesk1._udp.local.";
pub struct Identity {
    pub key: Key,
    pub name: String,
    pub cert: Vec<u8>,
    secret: Zeroizing<Vec<u8>>,
    signer: signature::Ed25519KeyPair,
}
impl Identity {
    pub fn generate() -> Result<Vec<u8>> {
        Ok(rcgen::KeyPair::generate_for(&rcgen::PKCS_ED25519)?.serialize_der())
    }
    pub fn new(name: &str, secret: Vec<u8>) -> Result<Self> {
        let secret = Zeroizing::new(secret);
        let signer = signature::Ed25519KeyPair::from_pkcs8_maybe_unchecked(&secret)
            .map_err(|_| anyhow!("Stored identity is damaged."))?;
        let key = signer.public_key().as_ref().try_into()?;
        let pair = rcgen::KeyPair::from_pkcs8_der_and_sign_algo(
            &PrivatePkcs8KeyDer::from(secret.as_slice()),
            &rcgen::PKCS_ED25519,
        )?;
        let mut params = rcgen::CertificateParams::new(vec![HOST.to_owned()])?;
        params.serial_number = Some(1u64.into());
        let cert = params.self_signed(&pair)?.der().to_vec();
        Ok(Self {
            key,
            name: label(name)?,
            cert,
            secret,
            signer,
        })
    }
    pub fn id(&self) -> String {
        public_id(&self.key)
    }
    pub fn endpoint(&self, ip: Ipv4Addr, port: u16) -> Result<Endpoint> {
        let mut tls = rustls::ServerConfig::builder_with_provider(Arc::new(tls_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_no_client_auth()
            .with_single_cert(
                vec![self.cert.clone().into()],
                PrivatePkcs8KeyDer::from(self.secret.to_vec()).into(),
            )?;
        tls.max_early_data_size = 0;
        tls.send_tls13_tickets = 0;
        let mut config =
            quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(tls)?));
        config.migration(false).transport_config(limits());
        Ok(Endpoint::server(config, (ip, port).into())?)
    }
}
fn limits() -> Arc<TransportConfig> {
    let mut t = TransportConfig::default();
    t.max_concurrent_bidi_streams(2u32.into())
        .max_concurrent_uni_streams(4u32.into())
        .keep_alive_interval(Some(Duration::from_secs(1)))
        .max_idle_timeout(Some(Duration::from_secs(5).try_into().unwrap()))
        .send_window(3 * 1024 * 1024);
    Arc::new(t)
}
fn cert_key(cert: &[u8]) -> Result<Key> {
    let (rest, obj) = x509_parser::parse_x509_certificate(cert)
        .map_err(|_| anyhow!("Invalid public certificate."))?;
    ensure!(
        rest.is_empty() && obj.public_key().algorithm.algorithm.to_id_string() == "1.3.101.112"
    );
    Ok(obj
        .public_key()
        .subject_public_key
        .data
        .as_ref()
        .try_into()?)
}
#[derive(Clone, Debug)]
pub struct Target {
    /// Unverified friendly name for the nearby list only, never a grant label.
    pub display: Option<String>,
    pub addr: SocketAddr,
    pub cert: Vec<u8>,
    pub key: Key,
}
pub fn on_link(ip: Ipv4Addr, bits: u32, addr: SocketAddr) -> bool {
    let SocketAddr::V4(v) = addr else {
        return false;
    };
    if !(8..=30).contains(&bits)
        || v.port() < 1024
        || !ip.is_private()
        || !v.ip().is_private()
        || ip == *v.ip()
    {
        return false;
    }
    let mask = u32::MAX << (32 - bits);
    let peer = u32::from(*v.ip());
    (peer & mask) == (u32::from(ip) & mask) && peer & !mask != 0 && peer & !mask != !mask
}
pub fn validate_targets(hits: &[Target], pin: Option<&Key>) -> Result<()> {
    let expected = pin.or_else(|| hits.first().map(|t| &t.key));
    ensure!(
        hits.iter().all(|t| Some(&t.key) == expected),
        Status::Changed.reason()
    );
    Ok(())
}

mod lookup;
pub use lookup::{browse, browse_at, browse_neighbors, lookup, respond, respond_scoped};

// A user-triggered browse sends only our service question and a one-hop
// discovery packet. It never advertises this computer or opens a QUIC server.
pub async fn nearby(ip: Ipv4Addr, prefix: u32, id: Option<&str>) -> Result<Vec<Target>> {
    ensure!(ip.is_private() && (8..=30).contains(&prefix));
    if let Some(id) = id {
        ensure!(normalize(id)? == id);
    }
    let browser = Discovery::start(None, ip, prefix).ok();
    let until = tokio::time::Instant::now() + Duration::from_millis(2200);
    let result = match id {
        Some(id) => lookup(ip, prefix, id, None).await,
        None => lookup::browse(ip, prefix).await,
    };
    let mut hits = match result {
        Ok(hits) => hits,
        Err(_) if browser.is_some() => Vec::new(),
        Err(e) => return Err(e),
    };
    if let Some(d) = browser {
        if id.is_none() || hits.is_empty() {
            tokio::time::sleep_until(until).await;
        }
        hits.extend(d.entries.lock().unwrap().values().cloned());
    }
    let mut seen = std::collections::HashSet::new();
    hits.retain(|t| {
        on_link(ip, prefix, t.addr)
            && id.is_none_or(|name| public_id(&t.key) == name)
            && seen.insert((t.key, t.addr))
    });
    if id.is_some() {
        validate_targets(&hits, None)?;
    }
    hits.truncate(128);
    Ok(hits)
}

pub struct Discovery {
    daemon: ServiceDaemon,
    full: Option<String>,
    entries: Arc<Mutex<HashMap<String, Target>>>,
    pub ip: Ipv4Addr,
    pub prefix: u32,
}
impl Discovery {
    pub fn new(me: &Identity, ip: Ipv4Addr, prefix: u32, port: u16) -> Result<Self> {
        Self::start(Some((me, port)), ip, prefix)
    }
    fn start(advertise: Option<(&Identity, u16)>, ip: Ipv4Addr, prefix: u32) -> Result<Self> {
        let daemon = ServiceDaemon::new()?;
        daemon.disable_interface(IfKind::All)?;
        daemon.enable_interface(IfKind::Addr(ip.into()))?;
        let stream = daemon.browse(SERVICE)?;
        let full = if let Some((me, port)) = advertise {
            let instance = token(nonce());
            let mut txt = HashMap::new();
            txt.insert("id".into(), me.id());
            for (i, part) in STANDARD.encode(&me.cert).as_bytes().chunks(200).enumerate() {
                txt.insert(format!("c{i}"), String::from_utf8(part.to_vec())?);
            }
            let info = ServiceInfo::new(
                SERVICE,
                &instance,
                &format!("{instance}.local."),
                std::net::IpAddr::V4(ip),
                port,
                txt,
            )?;
            let full = info.get_fullname().to_owned();
            daemon.register(info)?;
            Some(full)
        } else {
            None
        };
        let entries = Arc::new(Mutex::new(HashMap::new()));
        let peers = entries.clone();
        tokio::spawn(async move {
            while let Ok(event) = stream.recv_async().await {
                match event {
                    ServiceEvent::ServiceResolved(s) => {
                        let Some(id) = s.get_property_val_str("id") else {
                            continue;
                        };
                        let b64: String = (0..6)
                            .filter_map(|i| s.get_property_val_str(&format!("c{i}")))
                            .collect();
                        let Ok(cert) = STANDARD.decode(b64) else {
                            continue;
                        };
                        let Ok(key) = cert_key(&cert) else { continue };
                        if public_id(&key) != id {
                            continue;
                        }
                        let Some(addr) = s
                            .get_addresses_v4()
                            .into_iter()
                            .map(|a| (a, s.get_port()).into())
                            .find(|a| on_link(ip, prefix, *a))
                        else {
                            continue;
                        };
                        let mut map = peers.lock().unwrap();
                        if map.len() < 256 {
                            map.insert(
                                s.get_fullname().to_owned(),
                                Target {
                                    addr,
                                    cert,
                                    key,
                                    display: None,
                                },
                            );
                        }
                    }
                    ServiceEvent::ServiceRemoved(_, full) => {
                        peers.lock().unwrap().remove(&full);
                    }
                    _ => (),
                }
            }
        });
        Ok(Self {
            daemon,
            full,
            entries,
            ip,
            prefix,
        })
    }
    pub fn neighbors(&self) -> Vec<Target> {
        self.entries
            .lock()
            .unwrap()
            .values()
            .take(128)
            .cloned()
            .collect()
    }
    pub fn find(&self, id: &str, pin: Option<&Key>) -> Result<Vec<Target>> {
        let map = self.entries.lock().unwrap();
        let hits: Vec<_> = map
            .values()
            .filter(|t| public_id(&t.key) == id)
            .cloned()
            .collect();
        validate_targets(&hits, pin)?;
        Ok(hits)
    }
}
impl Drop for Discovery {
    fn drop(&mut self) {
        if let Some(full) = &self.full {
            let _ = self.daemon.unregister(full);
        }
        let _ = self.daemon.shutdown();
    }
}

pub async fn bytes(out: &mut SendStream, buf: &[u8], max: usize) -> Result<()> {
    ensure!(buf.len() <= max);
    out.write_all(&(buf.len() as u32).to_be_bytes()).await?;
    out.write_all(buf).await?;
    Ok(())
}
pub async fn read_bytes(input: &mut RecvStream, max: usize) -> Result<Vec<u8>> {
    let mut prefix = [0; 4];
    input.read_exact(&mut prefix).await?;
    let len = u32::from_be_bytes(prefix) as usize;
    ensure!(len > 0 && len <= max, "Invalid message length.");
    let mut buf = vec![0; len];
    input.read_exact(&mut buf).await?;
    Ok(buf)
}
pub async fn send<T: Serialize>(out: &mut SendStream, msg: &T) -> Result<()> {
    bytes(out, &encode(msg, CONTROL)?, CONTROL).await
}
pub async fn recv<T: DeserializeOwned>(input: &mut RecvStream) -> Result<T> {
    decode(&read_bytes(input, CONTROL).await?, CONTROL)
}

// TLS authenticates the pinned Ed25519 server. A proof tied to this TLS
// connection authenticates the controller before any grant lookup.
fn binding(c: &Connection, claim: &Claim, server: &Key, usage: &[u8]) -> Result<[u8; 32]> {
    let mut out = [0; 32];
    let context = encode(&(server, claim), CONTROL)?;
    c.export_keying_material(&mut out, usage, &context)
        .map_err(|_| anyhow!("Could not bind peer identities."))?;
    Ok(out)
}
pub struct Link {
    pub conn: Connection,
    pub tx: SendStream,
    pub rx: RecvStream,
    pub claim: Claim,
    server: Key,
}
impl Link {
    pub fn code(&self) -> Result<String> {
        let v = binding(
            &self.conn,
            &self.claim,
            &self.server,
            b"EXPORTER-LocalConnect-compare-v1",
        )?;
        let n = u64::from_be_bytes(v[..8].try_into()?) % 100_000_000;
        Ok(format!("{:04} {:04}", n / 10000, n % 10000))
    }
    pub async fn reply(&mut self, answer: Answer) -> Result<()> {
        send(
            &mut self.tx,
            &Reply {
                request: self.claim.request,
                answer,
            },
        )
        .await
    }
    pub async fn answer(&mut self) -> Result<Answer> {
        let r: Reply = recv(&mut self.rx).await?;
        ensure!(r.request == self.claim.request, "Unexpected response.");
        Ok(r.answer)
    }
    pub async fn finish(&mut self) {
        let _ = self.tx.finish();
        let _ = tokio::time::timeout(Duration::from_secs(1), self.tx.stopped()).await;
    }
}
pub async fn dial(
    endpoint: &Endpoint,
    me: &Identity,
    target: &Target,
    action: Action,
) -> Result<Link> {
    let conn = authenticate(endpoint, me.key, target).await?;
    claim_link(conn, me, target, action).await
}
pub async fn authenticate(
    endpoint: &Endpoint,
    our_key: Key,
    target: &Target,
) -> Result<Connection> {
    ensure!(
        target.key == cert_key(&target.cert)? && our_key != target.key,
        Status::Changed.reason()
    );
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from(target.cert.clone()))?;
    let mut tls = rustls::ClientConfig::builder_with_provider(Arc::new(tls_provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_root_certificates(roots)
        .with_no_client_auth();
    tls.enable_early_data = false;
    tls.resumption = rustls::client::Resumption::disabled();
    let mut config = quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(tls)?));
    config.transport_config(limits());
    let conn = endpoint.connect_with(config, target.addr, HOST)?.await?;
    let peer = conn
        .peer_identity()
        .and_then(|p| p.downcast::<Vec<CertificateDer<'static>>>().ok())
        .ok_or_else(|| anyhow!("Missing identity"))?;
    ensure!(
        peer.len() == 1 && peer[0].as_ref() == target.cert,
        Status::Changed.reason()
    );
    Ok(conn)
}
pub async fn claim_link(
    conn: Connection,
    me: &Identity,
    target: &Target,
    action: Action,
) -> Result<Link> {
    let claim = Claim {
        version: VERSION,
        request: nonce(),
        key: me.key,
        name: me.name.clone(),
        action,
    };
    let proof = binding(
        &conn,
        &claim,
        &target.key,
        b"EXPORTER-LocalConnect-controller-v1",
    )?;
    let signature = me.signer.sign(&proof).as_ref().to_vec();
    let (mut tx, rx) = conn.open_bi().await?;
    tx.set_priority(100)?;
    send(
        &mut tx,
        &Hello {
            claim: claim.clone(),
            signature,
        },
    )
    .await?;
    Ok(Link {
        conn,
        tx,
        rx,
        claim,
        server: target.key,
    })
}
pub async fn accept(conn: Connection, me: &Identity) -> Result<Link> {
    let (tx, mut rx) = conn.accept_bi().await?;
    tx.set_priority(100)?;
    let Hello { claim, signature } = recv(&mut rx).await?;
    ensure!(claim.key != me.key && label(&claim.name)? == claim.name);
    let proof = binding(
        &conn,
        &claim,
        &me.key,
        b"EXPORTER-LocalConnect-controller-v1",
    )?;
    signature::UnparsedPublicKey::new(&signature::ED25519, claim.key)
        .verify(&proof, &signature)
        .map_err(|_| anyhow!("Invalid controller identity."))?;
    let mut link = Link {
        conn,
        tx,
        rx,
        claim,
        server: me.key,
    };
    if link.claim.version != VERSION {
        link.reply(Answer::State(Status::Update)).await?;
        link.finish().await;
        bail!("Unsupported protocol")
    }
    Ok(link)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn multiple_addresses_must_have_the_same_identity() {
        let key = [3; 32];
        let first = Target {
            display: None,
            addr: "192.168.1.2:47181".parse().unwrap(),
            key,
            cert: Vec::new(),
        };
        let mut other = first.clone();
        other.addr = "172.22.55.105:47181".parse().unwrap();
        assert!(validate_targets(&[first.clone(), other.clone()], None).is_ok());
        other.key = [4; 32];
        assert!(validate_targets(&[first, other.clone()], None).is_err());
        assert!(validate_targets(&[other], Some(&key)).is_err());
    }
    #[test]
    fn subnet() {
        let ip = Ipv4Addr::new(192, 168, 1, 2);
        assert!(on_link(ip, 24, "192.168.1.3:3456".parse().unwrap()));
        for addr in [
            "192.168.1.2:5678",
            "192.168.1.255:3456",
            "192.168.2.3:3456",
            "1.1.1.1:3456",
            "192.168.1.5:22",
        ] {
            assert!(!on_link(ip, 24, addr.parse().unwrap()))
        }
    }
    #[tokio::test]
    async fn tls_pair() {
        let a = Identity::new("A", Identity::generate().unwrap()).unwrap();
        let seed = Identity::generate().unwrap();
        let b = Identity::new("B", seed.clone()).unwrap();
        assert_eq!(b.cert, Identity::new("New name", seed).unwrap().cert);
        let ea = a.endpoint(Ipv4Addr::LOCALHOST, 0).unwrap();
        let eb = b.endpoint(Ipv4Addr::LOCALHOST, 0).unwrap();
        let mut target = Target {
            display: None,
            addr: eb.local_addr().unwrap(),
            cert: b.cert.clone(),
            key: b.key,
        };
        let mut last = String::new();
        for _ in 0..2 {
            let (left, right) = tokio::join!(dial(&ea, &a, &target, Action::Pair), async {
                accept(eb.accept().await.unwrap().await.unwrap(), &b).await
            });
            let mut left = left.unwrap();
            let mut right = right.unwrap();
            assert_eq!(right.claim.key, a.key);
            assert_eq!(left.code().unwrap(), right.code().unwrap());
            assert_ne!(last, left.code().unwrap());
            last = left.code().unwrap();
            right.reply(Answer::State(Status::Denied)).await.unwrap();
            assert!(matches!(
                left.answer().await.unwrap(),
                Answer::State(Status::Denied)
            ));
        }
        target.key = [1; 32];
        assert!(dial(&ea, &a, &target, Action::Pair).await.is_err());
    }
}
