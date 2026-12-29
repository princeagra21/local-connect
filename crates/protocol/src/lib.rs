use anyhow::{bail, ensure, Result};
use bincode::Options;
use ring::digest::{digest, SHA256};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

pub const VERSION: u16 = 1;
pub const CONTROL: usize = 16 * 1024;
pub const MAX_TEXT: usize = 1024 * 1024;
pub const MAX_FILES: u64 = 2 * 1024 * 1024 * 1024;
pub const MAX_FRAME: usize = 10 * 1024 * 1024;
pub const CHUNK: usize = 64 * 1024;
pub type Key = [u8; 32];
pub type Id = [u8; 16];
pub fn nonce() -> Id {
    *uuid::Uuid::new_v4().as_bytes()
}
pub fn token(id: Id) -> String {
    uuid::Uuid::from_bytes(id).simple().to_string()
}
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
pub fn fingerprint(key: &Key) -> String {
    digest(&SHA256, key)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
pub fn public_id(key: &Key) -> String {
    let hash = digest(&SHA256, key);
    let value = u64::from_be_bytes(hash.as_ref()[..8].try_into().unwrap());
    (0..12)
        .map(|n| ALPHABET[((value >> (59 - n * 5)) & 31) as usize] as char)
        .collect()
}
pub fn normalize(s: &str) -> Result<String> {
    ensure!(s.len() <= 80, "Enter a 12-character ID.");
    let s: String = s
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    ensure!(
        s.len() == 12 && s.bytes().all(|b| ALPHABET.contains(&b)),
        "Enter the 12 characters shown in My ID."
    );
    Ok(s)
}
pub fn label(s: &str) -> Result<String> {
    let t = s.trim();
    ensure!(
        (1..=64).contains(&t.chars().count())
            && !s
                .chars()
                .any(|c| c.is_control()
                    || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')),
        "Use 1–64 printable characters."
    );
    Ok(t.to_owned())
}
pub fn encode<T: Serialize>(v: &T, max: usize) -> Result<Vec<u8>> {
    Ok(bincode::DefaultOptions::new()
        .with_limit(max as u64)
        .serialize(v)?)
}
pub fn decode<T: DeserializeOwned>(buf: &[u8], max: usize) -> Result<T> {
    ensure!(buf.len() <= max, "Message exceeds the allowed size.");
    Ok(bincode::DefaultOptions::new()
        .with_limit(max as u64)
        .reject_trailing_bytes()
        .deserialize(buf)?)
}
#[derive(Clone, Serialize, Deserialize, Debug)]
pub enum Action {
    Pair,
    Probe(Id),
    Open(Id),
    Remove(Id),
    Resume { grant: Id, previous: Id },
}
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Claim {
    pub version: u16,
    pub request: Id,
    pub key: Key,
    pub name: String,
    pub action: Action,
}
#[derive(Serialize, Deserialize)]
pub struct Hello {
    pub claim: Claim,
    pub signature: Vec<u8>,
}
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Checking,
    Online,
    Offline,
    Busy,
    Locked,
    Paused,
    Revoked,
    Changed,
    Update,
    Denied,
    Connecting,
    Unavailable,
}
impl Status {
    pub fn reason(self) -> &'static str {
        match self {
            Self::Busy=>"This computer is busy. End its other session or pairing first.",
            Self::Locked=>"The other PC is locked. Double-click its saved entry for Windows sign-in options.",
            Self::Paused=>"Resume incoming access on the other computer.",
            Self::Revoked=>"Access removed. Remove this shortcut and pair again.",
            Self::Changed=>"Identity changed or more than one match found. Verify My ID on the other computer.",
            Self::Update=>"Incompatible version. Update Local Connect on both computers.",
            Self::Denied=>"Access was denied or the request expired.",
            Self::Unavailable=>"The host could not start screen sharing. Check the local indicator and display.",
            _=>"Computer unavailable. Check that both apps are running on the same private LAN. Check the firewall and Wi-Fi isolation."
        }
    }
}
#[derive(Serialize, Deserialize, Debug)]
pub enum Answer {
    State(Status),
    Verify(String),
    Offer(Id),
    Granted(Id),
    Ready {
        codec: Codec,
        clipboard: bool,
        input: bool,
    },
}
#[derive(Serialize, Deserialize, Debug)]
pub struct Reply {
    pub request: Id,
    pub answer: Answer,
}
#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub enum Confirm {
    Match(Id),
    Commit(Id, Id),
}
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum Codec {
    Jpeg,
    H264,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct FrameHeader {
    pub session: Id,
    pub sequence: u64,
    pub width: u32,
    pub height: u32,
    pub revision: u64,
    pub codec: Codec,
}
#[derive(Copy, Clone, Serialize, Deserialize, Debug, PartialEq)]
#[repr(C)]
pub struct Event {
    pub kind: i32,
    pub x: i32,
    pub y: i32,
    pub data: i32,
    pub flags: i32,
    pub revision: u64,
}
impl Event {
    // 1 motion, 2 button, 3 wheel, 4 virtual key, 5 release everything
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (0..=65535).contains(&self.x) && (0..=65535).contains(&self.y),
            "Invalid position"
        );
        match self.kind {
            1 | 5 => ensure!(self.flags == 0 && self.data == 0),
            2 => ensure!((1..=3).contains(&self.data) && (0..=1).contains(&self.flags)),
            3 => ensure!((-12000..=12000).contains(&self.data) && (0..=1).contains(&self.flags)),
            4 => ensure!((8..=254).contains(&self.data) && (0..=3).contains(&self.flags)),
            _ => bail!("Invalid input"),
        }
        Ok(())
    }
}
#[derive(Serialize, Deserialize, Debug)]
pub struct Input {
    pub session: Id,
    pub sequence: u64,
    pub event: Event,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct FileMeta {
    pub name: String,
    pub size: u64,
}
pub fn validate_files(files: &[FileMeta]) -> Result<u64> {
    ensure!(
        !files.is_empty() && files.len() <= 100,
        "Copy 1–100 regular files."
    );
    let mut total = 0u64;
    let mut names = std::collections::HashSet::new();
    for f in files {
        let n = &f.name;
        ensure!(
            !n.is_empty()
                && n.encode_utf16().count() <= 200
                && !n.ends_with(['.', ' '])
                && !n
                    .chars()
                    .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c)),
            "Unsafe file name."
        );
        let base = n.split('.').next().unwrap().trim_end().to_ascii_uppercase();
        ensure!(
            !matches!(
                base.as_str(),
                "CON" | "AUX" | "NUL" | "PRN" | "CONIN$" | "CONOUT$" | "CLOCK$"
            ),
            "Reserved file name."
        );
        if let Some(x) = base
            .strip_prefix("COM")
            .or_else(|| base.strip_prefix("LPT"))
        {
            ensure!(
                x.chars().count() != 1 || !"0123456789¹²³".contains(x),
                "Reserved device name."
            );
        }
        ensure!(
            names.insert(n.to_uppercase()),
            "Duplicate file names. Copy them separately."
        );
        total = total.saturating_add(f.size);
        ensure!(total <= MAX_FILES, "Copy up to 2 GiB at a time.");
    }
    Ok(total)
}
#[derive(Serialize, Deserialize, Debug)]
pub enum Content {
    Text(String),
    Files(Vec<FileMeta>),
}
#[derive(Serialize, Deserialize, Debug)]
pub struct Clipboard {
    pub session: Id,
    pub sequence: u64,
    pub content: Content,
}
#[derive(Serialize, Deserialize, Debug)]
pub enum Signal {
    Ping(Id),
    Stop(Id),
    InputRestricted(Id),
    Cancel(Id, u64),
    UseJpeg(Id),
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ids() {
        assert_eq!(normalize(" 7k3m -9P2D r6tw ").unwrap(), "7K3M9P2DR6TW");
        assert!(normalize("1234-5678-90IL").is_err());
        assert_eq!(
            normalize(&public_id(&[2; 32])).unwrap(),
            public_id(&[2; 32])
        );
    }
    #[test]
    fn names() {
        assert_eq!(label("  ऑफिस ").unwrap(), "ऑफिस");
        for s in [" ", "hi\n", "n\u{202e}"] {
            assert!(label(s).is_err())
        }
    }
    #[test]
    fn wire_bounds() {
        let mut buf = encode(&Action::Pair, CONTROL).unwrap();
        buf.push(0);
        assert!(decode::<Action>(&buf, CONTROL).is_err());
        assert!(decode::<Action>(&[250], CONTROL).is_err());
        assert!(encode(&"abc", 2).is_err())
    }
    #[test]
    fn filenames() {
        for n in [
            "..",
            "../x",
            "f\\a",
            "C:hi",
            "NUL.txt",
            "LPT².doc",
            "foo.",
            "a:b",
            "COM1 .exe",
            "x ",
        ] {
            assert!(
                validate_files(&[FileMeta {
                    name: n.into(),
                    size: 0
                }])
                .is_err(),
                "{n}"
            );
        }
        assert!(validate_files(&[FileMeta {
            name: "प्रणाम.txt".into(),
            size: MAX_FILES
        }])
        .is_ok());
    }
    #[test]
    fn quotas() {
        let f = FileMeta {
            name: "a".into(),
            size: MAX_FILES + 1,
        };
        assert!(validate_files(&[f]).is_err());
        let f = FileMeta {
            name: "ok".into(),
            size: 1,
        };
        assert!(validate_files(&[f.clone(), f]).is_err())
    }
}
