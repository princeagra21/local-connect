use anyhow::{bail, ensure, Result};
use lc_protocol::{Event, MAX_TEXT};
use std::{ffi::c_void, net::Ipv4Addr, path::PathBuf, ptr};
type Handle = *mut c_void;

#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(ms: u32) -> u32;
    fn timeEndPeriod(ms: u32) -> u32;
}

/// Keep short sleeps for frame pacing, MFT events and input responsive only
/// during a session. Balance every successful request, including error exits.
pub struct StreamClock(bool);
impl StreamClock {
    pub fn acquire() -> Self {
        Self(unsafe { timeBeginPeriod(1) } == 0)
    }
}
impl Drop for StreamClock {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                timeEndPeriod(1);
            }
        }
    }
}
extern "C" {
    fn lc_secret(seal: bool, input: *const u8, len: u32, output: *mut u8, cap: u32) -> i32;
    fn lc_networks(rows: *mut RawInterface, capacity: u32) -> u32;
    fn lc_rule_hint(profile: i32, port: u32) -> i32;
    fn lc_session() -> i32;
    fn lc_startup(op: i32) -> bool;
    fn lc_sequence() -> u32;
    fn lc_read(seq: *mut u32, data: *mut u16, cap: i32) -> i32;
    fn lc_drop_live(seq: *mut u32, first: *const u16) -> bool;
    fn lc_write(seq: *mut u32, kind: i32, data: *const u16, len: u32) -> i32;
    fn lc_source(w: i32, h: i32, width: *mut i32, height: *mut i32) -> Handle;
    fn lc_frame(src: Handle, bits: *mut *const u8, pointer: *mut u8) -> i32;
    fn lc_source_drop(src: Handle);
    fn lc_window(host: bool, name: *const u16) -> Handle;
    fn lc_present(s: Handle, data: *const u8, w: i32, h: i32, rev: u64) -> bool;
    fn lc_note(s: Handle, data: *const u16);
    fn lc_pump(s: Handle, e: *mut Event, focus: bool) -> i32;
    fn lc_minimized(s: Handle) -> bool;
    fn lc_badge_drag(s: Handle, e: *const Event, can_start: bool) -> bool;
    fn lc_pointer(s: Handle, pointer: u8);
    fn lc_wait();
    fn lc_close(s: Handle);
    fn lc_inject(e: *const Event, cleanup: bool) -> bool;
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub fn secret(seal: bool, bytes: &[u8]) -> Result<Vec<u8>> {
    ensure!(bytes.len() < 65536);
    let mut target = vec![0; 65536];
    let n = unsafe {
        lc_secret(
            seal,
            bytes.as_ptr(),
            bytes.len() as u32,
            target.as_mut_ptr(),
            65536,
        )
    };
    ensure!(n>0,"Windows could not read the protected identity. Sign in as the original user. Access is disabled.");
    target.truncate(n as usize);
    Ok(target)
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawInterface {
    ip: u32,
    prefix: u32,
    index: u32,
    kind: u32,
    policy: u32,
    profile: [u8; 16],
    alias: [u16; 257],
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Adapter {
    pub ip: Ipv4Addr,
    pub prefix: u32,
    pub index: u32,
    pub kind: &'static str,
    pub alias: String,
    pub automatic: bool,
    pub profile: &'static str,
    pub identity: [u8; 16],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RawNeighbor {
    ip: u32,
    dns: u32,
    state: u32,
}

#[derive(Clone, Copy)]
pub struct Neighbor {
    pub ip: Ipv4Addr,
    pub reachable: bool,
    pub permanent: bool,
    index: u32,
    dns: u32,
}

/// Read only on-link entries Windows knows on this particular interface.
pub fn neighbors(adapter: &Adapter) -> Vec<Neighbor> {
    extern "C" {
        fn lc_neighbors(
            index: u32,
            source: u32,
            prefix: u32,
            hyper: bool,
            out: *mut RawNeighbor,
            cap: u32,
        ) -> u32;
    }
    if !adapter.ip.is_private() || !(8..=30).contains(&adapter.prefix) {
        return Vec::new();
    }
    let mut rows = [RawNeighbor::default(); 256];
    let count = unsafe {
        lc_neighbors(
            adapter.index,
            adapter.ip.into(),
            adapter.prefix,
            adapter.kind == "Hyper-V",
            rows.as_mut_ptr(),
            rows.len() as u32,
        )
    };
    rows.into_iter()
        .take(count as usize)
        .filter(|r| r.state != 2 || adapter.kind == "Hyper-V")
        .map(|r| Neighbor {
            ip: r.ip.into(),
            reachable: r.state == 1,
            permanent: r.state == 2,
            index: adapter.index,
            dns: r.dns,
        })
        .collect()
}

/// Only used on enabled physical adapters. The native call also checks the
/// current route and source in case Windows has just changed networks.
pub fn refresh_lan_neighbor(adapter: &Adapter, peer: Ipv4Addr) {
    extern "C" {
        fn lc_touch_lan(index: u32, source: u32, dest: u32);
    }
    if !matches!(adapter.kind, "Ethernet" | "Wi-Fi")
        || !(24..=30).contains(&adapter.prefix)
        || !adapter.ip.is_private()
        || peer == adapter.ip
    {
        return;
    }
    let mask = u32::MAX << (32 - adapter.prefix);
    let net = u32::from(adapter.ip) & mask;
    let dest = u32::from(peer);
    if ((net + 1)..(net | !mask)).contains(&dest) {
        unsafe { lc_touch_lan(adapter.index, adapter.ip.into(), dest) }
    }
}

impl Neighbor {
    /// Potentially blocking. Never use the untrusted display name as an address.
    pub fn display_name(self) -> Option<String> {
        extern "C" {
            fn lc_neighbor_name(ip: u32, dns: u32, index: u32, out: *mut u16, cap: u32) -> bool;
        }
        let mut buf = [0; 65];
        if !unsafe {
            lc_neighbor_name(
                self.ip.into(),
                self.dns,
                self.index,
                buf.as_mut_ptr(),
                buf.len() as u32,
            )
        } {
            return None;
        }
        let end = buf.iter().position(|c| *c == 0)?;
        let name = String::from_utf16(&buf[..end]).ok()?;
        let name = lc_protocol::label(&name).ok()?;
        (name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' '))
            && name.chars().any(char::is_alphabetic))
        .then_some(name)
    }
}
/// Metadata for this executable only. Firewall permissions are never modified.
pub fn rule_hint(profile: &str, port: u16) -> &'static str {
    let profile = match profile {
        "Domain" => 1,
        "Local" => 2,
        "Public" => 4,
        _ => return "unknown",
    };
    match unsafe { lc_rule_hint(profile, port.into()) } {
        0 => "missing",
        1 => "no_lookup",
        2 => "no_session",
        3 => "present",
        4..=15 => "block",
        _ => "unknown",
    }
}
pub fn networks() -> Vec<Adapter> {
    let mut rows = [unsafe { std::mem::zeroed::<RawInterface>() }; 64];
    let len = unsafe { lc_networks(rows.as_mut_ptr(), rows.len() as u32) } as usize;
    let mut adapters: Vec<_> = rows[..len]
        .iter()
        .map(|r| Adapter {
            ip: Ipv4Addr::from(r.ip),
            prefix: r.prefix,
            index: r.index,
            kind: match r.kind {
                1 => "Wi-Fi",
                2 => "Hyper-V",
                _ => "Ethernet",
            },
            alias: String::from_utf16_lossy(
                &r.alias[..r.alias.iter().position(|&v| v == 0).unwrap_or(257)],
            ),
            automatic: r.policy == 1,
            profile: match r.policy {
                1 => "Local",
                2 => "Public",
                3 => "Domain",
                _ => "Unidentified",
            },
            identity: r.profile,
        })
        .collect();
    adapters.sort();
    adapters.dedup_by_key(|a| a.ip);
    adapters
}
pub fn unlocked() -> bool {
    session_check() == 0
}
pub fn session_check() -> i32 {
    unsafe { lc_session() }
}
pub fn startup(enable: Option<bool>) -> bool {
    unsafe { lc_startup(enable.map(i32::from).unwrap_or(-1)) }
}
pub fn local_drive(letter: u8) -> bool {
    extern "C" {
        fn lc_local_drive(letter: u16) -> bool;
    }
    unsafe { lc_local_drive(letter as u16) }
}
pub fn sequence() -> u32 {
    unsafe { lc_sequence() }
}
pub enum Copied {
    Text(String),
    Paths(Vec<PathBuf>),
    Ignore,
    Retry,
}
pub fn read(mut seq: u32) -> Result<(u32, Copied)> {
    let mut buf = vec![0u16; MAX_TEXT + 1];
    let kind = unsafe { lc_read(&mut seq, buf.as_mut_ptr(), buf.len() as i32) };
    let mut fields = buf.split(|v| *v == 0).take_while(|p| !p.is_empty());
    let copy = match kind {
        -1 => Copied::Retry,
        -2 => bail!("Copy 1–100 regular files with shorter paths."),
        -3 => bail!("Text is over the 1 MiB limit."),
        -4 => bail!("Source blocked file sharing. Copy in Explorer."),
        1 => {
            let t = String::from_utf16(fields.next().unwrap_or_default())?;
            ensure!(t.len() <= MAX_TEXT, "Text is over the 1 MiB limit.");
            Copied::Text(t)
        }
        2 => Copied::Paths(
            fields
                .map(|v| String::from_utf16(v).map(PathBuf::from))
                .collect::<std::result::Result<_, _>>()?,
        ),
        _ => Copied::Ignore,
    };
    Ok((seq, copy))
}
fn shell_path(p: &std::path::Path) -> Result<Vec<u16>> {
    use std::path::{Component, Prefix};
    let path = p.to_str().ok_or_else(|| anyhow::anyhow!("Invalid path"))?;
    ensure!(
        !path.contains('\0') && p.is_absolute(),
        "Invalid file path."
    );
    // The Shell uses ordinary drive paths in file drops.
    match p.components().next() {
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::VerbatimDisk(_)) => {
            Ok(wide(&path[4..]))
        }
        _ => Ok(wide(path)),
    }
}
pub fn drop_live(seq: &mut u32, first: &std::path::Path) -> bool {
    shell_path(first).is_ok_and(|p| unsafe { lc_drop_live(seq, p.as_ptr()) })
}
/// None means another application has the clipboard open. A changed
/// generation is an error, so callers can only retry the original copy.
pub fn publish(mut seq: u32, data: &Copied) -> Result<Option<u32>> {
    let (kind, buf) = match data {
        Copied::Text(t) => {
            ensure!(t.len() <= MAX_TEXT && !t.contains('\0'));
            (1, wide(t))
        }
        Copied::Paths(paths) => {
            ensure!(!paths.is_empty() && paths.len() <= 100);
            let mut buf = vec![];
            for p in paths {
                buf.extend(shell_path(p)?);
            }
            buf.push(0);
            (2, buf)
        }
        _ => (0, vec![]),
    };
    match unsafe { lc_write(&mut seq, kind, buf.as_ptr(), buf.len() as u32) } {
        1 => Ok(Some(seq)),
        -1 => Ok(None),
        _ => bail!("Clipboard changed. Copy again."),
    }
}
pub struct Capture {
    handle: Handle,
    pub width: u32,
    pub height: u32,
}
pub enum CaptureState<'a> {
    Changed,
    Still(&'a [u8]),
    Frame(&'a [u8]),
}
impl Capture {
    pub fn new(w: i32, h: i32) -> Result<Self> {
        ensure!((2..=1920).contains(&w) && (2..=1080).contains(&h));
        let (mut width, mut height) = (0, 0);
        let handle = unsafe { lc_source(w, h, &mut width, &mut height) };
        ensure!(!handle.is_null(), "Screen capture is unavailable.");
        Ok(Self {
            handle,
            width: width as u32,
            height: height as u32,
        })
    }
    pub fn frame(&mut self) -> Result<CaptureState<'_>> {
        self.frame_with_pointer(None)
    }
    pub fn frame_with_pointer(&mut self, pointer: Option<&mut u8>) -> Result<CaptureState<'_>> {
        let mut p = ptr::null();
        let shape = pointer.map_or(ptr::null_mut(), |s| s as *mut u8);
        match unsafe { lc_frame(self.handle, &mut p, shape) } {
            -2 => Ok(CaptureState::Changed),
            status @ (0 | 1) => {
                // Source owns a persistent, initialized DIB for both cases.
                // The next capture cannot occur while this borrow is alive.
                let bgra = unsafe {
                    std::slice::from_raw_parts(p, (self.width * self.height * 4) as usize)
                };
                Ok(if status == 1 {
                    CaptureState::Frame(bgra)
                } else {
                    CaptureState::Still(bgra)
                })
            }
            _ => bail!("Screen is locked or unavailable."),
        }
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        unsafe { lc_source_drop(self.handle) }
    }
}
pub struct Surface(Handle);
impl Surface {
    pub fn create(host: bool, name: &str) -> Result<Self> {
        let raw = unsafe { lc_window(host, wide(name).as_ptr()) };
        ensure!(
            !raw.is_null(),
            "Cannot open the session indicator or viewer."
        );
        Ok(Self(raw))
    }
    pub fn present(&self, pixels: &[u8], w: u32, h: u32, rev: u64) -> Result<()> {
        ensure!(w <= 1920 && h <= 1080 && pixels.len() == (w * h * 4) as usize);
        ensure!(
            unsafe { lc_present(self.0, pixels.as_ptr(), w as i32, h as i32, rev) },
            "Viewer unavailable."
        );
        Ok(())
    }
    pub fn note(&self, text: &str) {
        unsafe { lc_note(self.0, wide(text).as_ptr()) }
    }
    pub fn minimized(&self) -> bool {
        unsafe { lc_minimized(self.0) }
    }
    pub fn end_badge_drag(&self) {
        unsafe { lc_badge_drag(self.0, ptr::null(), false) };
    }
    pub fn pointer(&self, shape: u8) {
        unsafe { lc_pointer(self.0, shape) }
    }
    pub fn wait(&self) {
        unsafe { lc_wait() }
    }
    pub fn pump(&self, focus: bool) -> Result<Option<Event>> {
        let mut event = Event {
            kind: 0,
            x: 0,
            y: 0,
            data: 0,
            flags: 0,
            revision: 0,
        };
        match unsafe { lc_pump(self.0, &mut event, focus) } {
            1 => Ok(Some(event)),
            0 => Ok(None),
            _ => bail!("Session closed."),
        }
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe { lc_close(self.0) }
    }
}
#[derive(Default)]
pub struct Held(Vec<Event>);
impl Held {
    pub fn release(&mut self) {
        for mut e in self.0.drain(..).rev() {
            e.flags |= 1;
            unsafe { lc_inject(&e, true) };
        }
    }
    pub fn send(&mut self, window: &Surface, e: Event) -> Result<bool> {
        e.validate()?;
        if e.kind == 5 {
            window.end_badge_drag();
            self.release();
            return Ok(true);
        }
        if e.kind <= 3 && unsafe { lc_badge_drag(window.0, &e, self.0.is_empty()) } {
            return Ok(true);
        }
        let held = self
            .0
            .iter()
            .position(|p| p.kind == e.kind && p.data == e.data);
        let is_button = matches!(e.kind, 2 | 4);
        if is_button && e.flags & 1 == 1 && held.is_none() {
            return Ok(true);
        }
        if !unsafe { lc_inject(&e, false) } {
            if is_button && e.flags & 1 == 1 {
                self.release();
            }
            return Ok(false);
        }
        if is_button {
            if e.flags & 1 == 1 {
                self.0.remove(held.unwrap());
            } else if held.is_none() {
                self.0.push(e);
            }
        }
        Ok(true)
    }
}
impl Drop for Held {
    fn drop(&mut self) {
        self.release();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sealed_key() {
        let mut sealed = secret(true, b"fixture").unwrap();
        assert_eq!(secret(false, &sealed).unwrap(), b"fixture");
        sealed[0] ^= 1;
        assert!(secret(false, &sealed).is_err());
    }
    #[test]
    fn event_layout() {
        assert_eq!(std::mem::size_of::<Event>(), 32);
    }
    #[test]
    fn remote_desktop_uses_native_prompt_only() {
        let cmd = desktop_client(Ipv4Addr::new(192, 168, 1, 52)).unwrap();
        let path = std::path::Path::new(cmd.get_program());
        assert!(path.is_absolute() && path.ends_with("mstsc.exe"));
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            ["/v:192.168.1.52", "/prompt", "/public"]
        );
        for ip in [
            Ipv4Addr::LOCALHOST,
            Ipv4Addr::UNSPECIFIED,
            Ipv4Addr::new(203, 0, 113, 15),
        ] {
            assert!(desktop_client(ip).is_err());
        }
    }
    #[test]
    fn private_filter() {
        for a in networks() {
            assert!(a.ip.is_private() && a.prefix >= 8);
            assert!(!a.automatic || a.profile == "Local");
        }
    }
}

fn desktop_client(ip: Ipv4Addr) -> Result<std::process::Command> {
    use std::os::windows::ffi::OsStringExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
    }
    ensure!(ip.is_private(), "A private LAN address is required.");
    let mut buf = [0u16; 32768];
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    ensure!(n > 0 && n < buf.len(), "Windows system folder unavailable.");
    let dir = PathBuf::from(std::ffi::OsString::from_wide(&buf[..n]));
    let mut client = std::process::Command::new(dir.join("mstsc.exe"));
    client.arg(format!("/v:{ip}")).args(["/prompt", "/public"]);
    Ok(client)
}
pub fn windows_sign_in(ip: Ipv4Addr) -> Result<()> {
    desktop_client(ip)?.spawn().map_err(|_| {
        anyhow::anyhow!("Windows Remote Desktop is unavailable. Unlock the other PC locally.")
    })?;
    Ok(())
}

pub fn alert(s: &str) {
    extern "C" {
        fn lc_alert(text: *const u16);
    }
    unsafe { lc_alert(wide(s).as_ptr()) }
}

mod avc;
pub use avc::Avc;
#[test]
#[ignore = "requires the active, unlocked Windows console. One local frame, no file or network output"]
fn local_capture() {
    assert!(unlocked());
    let mut source = Capture::new(1280, 720).unwrap();
    let (w, h) = (source.width, source.height);
    let start = std::time::Instant::now();
    let CaptureState::Frame(frame) = source.frame().unwrap() else {
        panic!("Missing desktop image")
    };
    assert_eq!(frame.len(), (w * h * 4) as usize);
    eprintln!(
        "Local capture {}x{} in {} us",
        w,
        h,
        start.elapsed().as_micros()
    );
    assert!(frame
        .chunks_exact(4)
        .any(|c| c[0] != 0 || c[1] != 0 || c[2] != 0));
}
