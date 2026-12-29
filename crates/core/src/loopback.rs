// Local-only integration tests. The test host has its own disposable database.
// No control grant is connected to a desktop, and no clipboard data is used.
use super::*;
use lc_lan::{self as lan, Target};
use std::net::Ipv4Addr;
use tokio::{
    task::JoinHandle,
    time::{sleep, timeout},
};

struct Peers {
    host: Arc<Hub>,
    office: Identity,
    ea: quinn::Endpoint,
    eb: quinn::Endpoint,
    addr: Target,
    _temp: tempfile::TempDir,
}
impl Peers {
    fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let host = Hub::load(dir.path().into(), Box::new(|_, _| {}))?;
        let office = Identity::new("Test controller", Identity::generate()?)?;
        let ea = office.endpoint(Ipv4Addr::LOCALHOST, 0)?;
        let eb = host.me.endpoint(Ipv4Addr::LOCALHOST, 0)?;
        let addr = Target {
            display: None,
            key: host.me.key,
            cert: host.me.cert.clone(),
            addr: eb.local_addr()?,
        };
        Ok(Self {
            host,
            office,
            ea,
            eb,
            addr,
            _temp: dir,
        })
    }
    async fn contact(&self, action: Action) -> Result<(lan::Link, JoinHandle<Result<()>>)> {
        let (c, s) = tokio::join!(
            lan::dial(&self.ea, &self.office, &self.addr, action),
            async { lan::accept(self.eb.accept().await.unwrap().await?, &self.host.me).await }
        );
        let host = self.host.clone();
        let incoming = s?;
        let task = tokio::spawn(async move { host.route(incoming).await });
        Ok((c?, task))
    }
    async fn state(&self, action: Action, expected: Status) -> Result<()> {
        let (mut c, t) = self.contact(action).await?;
        assert!(matches!(c.answer().await?,Answer::State(s) if s==expected));
        t.await??;
        Ok(())
    }
}
#[tokio::test]
async fn unapproved_and_revoked() -> Result<()> {
    let p = Peers::new()?;
    let g = nonce();
    p.state(Action::Open(g), Status::Revoked).await?;
    p.host.db.lock().unwrap().allow(p.office.key, "A", g)?;
    p.host.pause(true)?;
    p.state(Action::Open(g), Status::Paused).await?;
    p.state(Action::Remove(g), Status::Revoked).await?;
    p.state(Action::Probe(g), Status::Revoked).await?;
    p.state(Action::Open(g), Status::Revoked).await?;
    Ok(())
}
#[tokio::test]
#[ignore = "requires the active, unlocked Windows console"]
async fn console_consent() -> Result<()> {
    ensure!(
        win::unlocked(),
        "This test needs a local unlocked Windows desktop."
    );
    timeout(Duration::from_secs(10), async {
        for approved in [false, true] {
            let p = Peers::new()?;
            let (mut c, t) = p.contact(Action::Pair).await?;
            ensure!(matches!(c.answer().await?, Answer::Verify(_)));
            let shown = p.host.snapshot()?.pair.unwrap();
            assert_eq!(shown.code, c.code()?);
            let req = c.claim.request;
            p.host.decide(&shown.request, approved)?;
            if approved {
                lan::send(&mut c.tx, &Confirm::Match(req)).await?;
                let Answer::Offer(g) = c.answer().await? else {
                    panic!("no matching request")
                };
                assert!(!p.host.db.lock().unwrap().allowed(p.office.key, g)?);
                lan::send(&mut c.tx, &Confirm::Commit(req, g)).await?;
                assert!(matches!(c.answer().await?,Answer::Granted(id) if id==g));
                t.await??;
                p.state(Action::Probe(g), Status::Online).await?;
                p.host.revoke(&token(g))?;
                p.state(Action::Open(g), Status::Revoked).await?;
            } else {
                assert!(matches!(c.answer().await?, Answer::State(Status::Denied)));
                t.await??;
            }
            assert!(p.host.snapshot()?.access.is_empty());
            sleep(Duration::from_millis(10)).await;
        }
        Ok::<(), anyhow::Error>(())
    })
    .await??;
    Ok(())
}

#[tokio::test]
#[ignore = "requires the active, unlocked Windows console"]
async fn resume_needs_live_slot() -> Result<()> {
    let p = Peers::new()?;
    let g = nonce();
    let sid = nonce();
    p.host.db.lock().unwrap().allow(p.office.key, "A", g)?;
    p.state(
        Action::Resume {
            grant: g,
            previous: sid,
        },
        Status::Denied,
    )
    .await?;
    let active = Active::new(g, true, "A".into(), sid);
    p.host.live.lock().unwrap().active = Some(active.clone());
    p.state(
        Action::Resume {
            grant: g,
            previous: nonce(),
        },
        Status::Denied,
    )
    .await?;
    p.state(
        Action::Resume {
            grant: g,
            previous: sid,
        },
        Status::Busy,
    )
    .await?;
    let (tx, rx) = oneshot::channel();
    p.host.live.lock().unwrap().resume = Some((sid, tx));
    let (link, task) = p
        .contact(Action::Resume {
            grant: g,
            previous: sid,
        })
        .await?;
    task.await??;
    let next = rx.await?;
    assert_eq!(link.claim.request, next.claim.request);
    assert_ne!(sid, next.claim.request);
    p.host.disconnect();
    p.state(
        Action::Resume {
            grant: g,
            previous: sid,
        },
        Status::Denied,
    )
    .await?;
    Ok(())
}
