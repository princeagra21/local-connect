use anyhow::{ensure, Result};
use lc_protocol::{label, public_id, token, Id, Key};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::path::Path;

pub struct Store(Connection);
#[derive(Clone)]
pub struct Saved {
    pub key: Key,
    pub grant: Id,
    pub name: String,
    pub addr: String,
    pub cert: Vec<u8>,
    pub pending: bool,
}
#[derive(Serialize, Debug)]
pub struct Access {
    pub id: String,
    pub grant: String,
    pub name: String,
    pub last: Option<i64>,
}
pub struct StoredIdentity {
    pub key: Key,
    pub protected: Vec<u8>,
}
impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let mut db = Connection::open(path)?;
        db.pragma_update(None, "foreign_keys", true)?;
        db.pragma_update(None, "secure_delete", true)?;
        let ver: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        ensure!(ver <= 1, "Update Local Connect to read this database.");
        if ver == 0 {
            let tx = db.transaction()?;
            tx.execute_batch(include_str!("schema.sql"))?;
            tx.commit()?;
        }
        // Additive tables leave v1 device records readable by the previous portable build.
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS remembered_lans (
                scope TEXT PRIMARY KEY NOT NULL
             );
             CREATE TABLE IF NOT EXISTS discovery_settings (
                singleton INTEGER PRIMARY KEY CHECK(singleton=1),
                automatic INTEGER NOT NULL CHECK(automatic IN (0,1))
             );
             INSERT OR IGNORE INTO discovery_settings VALUES(1,1);
             DELETE FROM history WHERE started<unixepoch()-2592000;
            UPDATE history SET ended=unixepoch(),reason='interrupted' WHERE ended IS NULL;
            DELETE FROM incoming_grants WHERE revoked<unixepoch()-2592000;",
        )?;
        Ok(Self(db))
    }
    pub fn identity(&self) -> Result<Option<StoredIdentity>> {
        Ok(self
            .0
            .query_row(
                "SELECT public_key,protected_key FROM local_identity WHERE singleton=1",
                [],
                |r| {
                    Ok(StoredIdentity {
                        key: r.get(0)?,
                        protected: r.get(1)?,
                    })
                },
            )
            .optional()?)
    }
    pub fn save_identity(&self, key: Key, sealed: &[u8]) -> Result<()> {
        self.0.execute("INSERT INTO local_identity(singleton,public_id,public_key,protected_key) VALUES(1,?,?,?)",params![public_id(&key),key,sealed])?;
        Ok(())
    }
    pub fn preferences(&self) -> Result<(bool, bool)> {
        Ok(self
            .0
            .query_row("SELECT paused,explained FROM preferences", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?)
    }
    pub fn pause(&self, v: bool) -> Result<()> {
        self.0.execute("UPDATE preferences SET paused=?", [v])?;
        Ok(())
    }
    pub fn explain(&self) -> Result<()> {
        self.0.execute("UPDATE preferences SET explained=1", [])?;
        Ok(())
    }
    pub fn remembered_lans(&self) -> Result<std::collections::HashSet<String>> {
        let mut stmt = self.0.prepare("SELECT scope FROM remembered_lans")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    pub fn remember_lan(&self, scope: &str, enabled: bool) -> Result<()> {
        let sql = if enabled {
            "INSERT OR IGNORE INTO remembered_lans(scope) VALUES(?)"
        } else {
            "DELETE FROM remembered_lans WHERE scope=?"
        };
        self.0.execute(sql, [scope])?;
        Ok(())
    }
    pub fn forget_lans(&self) -> Result<()> {
        self.0.execute("DELETE FROM remembered_lans", [])?;
        Ok(())
    }
    pub fn automatic_discovery(&self) -> Result<bool> {
        Ok(self.0.query_row(
            "SELECT automatic FROM discovery_settings WHERE singleton=1",
            [],
            |r| r.get(0),
        )?)
    }
    pub fn set_automatic_discovery(&self, enabled: bool) -> Result<()> {
        self.0.execute(
            "UPDATE discovery_settings SET automatic=? WHERE singleton=1",
            [enabled],
        )?;
        Ok(())
    }
    fn remember(db: &Connection, key: Key, name: &str) -> Result<()> {
        db.execute(
            "INSERT INTO peers(key,public_id,name,last_verified) VALUES(?,?,?,unixepoch())
        ON CONFLICT(key) DO UPDATE SET name=excluded.name,last_verified=excluded.last_verified",
            params![key, public_id(&key), label(name)?],
        )?;
        Ok(())
    }
    pub fn allow(&mut self, key: Key, name: &str, grant: Id) -> Result<()> {
        let tx = self.0.transaction()?;
        Self::remember(&tx, key, name)?;
        tx.execute("UPDATE incoming_grants SET revoked=unixepoch(),revision=revision+1 WHERE peer=? AND revoked IS NULL",[key])?;
        tx.execute(
            "INSERT INTO incoming_grants(grant_id,peer) VALUES(?,?)",
            params![grant, key],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn allowed(&self, key: Key, grant: Id) -> Result<bool> {
        Ok(self.0.query_row("SELECT EXISTS(SELECT 1 FROM incoming_grants WHERE peer=? AND grant_id=? AND revoked IS NULL)",params![key,grant],|r|r.get(0))?)
    }
    pub fn revoke(&self, key: Key, grant: Id) -> Result<()> {
        self.0.execute("UPDATE incoming_grants SET revoked=unixepoch(),revision=revision+1 WHERE grant_id=? AND peer=? AND revoked IS NULL",params![grant,key])?;
        Ok(())
    }
    pub fn revoke_local(&self, grant: Id) -> Result<()> {
        self.0.execute("UPDATE incoming_grants SET revoked=unixepoch(),revision=revision+1 WHERE grant_id=? AND revoked IS NULL",[grant])?;
        Ok(())
    }
    pub fn access(&self) -> Result<Vec<Access>> {
        let mut q=self.0.prepare("SELECT p.public_id,p.name,g.grant_id,g.last_used FROM incoming_grants g JOIN peers p ON p.key=g.peer WHERE g.revoked IS NULL ORDER BY p.name COLLATE NOCASE")?;
        let values = q
            .query_map([], |r| {
                Ok(Access {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    grant: token(r.get(2)?),
                    last: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(values)
    }
    pub fn stage(&mut self, s: &Saved) -> Result<()> {
        let tx = self.0.transaction()?;
        Self::remember(&tx, s.key, &s.name)?;
        tx.execute(
            "UPDATE peers SET certificate=?,endpoint=? WHERE key=?",
            params![s.cert, s.addr, s.key],
        )?;
        tx.execute(
            "INSERT INTO outgoing_devices(peer,label,grant_id,pending) VALUES(?,?,?,1)",
            params![s.key, label(&s.name)?, s.grant],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn verified(&mut self, grant: Id, addr: &str) -> Result<()> {
        let tx = self.0.transaction()?;
        tx.execute(
            "UPDATE outgoing_devices SET pending=0 WHERE grant_id=? AND pending=1",
            [grant],
        )?;
        tx.execute("UPDATE peers SET last_verified=unixepoch(),endpoint=? WHERE key=(SELECT peer FROM outgoing_devices WHERE grant_id=?) AND (endpoint!=? OR last_verified<unixepoch()-60)",params![addr,grant,addr])?;
        tx.commit()?;
        Ok(())
    }
    pub fn rename(&self, grant: Id, s: &str) -> Result<()> {
        ensure!(
            self.0.execute(
                "UPDATE outgoing_devices SET label=? WHERE grant_id=?",
                params![label(s)?, grant]
            )? == 1,
            "Device no longer exists."
        );
        Ok(())
    }
    pub fn saved(&self, removals: bool) -> Result<Vec<Saved>> {
        let mut q=self.0.prepare(if removals{
            "SELECT p.key,d.grant_id,p.name,p.endpoint,p.certificate,0 FROM removals d JOIN peers p ON p.key=d.peer WHERE retry_at<=unixepoch()"
        }else{
            "SELECT p.key,d.grant_id,d.label,p.endpoint,p.certificate,d.pending FROM outgoing_devices d JOIN peers p ON p.key=d.peer ORDER BY d.label COLLATE NOCASE,p.public_id"
        })?;
        let rows = q
            .query_map([], |r| {
                Ok(Saved {
                    key: r.get(0)?,
                    grant: r.get(1)?,
                    name: r.get(2)?,
                    addr: r.get(3)?,
                    cert: r.get(4)?,
                    pending: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }
    pub fn expire_pending(&mut self) -> Result<usize> {
        let tx = self.0.transaction()?;
        tx.execute("INSERT OR IGNORE INTO removals(grant_id,peer) SELECT grant_id,peer FROM outgoing_devices WHERE pending=1 AND paired_at<=unixepoch()-120",[])?;
        let n = tx.execute(
            "DELETE FROM outgoing_devices WHERE pending=1 AND paired_at<=unixepoch()-120",
            [],
        )?;
        tx.commit()?;
        Ok(n)
    }
    pub fn remove(&mut self, grant: Id) -> Result<()> {
        let tx = self.0.transaction()?;
        tx.execute("INSERT OR IGNORE INTO removals(grant_id,peer) SELECT grant_id,peer FROM outgoing_devices WHERE grant_id=?",[grant])?;
        tx.execute("DELETE FROM outgoing_devices WHERE grant_id=?", [grant])?;
        tx.commit()?;
        Ok(())
    }
    pub fn removed(&self, grant: Id, ok: bool) -> Result<()> {
        self.0.execute(
            if ok {
                "DELETE FROM removals WHERE grant_id=?"
            } else {
                "UPDATE removals SET retry_at=unixepoch()+15 WHERE grant_id=?"
            },
            [grant],
        )?;
        Ok(())
    }
    pub fn start(&self, sid: Id, key: Key, host: bool, grant: Id) -> Result<()> {
        self.0.execute(
            "INSERT INTO history(session,peer,host) VALUES(?,?,?)",
            params![sid, key, host],
        )?;
        if host {
            self.0.execute(
                "UPDATE incoming_grants SET last_used=unixepoch() WHERE grant_id=?",
                [grant],
            )?;
        }
        Ok(())
    }
    pub fn end(&self, sid: Id, reason: &str, bytes: u64) -> Result<()> {
        self.0.execute(
            "UPDATE history SET ended=unixepoch(),reason=?,bytes=? WHERE session=?",
            params![reason, bytes, sid],
        )?;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn db() -> Store {
        Store::open(Path::new(":memory:")).unwrap()
    }
    fn saved() -> Saved {
        Saved {
            key: [1; 32],
            grant: [2; 16],
            name: "My PC".into(),
            addr: "192.168.0.2:1".into(),
            cert: vec![4],
            pending: true,
        }
    }
    #[test]
    fn directions_and_stale_removal() {
        let mut d = db();
        let s = saved();
        d.stage(&s).unwrap();
        d.allow(s.key, "Laptop", [3; 16]).unwrap();
        d.remove(s.grant).unwrap();
        assert!(d.allowed(s.key, [3; 16]).unwrap());
        assert!(d.saved(false).unwrap().is_empty());
        assert_eq!(d.saved(true).unwrap()[0].grant, s.grant);
        d.allow(s.key, "Laptop", [4; 16]).unwrap();
        d.revoke(s.key, [3; 16]).unwrap();
        assert!(d.allowed(s.key, [4; 16]).unwrap());
        assert!(!d.allowed([9; 32], [4; 16]).unwrap());
        assert_eq!(d.access().unwrap().len(), 1);
        d.revoke_local([4; 16]).unwrap();
        assert!(!d.allowed(s.key, [4; 16]).unwrap());
    }
    #[test]
    fn pending_expires() {
        let mut d = db();
        let s = saved();
        d.stage(&s).unwrap();
        assert_eq!(d.expire_pending().unwrap(), 0);
        d.0.execute("UPDATE outgoing_devices SET paired_at=unixepoch()-121", [])
            .unwrap();
        assert_eq!(d.expire_pending().unwrap(), 1);
        assert!(d.saved(false).unwrap().is_empty());
        assert_eq!(d.saved(true).unwrap()[0].grant, s.grant);
    }
    #[test]
    fn staged_rename() {
        let mut d = db();
        let s = saved();
        d.stage(&s).unwrap();
        assert!(d.stage(&s).is_err());
        d.verified(s.grant, "hint").unwrap();
        d.rename(s.grant, "  Office  ").unwrap();
        let r = &d.saved(false).unwrap()[0];
        assert!(!r.pending);
        assert_eq!(r.addr, "hint");
        assert_eq!(r.name, "Office");
    }
    #[test]
    fn discovery_upgrade_preserves_old_data_and_defaults_to_no_lan_exceptions() -> Result<()> {
        let path = std::env::temp_dir().join(token(lc_protocol::nonce()));
        {
            let db = Connection::open(&path)?;
            db.execute_batch(include_str!("schema.sql"))?;
            let mut old = Store(db);
            old.save_identity([8; 32], b"sealed")?;
            old.stage(&saved())?;
            old.pause(true)?;
        }
        {
            let db = Store::open(&path)?;
            assert!(db.remembered_lans()?.is_empty());
            assert!(db.automatic_discovery()?);
            assert_eq!(db.saved(false)?.len(), 1);
            assert_eq!(db.identity()?.unwrap().key, [8; 32]);
            assert!(db.preferences()?.0);
            db.remember_lan("office", true)?;
            db.remember_lan("office", true)?;
        }
        assert_eq!(Store::open(&path)?.remembered_lans()?.len(), 1);
        std::fs::remove_file(path)?;
        Ok(())
    }
    #[test]
    fn migration_restart() {
        let path = std::env::temp_dir().join(token(lc_protocol::nonce()));
        {
            let mut d = Store::open(&path).unwrap();
            d.stage(&saved()).unwrap();
            d.save_identity([2; 32], b"sealed").unwrap();
            d.pause(true).unwrap();
        }
        {
            let d = Store::open(&path).unwrap();
            assert_eq!(d.saved(false).unwrap().len(), 1);
            assert_eq!(d.identity().unwrap().unwrap().key, [2; 32]);
            assert!(d.preferences().unwrap().0);
        }
        std::fs::remove_file(path).unwrap();
    }
}
