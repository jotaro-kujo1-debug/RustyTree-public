// shell-merge membrane: guest ManagedShell-shaped truth -> host merge.
// One-user session binding (2026-12-23): relevance plain
// -- the seat ring owns shared truth both sides paint
// into; guest shell records paint into this bar only when
// their identity SID + session + profile markers match
// the one svc82-armed session record, else refused whole
// with the exact reason, no partial render, no session-0
// fallback, no second user in the bar. Binding proven in
// container is not an established guest session:
// established=false always.
// Frame/input ring (2026-12-23): relevance plain -- the
// seat ring owns shared truth both sides paint into;
// guest frames paint into the host presenter and host
// input routes back to the focused guest window over
// svc87, bound to the same armed session, or guest
// windows cannot paint/input in the host Olive shell.
// Membrane pattern frame, not a real Windows window.
// Focus/taskbar sync both sides (2026-12-23): relevance
// plain -- the seat ring owns shared shell truth both
// sides paint into; guest identity/session/profile/Start
// markers lift out of the tray into first-class host
// state, a host taskbar click sets pressed/focused here
// and queues the focus/start intent that crosses back
// through svc86 to the guest arm, no KDE flash/marker
// fallback, one root/session/shell. established=false.
// Guest records cross two labelled paths side by side: the
// original RTR1 recorded frames (PASS=8 proof, kept wired)
// and svc86 over the real seat channel (rt-vmci-seat
// StubNkSeat stub/recorded agent, established=false) --
// one Olive taskbar both sides use, guest window/tray
// truth over the same seat as fence/logon/clipboard so
// the host merge consumes guest records, not recorded
// stand-ins; presenter paint boxes carry no truth. Real
// ManagedShell agent in guest is the next seam, unproven.
// Own code. Pattern credit: ManagedShell (Apache-2.0, Cairo team/dremin)
// GroupedWindows + NotificationArea; RetroBar/Open-Shell guest-visible
// Olive shell; FreeRDP RAIL per-window surface records. No donor code.
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;

fn frame(op: u8, seq: u32, payload: &str) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(b"RTR1");
    v.push(op);
    v.extend_from_slice(&seq.to_le_bytes());
    v.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    v.extend_from_slice(payload.as_bytes());
    v
}
fn read_frame(s: &mut TcpStream) -> Option<(u8, u32, String)> {
    let mut h = [0u8; 13];
    s.read_exact(&mut h).ok()?;
    if &h[0..4] != b"RTR1" { return None; }
    let len = u32::from_le_bytes(h[9..13].try_into().unwrap()) as usize;
    if len > 65536 { return None; }
    let mut p = vec![0u8; len];
    s.read_exact(&mut p).ok()?;
    Some((h[4], u32::from_le_bytes(h[5..9].try_into().unwrap()),
          String::from_utf8(p).ok()?))
}

#[derive(Clone, Debug)]
struct Win { id: String, group: String, title: String, side: &'static str,
             focused: bool, surface: Option<u32>, gen: u64,
             // Popup/owned parenting (2026-12-24): owner
             // "-" + kind "top" default; owned/popup paint
             // under owner, no taskbar button.
             owner: String, kind: &'static str,
             // Modal + geometry (2026-12-24): modal owned
             // dialog redirects owner focus; geom is the
             // guest rect seat truth for popup placement.
             modal: bool, geom: Option<(i32,i32,u32,u32)>,
             // Popup grab/dismiss + minimize (2026-12-24):
             // grab popup-only guest truth, minimized
             // guest truth; owned/popup hidden derived
             // under a minimized owner.
             grab: bool, minimized: bool, maximized: bool,
             // Flashing/attention (2026-12-24): guest
             // HSHELL_FLASH truth, top+unfocused only;
             // host task button paints attention.
             flashing: bool,
             // Fullscreen (2026-12-25): guest
             // style-strip+rcMonitor truth, top only,
             // never minimized; presenter drives host
             // fullscreen from fs=, never faked.
             fullscreen: bool,
             // Task-button tooltip (2026-12-24):
             // trailing tooltip:<text|-> on win, real
             // full-title hover text top only.
             tooltip: Option<String> }
#[derive(Clone, Debug)]
struct Tray { id: String, tip: String, gen: u64,
    // Shell_NotifyIcon owner (hwnd, uid, cb, ver)
    // originated with the icon; None legacy/marker.
    owner: Option<(u64, u32, u32, u32)>,
    // Hidden/overflow truth (2026-12-24): guest
    // NotifyIconOverflowWindow / TBSTATE_HIDDEN icon;
    // host main tray row excludes it, click still
    // routes. Old records parse visible.
    hidden: bool,
    // Icon-ref truth (2026-12-24): trailing
    // icon:<ref|->, win field-13 format exact; host
    // Olive tray paints the icon, not just the title.
    icon: Option<String>,
    // Px truth (2026-12-24 tray icon pixels):
    // trailing px:<-|16:<2048 lower hex>> after icon,
    // real guest 16x16 BGRA; None = none, host paints
    // catalog icon-ref fallback, never fabricated.
    px: Option<String>,
    // Tooltip truth (2026-12-24): trailing
    // tooltip:<text|-> after px, real szTip hover
    // text; None = none known, host Olive tray shows
    // it on hover, never invented from the label.
    tooltip: Option<String> }

// Optional trailing hidden:0|hidden:1 (4/8-field),
// mirror exact vmci-seat parse_tray_hidden: Ok(None)
// absent (add visible, update keep), Err malformed.
fn parse_tray_hidden(f: &[&str]) -> Result<Option<bool>, ()> {
    match f.len() {
        3 | 7 => Ok(None),
        4 | 8 => match f[f.len() - 1] {
            "hidden:0" => Ok(Some(false)),
            "hidden:1" => Ok(Some(true)),
            _ => Err(()),
        },
        _ => Err(()),
    }
}
// Optional trailing icon:<ref|-> after owner/hidden,
// mirror exact vmci-seat parse_tray_icon: win field-13
// validation, markers refuse, absent keep / icon:- clear.
fn parse_tray_icon(f: &[&str], id: &str)
    -> Result<Option<Option<String>>, ()> {
    let last = f[f.len() - 1];
    let Some(r) = last.strip_prefix("icon:") else {
        if f[3..].iter().any(|x| x.starts_with("icon:")) {
            return Err(());
        }
        return Ok(None);
    };
    if !matches!(f.len() - 1, 3 | 4 | 7 | 8) { return Err(()); }
    if matches!(id, "tray:start" | "tray:identity"
                | "tray:profile") { return Err(()); }
    if r == "-" { return Ok(Some(None)); }
    if r.is_empty() || r.chars().count() > 256
        || r.trim() != r
        || r.chars().any(|c| (c as u32) < 32) {
        return Err(());
    }
    Ok(Some(Some(r.to_string())))
}
// Optional trailing tooltip:<text|-> after icon,
// mirror exact vmci-seat parse_tray_tooltip: '-'
// none, else 1..=128, no lead/trail space, no
// control, markers refuse, absent keep / clear.
fn parse_tray_tooltip(f: &[&str], id: &str)
    -> Result<Option<Option<String>>, ()> {
    let last = f[f.len() - 1];
    let Some(r) = last.strip_prefix("tooltip:") else {
        if f[3..].iter().any(|x| x.starts_with("tooltip:")) {
            return Err(());
        }
        return Ok(None);
    };
    if !matches!(f.len() - 1, 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10) {
        return Err(());
    }
    if matches!(id, "tray:start" | "tray:identity"
                | "tray:profile") { return Err(()); }
    if r == "-" { return Ok(Some(None)); }
    if r.is_empty() || r.chars().count() > 128
        || r.trim() != r
        || r.chars().any(|c| (c as u32) < 32) {
        return Err(());
    }
    Ok(Some(Some(r.to_string())))
}
// Optional trailing px:<-|16:<hex>> after icon,
// before tooltip, mirror exact vmci-seat
// parse_tray_px: 16x16 BGRA, 2048 lowercase hex,
// '-' none, absent keep, markers/malformed refuse.
fn parse_tray_px(f: &[&str], id: &str)
    -> Result<Option<Option<String>>, ()> {
    let last = f[f.len() - 1];
    let Some(r) = last.strip_prefix("px:") else {
        if f[3..].iter().any(|x| x.starts_with("px:")) {
            return Err(());
        }
        return Ok(None);
    };
    if !matches!(f.len() - 1, 3 | 4 | 5 | 7 | 8 | 9) {
        return Err(());
    }
    if matches!(id, "tray:start" | "tray:identity"
                | "tray:profile") { return Err(()); }
    if r == "-" { return Ok(Some(None)); }
    let Some(hex) = r.strip_prefix("16:") else {
        return Err(());
    };
    if hex.len() != 2048
        || !hex.bytes().all(|b| b.is_ascii_digit()
            || (b'a'..=b'f').contains(&b)) {
        return Err(());
    }
    Ok(Some(Some(r.to_string())))
}
// Optional trailing tooltip:<text|-> on win,
// mirror exact vmci-seat parse_win_tooltip.
fn parse_win_tooltip(f: &[&str])
    -> Result<Option<Option<String>>, ()>
{
    let last = f[f.len() - 1];
    let Some(r) = last.strip_prefix("tooltip:") else {
        if f.len() > 4
            && f[4..].iter()
                .any(|x| x.starts_with("tooltip:")) {
            return Err(());
        }
        return Ok(None);
    };
    if !matches!(f.len() - 1, 6 | 8 | 10 | 12 | 13 | 14 | 15) {
        return Err(());
    }
    if r == "-" { return Ok(Some(None)); }
    if r.is_empty() || r.chars().count() > 128
        || r.trim() != r
        || r.chars().any(|c| (c as u32) < 32) {
        return Err(());
    }
    Ok(Some(Some(r.to_string())))
}
fn tray_base_len(f: &[&str]) -> usize {
    let mut n = f.len();
    if f[n - 1].starts_with("tooltip:") { n -= 1; }
    if f[n - 1].starts_with("px:") { n -= 1; }
    if f[n - 1].starts_with("icon:") { n -= 1; }
    n
}
// Tray owner suffix, mirror exact guest C / vmci-seat.
fn parse_tray_owner(f: &[&str]) -> Option<(u64, u32, u32, u32)> {
    fn num(s: &str, prefix: &str) -> Option<u64> {
        let v = s.strip_prefix(prefix)?;
        if v.is_empty() || (v.len() > 1 && v.starts_with('0'))
            || !v.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        v.parse().ok()
    }
    let hwnd = num(f[3], "hwnd:")?;
    let uid = num(f[4], "uid:")?;
    let cb = num(f[5], "cb:")?;
    let ver = num(f[6], "ver:")?;
    if hwnd == 0 || cb == 0 || uid > 0xffff_ffff
        || cb > 0xffff_ffff
        || !(ver == 0 || ver == 3 || ver == 4)
        || (ver == 4 && uid > 0xffff) { return None; }
    Some((hwnd, uid as u32, cb as u32, ver as u32))
}

struct Host {
    wins: BTreeMap<String, Win>,
    tray: BTreeMap<String, Tray>,
    /// Pinned taskbar apps, guest truth id -> order
    /// (2026-12-24, svc86 mirror exact).
    pins: BTreeMap<String, u32>,
    /// Toast notifications, guest truth stack order
    /// (2026-12-24, svc86 mirror exact): (toast:<slug>,
    /// owner top id, title), re-add updates in place.
    toasts: Vec<(String, String, String)>,
    /// Jump List destinations, guest truth
    /// (2026-12-24, svc86 mirror exact): (app,
    /// section, order, label, target).
    jumps: Vec<(String, String, u32, String, String)>,
    /// Unified catalog apps, guest truth stack order
    /// (2026-12-25 weave, svc86 mirror exact): (id,
    /// name, icon-ref, icon-sha256|-, profile-ref,
    /// save-ref, start), re-add updates in place.
    apps: Vec<(String, String, String, String,
               String, String, bool)>,
    /// File associations, guest truth stack order
    /// (2026-12-25 weave, svc86 mirror exact): (app
    /// id, ext, priority canonical, enabled, mime),
    /// re-add updates in place, cap 512. Enabled must
    /// name current guest catalog truth; app-remove
    /// cascades assocs naming it.
    assocs: Vec<(String, String, String, bool,
                 String)>,
    /// Pending host->guest intents FIFO, same shape/cap
    /// as svc86: ("focus", win id) / ("start","tray:start").
    pending: Vec<(&'static str, String)>,
    /// Seat envelope idempotency (2026-12-25 weave,
    /// vmci-seat/guest C mirror exact): per-origin
    /// (epoch, last accepted lsn), 0 epoch = none yet.
    /// env|origin|epoch|lsn|<record> replay/duplicate/
    /// stale-epoch refuses whole; bare legacy records
    /// still apply (no replay protection claimed).
    env_host: (u64, u64),
    env_guest: (u64, u64),
    gen: u64,
    refused: u32,
}
impl Host {
    fn new() -> Self { Host { wins: BTreeMap::new(), tray: BTreeMap::new(),
        pins: BTreeMap::new(), toasts: Vec::new(),
        jumps: Vec::new(), apps: Vec::new(),
        assocs: Vec::new(),
        pending: Vec::new(),
        env_host: (0, 0), env_guest: (0, 0),
        gen: 0, refused: 0 } }
    // Reserved svc86 markers lifted out of the tray:
    // identity/session/profile/Start are first-class
    // host state, never tray tiles.
    fn identity(&self) -> Option<(String, String)> {
        let tip = &self.tray.get("tray:identity")?.tip;
        let rest = tip.strip_prefix("sid=")?;
        let (sid, session) = rest.split_once(" session=")?;
        if sid.starts_with("S-1-") && !session.is_empty()
            && session.bytes().all(|b| b.is_ascii_digit())
            && session != "0" {
            Some((sid.to_string(), session.to_string()))
        } else { None }
    }
    fn profile(&self) -> Option<&str> {
        self.tray.get("tray:profile").map(|t| t.tip.as_str())
            .filter(|s| !s.is_empty())
    }
    fn guest_start(&self) -> bool {
        self.tray.get("tray:start").map(|t| t.tip.as_str())
            == Some("Start")
    }
    fn hidden(&self, id: &str) -> bool {
        let mut cur = id.to_string();
        let mut seen = vec![cur.clone()];
        loop {
            let Some(w) = self.wins.get(&cur) else {
                return false;
            };
            if w.kind == "top" { return false; }
            if seen.contains(&w.owner) { return false; }
            match self.wins.get(&w.owner) {
                Some(o) if o.minimized => return true,
                Some(_) => {
                    seen.push(w.owner.clone());
                    cur = w.owner.clone();
                }
                None => return false,
            }
        }
    }
    fn coupled_count(&self, id: &str) -> usize {
        self.wins.keys().filter(|cid| {
            let mut cur = (*cid).clone();
            let mut seen = vec![cur.clone()];
            loop {
                let Some(w) = self.wins.get(&cur) else {
                    return false;
                };
                if w.kind == "top" { return false; }
                if w.owner == id { return true; }
                if seen.contains(&w.owner) { return false; }
                seen.push(w.owner.clone());
                cur = w.owner.clone();
            }
        }).count()
    }
    fn queue_intent(&mut self, kind: &'static str, id: &str)
        -> Result<usize, String>
    {
        if self.pending.iter().any(|(k, i)| *k == kind && i == id) {
            return Ok(self.pending.len());
        }
        if self.pending.len() >= 16 {
            self.refused += 1;
            return Err("intent-queue-full".into());
        }
        self.pending.push((kind, id.to_string()));
        Ok(self.pending.len())
    }
    // guest record: win|id|group|title|focused|surface
    //   [|owner|kind[|modal|geom[|grab|min]]] modal 1
    //   only owned, geom "-" or x,y,w,h, grab 1 only
    //   popup, min 0|1 (svc86 grammar exact); verbs
    //   grab|id|0|1 dismiss|id minimize|id restore|id
    //   task-restore|id task-minimize|id
    //   task-maximize|id task-close|id
    //   (host menu intents); win 13-field |max:0|1 top-only,
    //   14-field |flash:0|1 after max (flash:1 top +
    //   unfocused only, bad-flashing; attention truth);
    //   15-field |fs:0|1 after flash (2026-12-25
    //   weave, fs:1 top only never minimized,
    //   bad-fullscreen; guest fullscreen|id /
    //   unfullscreen|id flips reply fs=0|1, snapshot
    //   fs=1 after flash=1);
    //   trailing |tooltip:<text|-> after any win form
    //   (task-button tooltip 2026-12-24: real full-title
    //   hover text top only, tooltip:- explicit none,
    //   absent old-record none, malformed/misplaced/
    //   non-top bad-win-tooltip whole)
    // tray-add|id|tip[|owner][|hidden:0|1][|icon:<ref|->]
    // [|tooltip:<text|->] tray-update same,
    // tray-remove|id win-remove|id
    // (old records visible/iconless/tooltip-less)
    fn apply_guest(&mut self, rec: &str) -> Result<String, String> {
        // Seat envelope (2026-12-25 weave): relevance
        // plain -- seat ring owns shared truth both
        // faces paint into, one taskbar; vmci-seat,
        // guest C seat_core, nested intent arm and
        // shell_bridge all consume env|origin|epoch|
        // lsn|<record> with per-origin replay refusal,
        // but this mirror refused enveloped records
        // unknown-record, so a replayed guest win or
        // host click arriving enveloped (the normal
        // seat wire form) never reached the merged
        // face at all. Mirror vmci-seat apply exact:
        // per-origin monotonic lsn inside an epoch,
        // newer epoch resets lsn, stale epoch /
        // duplicate-or-older lsn refuses whole state
        // untouched, lsn commits only when the inner
        // record is accepted (refused inner may retry
        // same lsn), snapshot/nested env/malformed =
        // bad-envelope. Bare records unchanged.
        if rec == "env" || rec.starts_with("env|") {
            let mut it = rec.splitn(5, '|');
            let parsed = (|| {
                if it.next()? != "env" { return None; }
                let origin = it.next()?;
                if origin != "host" && origin != "guest" {
                    return None;
                }
                let num = |s: &str| -> Option<u64> {
                    if s.is_empty() || s.len() > 19
                        || !s.bytes().all(|b| b.is_ascii_digit())
                        || (s.len() > 1 && s.starts_with('0'))
                    { return None; }
                    let v: u64 = s.parse().ok()?;
                    if v == 0 { None } else { Some(v) }
                };
                let epoch = num(it.next()?)?;
                let lsn = num(it.next()?)?;
                let inner = it.next()?;
                if inner.is_empty() || inner == "snapshot"
                    || inner == "env"
                    || inner.starts_with("env|")
                { return None; }
                Some((origin, epoch, lsn, inner.to_string()))
            })();
            let Some((origin, epoch, lsn, inner)) = parsed
            else {
                self.gen += 1;
                self.refused += 1;
                return Err("bad-envelope".into());
            };
            let cur = if origin == "host" {
                self.env_host
            } else { self.env_guest };
            if epoch < cur.0 {
                self.gen += 1;
                self.refused += 1;
                return Err(format!(
                    "stale-epoch {origin} epoch={epoch} \
                     current={}", cur.0));
            }
            if epoch == cur.0 && lsn <= cur.1 {
                self.gen += 1;
                self.refused += 1;
                return Err(format!(
                    "duplicate-lsn {origin} epoch={epoch} \
                     lsn={lsn}"));
            }
            let out = self.apply_guest(&inner);
            if out.is_ok() {
                if origin == "host" {
                    self.env_host = (epoch, lsn);
                } else {
                    self.env_guest = (epoch, lsn);
                }
            }
            return out;
        }
        let f: Vec<&str> = rec.split('|').collect();
        self.gen += 1;
        let g = self.gen;
        let win_tooltip = if f[0] == "win" {
            match parse_win_tooltip(&f) {
                Ok(t) => t,
                Err(()) => {
                    let base = if f[f.len() - 1]
                        .starts_with("tooltip:")
                    { f.len() - 1 } else { f.len() };
                    if matches!(base, 6 | 8 | 10 | 12
                                | 13 | 14 | 15) {
                        self.refused += 1;
                        return Err(
                            "bad-win-tooltip".into());
                    }
                    None
                }
            }
        } else { None };
        let f_win: Vec<&str> = if win_tooltip.is_some() {
            f[..f.len() - 1].to_vec()
        } else { f.clone() };
        let win_fields = match f_win.as_slice() {
            ["win", id, group, title, focused, surface] =>
                Some((*id, *group, *title, *focused, *surface,
                      "-", "top", "0", "-", "0", "0",
                      "max:0", "flash:0", "fs:0")),
            ["win", id, group, title, focused, surface,
             owner, kind] =>
                Some((*id, *group, *title, *focused, *surface,
                      *owner, *kind, "0", "-", "0", "0",
                      "max:0", "flash:0", "fs:0")),
            ["win", id, group, title, focused, surface,
             owner, kind, modal, geom] =>
                Some((*id, *group, *title, *focused, *surface,
                      *owner, *kind, *modal, *geom, "0", "0",
                      "max:0", "flash:0", "fs:0")),
            ["win", id, group, title, focused, surface,
             owner, kind, modal, geom, grab, min] =>
                Some((*id, *group, *title, *focused, *surface,
                      *owner, *kind, *modal, *geom,
                      *grab, *min, "max:0", "flash:0", "fs:0")),
            ["win", id, group, title, focused, surface,
             owner, kind, modal, geom, grab, min, max] =>
                Some((*id, *group, *title, *focused, *surface,
                      *owner, *kind, *modal, *geom,
                      *grab, *min, *max, "flash:0", "fs:0")),
            ["win", id, group, title, focused, surface,
             owner, kind, modal, geom, grab, min, max,
             flash] =>
                Some((*id, *group, *title, *focused, *surface,
                      *owner, *kind, *modal, *geom,
                      *grab, *min, *max, *flash, "fs:0")),
            ["win", id, group, title, focused, surface,
             owner, kind, modal, geom, grab, min, max,
             flash, fs] =>
                Some((*id, *group, *title, *focused, *surface,
                      *owner, *kind, *modal, *geom,
                      *grab, *min, *max, *flash, *fs)),
            _ => None,
        };
        match f.as_slice() {
            ["win", ..] if win_fields.is_some() => {
                let (id, group, title, focused, surface,
                     owner, kind, modal, geom, grab, min, max,
                     flash, fs) = win_fields.unwrap();
                if self.wins.contains_key(id) { self.refused += 1; return Err(format!("duplicate-window {id}")); }
                let surf: u32 = surface.parse().map_err(|_| "bad-surface".to_string())?;
                if surf == 0 { self.refused += 1; return Err("rail-surface-zero".into()); }
                let kind_static: &'static str = match kind {
                    "top" => "top", "owned" => "owned",
                    "popup" => "popup",
                    _ => { self.refused += 1;
                           return Err("bad-kind".into()); }
                };
                if owner.is_empty() || owner.len() > 64
                    || owner == id
                    || (kind_static == "top") != (owner == "-") {
                    self.refused += 1;
                    return Err("bad-owner".into());
                }
                let modal_flag = match modal {
                    "0" => false,
                    "1" if kind_static == "owned" => true,
                    _ => { self.refused += 1;
                           return Err("bad-modal".into()); }
                };
                let geom_val =
                    match rt_vmci_seat::parse_shell_geom(geom) {
                        Some(g) => g,
                        None => { self.refused += 1;
                            return Err("bad-geometry".into()); }
                    };
                let grab_flag = match grab {
                    "0" => false,
                    "1" if kind_static == "popup" => true,
                    _ => { self.refused += 1;
                           return Err("bad-grab".into()); }
                };
                let min_flag = match min {
                    "0" => false,
                    "1" => true,
                    _ => { self.refused += 1;
                        return Err("bad-minimized".into()); }
                };
                let max_flag = match max {
                    "max:0" => false,
                    "max:1" if kind_static == "top" => true,
                    _ => { self.refused += 1;
                        return Err("bad-maximized".into()); }
                };
                let flash_flag = match flash {
                    "flash:0" => false,
                    "flash:1" if kind_static == "top"
                        && focused == "0" => true,
                    _ => { self.refused += 1;
                        return Err("bad-flashing".into()); }
                };
                let fs_flag = match fs {
                    "fs:0" => false,
                    "fs:1" if kind_static == "top"
                        && !min_flag => true,
                    _ => { self.refused += 1;
                        return Err("bad-fullscreen".into()); }
                };
                let win_tooltip = match win_tooltip {
                    Some(Some(t)) if kind_static == "top" =>
                        Some(t),
                    Some(Some(_)) => {
                        self.refused += 1;
                        return Err(
                            "bad-win-tooltip".into());
                    }
                    _ => None,
                };
                self.wins.insert(id.to_string(), Win { id: id.to_string(), group: group.to_string(),
                    title: title.to_string(), side: "guest", focused: focused == "1",
                    surface: Some(surf), gen: g,
                    owner: owner.to_string(), kind: kind_static,
                    modal: modal_flag, geom: geom_val,
                    grab: grab_flag, minimized: min_flag, maximized: max_flag,
                    flashing: flash_flag, fullscreen: fs_flag,
                    tooltip: win_tooltip.clone() });
                let mut detail = format!(
                    "win-added {id} group={group} rail_surface={surf}");
                if kind_static != "top" {
                    detail.push_str(&format!(
                        " owner={owner} kind={kind_static}"));
                }
                if modal_flag { detail.push_str(" modal=1"); }
                if let Some((x, y, gw, gh)) = geom_val {
                    detail.push_str(&format!(
                        " geom={x},{y},{gw},{gh}"));
                }
                if grab_flag { detail.push_str(" grab=1"); }
                if min_flag { detail.push_str(" min=1"); }
                if max_flag { detail.push_str(" max=1"); }
                if flash_flag { detail.push_str(" flash=1"); }
                if fs_flag { detail.push_str(" fs=1"); }
                if self.hidden(id) {
                    detail.push_str(" hidden=1");
                }
                if let Some(tooltip) = &win_tooltip {
                    detail.push_str(
                        &format!(" tooltip={tooltip}"));
                }
                Ok(detail)
            }
            ["win-remove", id] => {
                // Modal close: focus returns to owner.
                let focus_return = self.wins.get(*id)
                    .filter(|w| w.modal && w.side == "guest")
                    .map(|w| w.owner.clone())
                    .filter(|o| self.wins.contains_key(o));
                if let Some(owner) = &focus_return {
                    let queued = self.pending.iter()
                        .any(|(k, i)| *k == "focus" && i == owner);
                    if !queued && self.pending.len() >= 16 {
                        self.refused += 1;
                        return Err("intent-queue-full".into());
                    }
                }
                match self.wins.remove(*id) {
                    Some(w) if w.side == "guest" => {
                        // Toast owner gone = toast gone
                        // (2026-12-24 cascade, svc86).
                        self.toasts.retain(
                            |(_, owner, _)| owner != id);
                        self.pending.retain(|(k, i)|
                            !((*k == "focus" || *k == "dismiss"
                               || *k == "restore"
                               || *k == "minimize"
                               || *k == "maximize"
                               || *k == "task-restore"
                               || *k == "close") && i == id)
                            // Pending drag order naming the
                            // closed window is stale whole
                            // (vmci-seat mirror exact).
                            && !(*k == "task-order"
                                 && i.split('|')
                                     .any(|x| x == *id)));
                        let mut detail =
                            format!("win-removed {id}");
                        if let Some(owner) = focus_return {
                            let n = self.queue_intent(
                                "focus", &owner)
                                .unwrap_or(self.pending.len());
                            detail.push_str(&format!(
                                " focus-return={owner} \
                                 focus-pending={n}"));
                        }
                        Ok(detail)
                    }
                    Some(w) => { self.wins.insert(w.id.clone(), w); self.refused += 1; Err(format!("wrong-side {id}")) }
                    None => { self.refused += 1; Err(format!("stale-window {id}")) }
                }
            }
            ["tray-add", id, tip] | ["tray-add", id, tip, _]
            | ["tray-add", id, tip, _, _]
            | ["tray-add", id, tip, _, _, _]
            | ["tray-add", id, tip, _, _, _, _]
            | ["tray-add", id, tip, _, _, _, _, _]
            | ["tray-add", id, tip, _, _, _, _, _, _]
            | ["tray-add", id, tip, _, _, _, _, _, _, _]
            | ["tray-add", id, tip, _, _, _, _, _, _, _, _] => {
                let tooltip = match parse_tray_tooltip(&f, id) {
                    Ok(t) => t.flatten(),
                    Err(()) => { self.refused += 1;
                        return Err("bad-tray-tooltip".into()); }
                };
                let px_end = if f[f.len() - 1]
                        .starts_with("tooltip:") {
                    f.len() - 1 } else { f.len() };
                let px = match parse_tray_px(
                        &f[..px_end], id) {
                    Ok(p) => p.flatten(),
                    Err(()) => { self.refused += 1;
                        return Err("bad-tray-px".into()); }
                };
                let icon_end = if f[px_end - 1]
                        .starts_with("px:") {
                    px_end - 1 } else { px_end };
                let icon = match parse_tray_icon(
                        &f[..icon_end], id) {
                    Ok(i) => i.flatten(),
                    Err(()) => { self.refused += 1;
                        return Err("bad-tray-icon".into()); }
                };
                let base = tray_base_len(&f);
                let owner = if base >= 7 {
                    match parse_tray_owner(&f) {
                        Some(o) => Some(o),
                        None => { self.refused += 1;
                            return Err("bad-tray-owner".into()); }
                    }
                } else { None };
                let hidden = match parse_tray_hidden(&f[..base]) {
                    Ok(h) => h.unwrap_or(false),
                    Err(()) => { self.refused += 1;
                        return Err("bad-tray-hidden".into()); }
                };
                if self.tray.contains_key(*id) { self.refused += 1; return Err(format!("duplicate-tray {id}")); }
                self.tray.insert(id.to_string(), Tray { id: id.to_string(), tip: tip.to_string(), gen: g, owner, hidden, icon: icon.clone(), px: px.clone(), tooltip: tooltip.clone() });
                let mut d = format!("tray-added {id}");
                if let Some((h, u, c, v)) = owner {
                    d.push_str(&format!(
                        " owner=hwnd:{h} uid={u} cb={c} ver={v}"));
                }
                if hidden { d.push_str(" hidden=1"); }
                if let Some(icon) = &icon {
                    d.push_str(&format!(" icon={icon}"));
                }
                if let Some(px) = &px {
                    d.push_str(&format!(" px={px}"));
                }
                if let Some(tooltip) = &tooltip {
                    d.push_str(&format!(" tooltip={tooltip}"));
                }
                Ok(d)
            }
            ["tray-update", id, tip]
            | ["tray-update", id, tip, _]
            | ["tray-update", id, tip, _, _]
            | ["tray-update", id, tip, _, _, _]
            | ["tray-update", id, tip, _, _, _, _]
            | ["tray-update", id, tip, _, _, _, _, _]
            | ["tray-update", id, tip, _, _, _, _, _, _]
            | ["tray-update", id, tip, _, _, _, _, _, _, _]
            | ["tray-update", id, tip, _, _, _, _, _, _, _, _] => {
                let tooltip = match parse_tray_tooltip(&f, id) {
                    Ok(t) => t,
                    Err(()) => { self.refused += 1;
                        return Err("bad-tray-tooltip".into()); }
                };
                let px_end = if tooltip.is_some() {
                    f.len() - 1 } else { f.len() };
                let px = match parse_tray_px(
                        &f[..px_end], id) {
                    Ok(p) => p,
                    Err(()) => { self.refused += 1;
                        return Err("bad-tray-px".into()); }
                };
                let icon_end = if px.is_some() {
                    px_end - 1 } else { px_end };
                let icon = match parse_tray_icon(
                        &f[..icon_end], id) {
                    Ok(i) => i,
                    Err(()) => { self.refused += 1;
                        return Err("bad-tray-icon".into()); }
                };
                let base = tray_base_len(&f);
                let owner = if base >= 7 {
                    match parse_tray_owner(&f) {
                        Some(o) => Some(o),
                        None => { self.refused += 1;
                            return Err("bad-tray-owner".into()); }
                    }
                } else { None };
                let hidden = match parse_tray_hidden(&f[..base]) {
                    Ok(h) => h,
                    Err(()) => { self.refused += 1;
                        return Err("bad-tray-hidden".into()); }
                };
                match self.tray.get_mut(*id) {
                    Some(t) => { t.tip = tip.to_string(); t.gen = g;
                        if owner.is_some() { t.owner = owner; }
                        if let Some(h) = hidden { t.hidden = h; }
                        if let Some(i) = icon { t.icon = i; }
                        if let Some(p) = px { t.px = p; }
                        if let Some(tt) = tooltip { t.tooltip = tt; }
                        let mut d = format!(
                            "tray-updated {id} tip={tip}");
                        if t.hidden { d.push_str(" hidden=1"); }
                        if let Some(icon) = &t.icon {
                            d.push_str(&format!(" icon={icon}"));
                        }
                        if let Some(px) = &t.px {
                            d.push_str(&format!(" px={px}"));
                        }
                        if let Some(tooltip) = &t.tooltip {
                            d.push_str(&format!(
                                " tooltip={tooltip}"));
                        }
                        Ok(d) }
                    None => { self.refused += 1; Err(format!("stale-tray {id}")) }
                }
            }
            ["tray-remove", id] => {
                if self.tray.remove(*id).is_some() {
                    self.pending.retain(|(k, i)|
                        !((*k == "start" || *k == "tray"
                            || *k == "tray-context"
                            || *k == "tray-dblclick"
                            || *k == "tray-middleclick")
                          && i == id));
                    Ok(format!("tray-removed {id}"))
                }
                else { self.refused += 1; Err(format!("stale-tray {id}")) }
            }
            ["grab", id, state] => {
                if !self.wins.contains_key(*id) {
                    self.refused += 1;
                    return Err(format!("stale-window {id}"));
                }
                let grab_flag = match *state {
                    "0" => false, "1" => true,
                    _ => { self.refused += 1;
                           return Err("bad-grab".into()); }
                };
                if self.wins[*id].kind != "popup" {
                    self.refused += 1;
                    return Err("bad-grab".into());
                }
                self.wins.get_mut(*id).unwrap().grab =
                    grab_flag;
                Ok(format!("grab {id} grab={}",
                           grab_flag as u32))
            }
            ["dismiss", id] => {
                if !self.wins.contains_key(*id) {
                    self.refused += 1;
                    return Err(format!("stale-window {id}"));
                }
                if self.wins[*id].kind != "popup" {
                    self.refused += 1;
                    return Err("bad-dismiss".into());
                }
                if !self.wins[*id].grab {
                    self.refused += 1;
                    return Err("not-grabbed".into());
                }
                let n = self.queue_intent("dismiss", id)?;
                Ok(format!("dismiss {id} \
                    route=guest-dismiss grab=1 \
                    dismiss-pending={n}"))
            }
            ["task-restore", id] | ["task-minimize", id]
            | ["task-maximize", id]
            | ["task-close", id] => {
                // Classic task menu host intents (svc86
                // mirror exact): top only, already-
                // minimized / modal-open refuse whole,
                // guest truth never faked host-side.
                let verb = f[0];
                if !self.wins.contains_key(*id) {
                    self.refused += 1;
                    return Err(format!("stale-window {id}"));
                }
                if self.wins[*id].kind != "top" {
                    self.refused += 1;
                    return Err(format!(
                        "not-task-window {id}"));
                }
                if verb == "task-minimize"
                    && self.wins[*id].minimized {
                    self.refused += 1;
                    return Err(format!(
                        "already-minimized {id}"));
                }
                if verb == "task-maximize"
                    && self.wins[*id].minimized {
                    self.refused += 1;
                    return Err(format!(
                        "already-minimized {id}"));
                }
                if verb == "task-maximize"
                    && self.wins[*id].maximized {
                    self.refused += 1;
                    return Err(format!(
                        "already-maximized {id}"));
                }
                if verb == "task-restore"
                    && !self.wins[*id].minimized
                    && !self.wins[*id].maximized {
                    self.refused += 1;
                    return Err(format!(
                        "not-restorable {id}"));
                }
                if verb == "task-close" {
                    // Modal descendant, smallest id
                    // first (BTree order), cycle refuses.
                    let mut cur = id.to_string();
                    let mut seen = vec![cur.clone()];
                    loop {
                        let child = self.wins.values()
                            .find(|w| w.modal
                                && w.owner == cur)
                            .map(|w| w.id.clone());
                        match child {
                            None => break,
                            Some(cid) => {
                                if seen.contains(&cid) {
                                    self.refused += 1;
                                    return Err(
                                        "modal-cycle".into());
                                }
                                seen.push(cid.clone());
                                cur = cid;
                            }
                        }
                    }
                    if cur != *id {
                        self.refused += 1;
                        return Err(format!(
                            "modal-open modal={cur}"));
                    }
                }
                let (kind, route) =
                    if verb == "task-restore" {
                        ("task-restore", "guest-restore")
                    } else if verb == "task-minimize" {
                        ("minimize", "guest-minimize")
                    } else if verb == "task-maximize" {
                        ("maximize", "guest-maximize")
                    } else {
                        ("close", "guest-close")
                    };
                let n = self.queue_intent(kind, id)?;
                Ok(format!("{verb} {id} route={route} \
                    {kind}-pending={n}"))
            }
            ["toast-add", id, owner, title] => {
                // Toast truth (2026-12-24 guest toast
                // origination): svc86 mirror exact --
                // exact host grammar, owner current
                // top window either side, cap 8,
                // re-add updates in place.
                let refuse = |h: &mut Self, r: String| {
                    h.refused += 1; Err(r)
                };
                let slug = id.strip_prefix("toast:")
                    .unwrap_or("");
                let id_bad = id.len() > 64
                    || slug.is_empty()
                    || !matches!(slug.chars().next(),
                        Some(c) if c.is_ascii_lowercase()
                            || c.is_ascii_digit())
                    || !slug.chars().all(|c|
                        c.is_ascii_lowercase()
                        || c.is_ascii_digit()
                        || matches!(c, '.' | '_' | '-'));
                if id_bad {
                    return refuse(self,
                        format!("bad-toast {id}"));
                }
                let shape_bad = owner.len() > 64
                    || !((owner.len() > 6
                          && owner.starts_with("linux:"))
                         || (owner.len() > 5
                             && owner.starts_with(
                                 "hwnd:")))
                    || title.is_empty()
                    || title.len() > 128
                    || title.starts_with(' ')
                    || title.ends_with(' ')
                    || title.bytes().any(|b|
                        !(32..=126).contains(&b));
                if shape_bad {
                    return refuse(self,
                        format!("bad-toast {id}"));
                }
                let at = self.toasts.iter()
                    .position(|(t, _, _)| t == id);
                if at.is_none() && self.toasts.len() >= 8 {
                    return refuse(self,
                        "too-many-toasts".into());
                }
                let owner_top = self.wins.get(*owner)
                    .map(|w| w.kind == "top")
                    .unwrap_or(false);
                if !owner_top {
                    return refuse(self, format!(
                        "bad-toast-owner {owner}"));
                }
                let updated = at.is_some();
                match at {
                    Some(i) => {
                        self.toasts[i].1 =
                            owner.to_string();
                        self.toasts[i].2 =
                            title.to_string();
                    }
                    None => self.toasts.push((
                        id.to_string(),
                        owner.to_string(),
                        title.to_string())),
                }
                Ok(format!("{} {id} owner={owner} \
                    toasts={}",
                    if updated { "toast-updated" }
                    else { "toast-added" },
                    self.toasts.len()))
            }
            ["toast-remove", id] => {
                let slug = id.strip_prefix("toast:")
                    .unwrap_or("");
                let id_bad = id.len() > 64
                    || slug.is_empty()
                    || !matches!(slug.chars().next(),
                        Some(c) if c.is_ascii_lowercase()
                            || c.is_ascii_digit())
                    || !slug.chars().all(|c|
                        c.is_ascii_lowercase()
                        || c.is_ascii_digit()
                        || matches!(c, '.' | '_' | '-'));
                if id_bad {
                    self.refused += 1;
                    return Err(
                        format!("bad-toast {id}"));
                }
                match self.toasts.iter()
                    .position(|(t, _, _)| t == id) {
                    Some(i) => {
                        self.toasts.remove(i);
                        Ok(format!(
                            "toast-removed {id} \
                             toasts={}",
                            self.toasts.len()))
                    }
                    None => { self.refused += 1;
                        Err(format!(
                            "stale-toast {id}")) }
                }
            }

            ["jump-add", app, section, order, _, _]
            | ["jump-remove", app, section, order]
            | ["jump", app, section, order] => {
                // Jump List truth + jump intent
                // (2026-12-24): guest-originated per-app
                // pinned/recent/custom/task destinations, key
                // (app,section,order 0..15), cap 64,
                // re-add updates in place; host jump|
                // queues kind 16 only when the key is
                // current seat truth, target never
                // crosses back from the host.
                let verb = f[0];
                let refuse = |h: &mut Self, r: String| { h.refused += 1; Err(r) };
                let mut chars = app.chars();
                let app_bad = app.len() > 64
                    || matches!(*app, "tray:start"
                        | "tray:identity" | "tray:profile")
                    || !matches!(chars.next(),
                        Some(c) if c.is_ascii_lowercase()
                            || c.is_ascii_digit())
                    || !chars.all(|c| c.is_ascii_lowercase()
                        || c.is_ascii_digit()
                        || matches!(c, '.' | '_' | '-'));
                let order_v: Option<u32> =
                    if !order.is_empty()
                        && order.bytes()
                            .all(|b| b.is_ascii_digit())
                        && !(order.len() > 1
                             && order.starts_with('0')) {
                        order.parse().ok()
                            .filter(|v| *v < 16)
                    } else { None };
                if app_bad
                    || !matches!(*section,
                        "pinned" | "recent" | "custom" | "task")
                    || order_v.is_none() {
                    return refuse(self, format!("bad-jump {app} {section} {order}"));
                }
                let order_v = order_v.unwrap();
                let at = self.jumps.iter().position(
                    |(a, s, o, _, _)| a == app
                        && s == section && *o == order_v);
                if verb == "jump" {
                    if at.is_none() {
                        return refuse(self, format!("stale-jump {app} {section} {order_v}"));
                    }
                    let key = format!(
                        "{app}:{section}:{order_v}");
                    let n = self.queue_intent("jump", &key)?; Ok(format!("jump {key} route=guest-jump pending={n}"))
                } else if verb == "jump-remove" {
                    match at {
                        Some(i) => {
                            self.jumps.remove(i);
                            let key = format!(
                                "{app}:{section}:{order_v}");
                            self.pending.retain(
                                |(k, id)| !(*k == "jump"
                                    && *id == key));
                            let detail = format!(
                                "jump-removed {app} {section} {order_v} jumps={}",
                                self.jumps.len());
                            Ok(detail)
                        }
                        None => {
                            return refuse(self, format!("stale-jump {app} {section} {order_v}"));
                        }
                    }
                } else {
                    let (label, target) = (f[4], f[5]);
                    let shape_bad = label.is_empty()
                        || label.len() > 128
                        || label.starts_with(' ')
                        || label.ends_with(' ')
                        || label.bytes().any(|b|
                            !(32..=126).contains(&b))
                        || target.is_empty()
                        || target.len() > 256
                        || target.starts_with(' ')
                        || target.ends_with(' ')
                        || target.bytes().any(|b|
                            !(32..=126).contains(&b));
                    if shape_bad {
                        return refuse(self, format!("bad-jump {app} {section} {order_v}"));
                    }
                    if at.is_none()
                        && self.jumps.len() >= 64 {
                        return refuse(self, "too-many-jumps".into());
                    }
                    let updated = at.is_some();
                    match at {
                        Some(i) => {
                            self.jumps[i].3 =
                                label.to_string();
                            self.jumps[i].4 =
                                target.to_string();
                        }
                        None => self.jumps.push((
                            app.to_string(),
                            section.to_string(), order_v,
                            label.to_string(),
                            target.to_string())),
                    }
                    let detail = format!(
                        "{} {app} {section} {order_v} jumps={}",
                        if updated { "jump-updated" }
                        else { "jump-added" },
                        self.jumps.len());
                    Ok(detail)
                }
            }
            ["pin-add", id, _] | ["pin-update", id, _]
            | ["pin-remove", id]
            | ["pin", id] | ["unpin", id] => {
                // Pinned truth + pin/unpin intents
                // (2026-12-24): svc86 mirror exact --
                // guest truth verbs mutate pins, host
                // pin|/unpin| queue kind 14/15 only,
                // never flip pinned state host-side.
                let verb = f[0];
                let refuse = |h: &mut Self, r: String| {
                    h.refused += 1; Err(r)
                };
                if id.is_empty() {
                    return refuse(self, "empty-id".into());
                }
                if id.len() > 64 {
                    return refuse(self,
                        "field-too-long".into());
                }
                if matches!(*id, "tray:start"
                            | "tray:identity"
                            | "tray:profile") {
                    return refuse(self,
                        format!("marker-app {id}"));
                }
                let mut chars = id.chars();
                let id_bad = !matches!(chars.next(),
                        Some(c) if c.is_ascii_lowercase()
                                   || c.is_ascii_digit())
                    || !chars.all(|c| c.is_ascii_lowercase()
                        || c.is_ascii_digit()
                        || matches!(c, '.' | '_' | '-'));
                if id_bad {
                    return refuse(self,
                        format!("bad-app-id {id}"));
                }
                if verb == "pin" || verb == "unpin" {
                    if verb == "pin"
                        && self.pins.contains_key(*id) {
                        return refuse(self, format!(
                            "already-pinned {id}"));
                    }
                    if verb == "unpin"
                        && !self.pins.contains_key(*id) {
                        return refuse(self, format!(
                            "not-pinned {id}"));
                    }
                    let kind: &'static str =
                        if verb == "pin" { "pin" }
                        else { "unpin" };
                    let n = self.queue_intent(kind, id)?;
                    return Ok(format!(
                        "{verb} {id} route=guest-{verb} \
                         pending={n}"));
                }
                if verb == "pin-remove" {
                    if self.pins.remove(*id).is_some() {
                        self.pending.retain(|(k, i)|
                            !(*k == "unpin" && i == id));
                        return Ok(format!(
                            "pin-removed {id} pins={}",
                            self.pins.len()));
                    }
                    return refuse(self,
                        format!("stale-pin {id}"));
                }
                let order_s = f[2];
                let order: u32 = if !order_s.is_empty()
                    && order_s.bytes()
                        .all(|b| b.is_ascii_digit())
                    && !(order_s.len() > 1
                         && order_s.starts_with('0'))
                {
                    match order_s.parse() {
                        Ok(v) if v < 64 => v,
                        _ => return refuse(self,
                            "bad-pin-order".into()),
                    }
                } else {
                    return refuse(self,
                        "bad-pin-order".into());
                };
                if verb == "pin-add"
                    && self.pins.contains_key(*id) {
                    return refuse(self,
                        format!("duplicate-pin {id}"));
                }
                if verb == "pin-update"
                    && !self.pins.contains_key(*id) {
                    return refuse(self,
                        format!("stale-pin {id}"));
                }
                if self.pins.iter().any(|(k, o)|
                        k != id && *o == order) {
                    return refuse(self, format!(
                        "duplicate-pin-order {order}"));
                }
                if verb == "pin-add"
                    && self.pins.len() >= 64 {
                    return refuse(self,
                        "too-many-pins".into());
                }
                self.pins.insert(id.to_string(), order);
                if verb == "pin-add" {
                    self.pending.retain(|(k, i)|
                        !(*k == "pin" && i == id));
                }
                Ok(format!("{} {id} order={order} pins={}",
                    if verb == "pin-add" { "pin-added" }
                    else { "pin-updated" },
                    self.pins.len()))
            }
            ["launch", id, side] => self.launch_guest(id, side),
            ["focus", id] => {
                // Guest-originated focus flip (2026-12-25
                // weave): relevance plain -- seat ring
                // owns shared truth both faces paint
                // into, one taskbar; nested vsock
                // consumer and vmci-seat accept focus|id,
                // but this mirror refused it
                // unknown-record, so the merged face kept
                // painting the old window pressed after
                // the guest applied a host click. Mirror
                // nested _inner/apply_focus exact:
                // empty-id / field-too-long /
                // stale-window (linux: ids are host
                // paint, never guest focus truth) /
                // already-focused (sole guest focused,
                // not minimized) refuse whole; target
                // sole guest focused, minimized clears,
                // flashing stops on foreground.
                if id.is_empty() {
                    self.refused += 1;
                    Err("empty-id".into())
                } else if id.len() > 64 {
                    self.refused += 1;
                    Err("field-too-long".into())
                } else if !matches!(self.wins.get(*id),
                    Some(w) if w.side == "guest")
                {
                    self.refused += 1;
                    Err(format!("stale-window {id}"))
                } else {
                    let foc: Vec<&str> = self.wins.values()
                        .filter(|w| w.side == "guest"
                            && w.focused)
                        .map(|w| w.id.as_str()).collect();
                    if foc == [*id]
                        && !self.wins[*id].minimized
                    {
                        self.refused += 1;
                        Err(format!("already-focused {id}"))
                    } else {
                        for w in self.wins.values_mut() {
                            if w.side != "guest" { continue; }
                            w.focused = w.id == *id;
                            if w.id == *id {
                                w.minimized = false;
                                w.flashing = false;
                            }
                        }
                        Ok(format!("focus {id} focused=1"))
                    }
                }
            }
            ["maximize", id] | ["unmaximize", id] => {
                // Guest-originated maximized flip
                // (2026-12-25 weave): relevance plain --
                // seat ring owns shared truth both faces
                // paint into, one taskbar; nested vsock
                // consumer and vmci-seat accept
                // maximize|id / unmaximize|id, but this
                // mirror refused them unknown-record, so
                // the merged face kept painting max=
                // truth from win-add only after the guest
                // applied a host task-maximize/restore.
                // Mirror nested _inner exact: empty-id /
                // field-too-long / stale-window (linux:
                // ids are host paint, never guest max
                // truth) / not-task-window, then
                // maximize already-minimized before
                // already-maximized, unmaximize
                // not-restorable; refusals whole.
                let verb = f[0];
                let refuse = |h: &mut Self, r: String| {
                    h.refused += 1; Err(r)
                };
                if id.is_empty() {
                    refuse(self, "empty-id".into())
                } else if id.len() > 64 {
                    refuse(self, "field-too-long".into())
                } else if !matches!(self.wins.get(*id),
                    Some(w) if w.side == "guest")
                {
                    refuse(self,
                        format!("stale-window {id}"))
                } else if self.wins[*id].kind != "top" {
                    refuse(self,
                        format!("not-task-window {id}"))
                } else if verb == "maximize"
                    && self.wins[*id].minimized
                {
                    refuse(self,
                        format!("already-minimized {id}"))
                } else if verb == "maximize"
                    && self.wins[*id].maximized
                {
                    refuse(self,
                        format!("already-maximized {id}"))
                } else if verb == "unmaximize"
                    && !self.wins[*id].maximized
                {
                    refuse(self,
                        format!("not-restorable {id}"))
                } else {
                    let maximized = verb == "maximize";
                    self.wins.get_mut(*id).unwrap()
                        .maximized = maximized;
                    Ok(format!("{verb} {id} max={}",
                        maximized as u32))
                }
            }
            ["fullscreen", id] | ["unfullscreen", id] => {
                // Guest-originated fullscreen flip
                // (2026-12-25 weave): relevance plain --
                // seat ring owns shared window truth
                // both faces paint into, one
                // root/session/shell/profile; host
                // kind14/15 asked, but a guest window
                // going fullscreen itself never told
                // the host presenter. Mirror maximize
                // arm exact: empty-id / field-too-long /
                // stale-window (linux: ids host paint,
                // never guest fs truth) /
                // not-task-window, then fullscreen
                // already-minimized before already-
                // fullscreen; unfullscreen
                // not-fullscreen. Reply fs=1 / fs=0.
                let verb = f[0];
                let refuse = |h: &mut Self, r: String| {
                    h.refused += 1; Err(r)
                };
                if id.is_empty() {
                    refuse(self, "empty-id".into())
                } else if id.len() > 64 {
                    refuse(self, "field-too-long".into())
                } else if !matches!(self.wins.get(*id),
                    Some(w) if w.side == "guest")
                {
                    refuse(self,
                        format!("stale-window {id}"))
                } else if self.wins[*id].kind != "top" {
                    refuse(self,
                        format!("not-task-window {id}"))
                } else if verb == "fullscreen"
                    && self.wins[*id].minimized
                {
                    refuse(self,
                        format!("already-minimized {id}"))
                } else if verb == "fullscreen"
                    && self.wins[*id].fullscreen
                {
                    refuse(self,
                        format!("already-fullscreen {id}"))
                } else if verb == "unfullscreen"
                    && !self.wins[*id].fullscreen
                {
                    refuse(self,
                        format!("not-fullscreen {id}"))
                } else {
                    let fullscreen = verb == "fullscreen";
                    self.wins.get_mut(*id).unwrap()
                        .fullscreen = fullscreen;
                    Ok(format!("{verb} {id} fs={}",
                        fullscreen as u32))
                }
            }
            ["minimize", id] | ["restore", id] => {
                let verb = f[0];
                if !self.wins.contains_key(*id) {
                    self.refused += 1;
                    return Err(format!("stale-window {id}"));
                }
                let minimized = verb == "minimize";
                let w = self.wins.get_mut(*id).unwrap();
                w.minimized = minimized;
                // Minimized never fullscreen (fs:1 rule).
                if minimized { w.fullscreen = false; }
                Ok(format!("{verb} {id} min={} coupled={}",
                    minimized as u32,
                    self.coupled_count(id)))
            }
            ["click", id] => {
                // Record-form host click (2026-12-25
                // weave): relevance plain -- seat ring
                // owns shared truth both faces paint
                // into, one taskbar; vmci-seat, guest C
                // seat_core, nested intent arm and
                // shell_bridge sink_to_seat all consume
                // click|id / tray-click|id records, but
                // this mirror refused them
                // unknown-record, so a Start click
                // (tray-click|tray:start) or task click
                // arriving as a seat record never queued
                // its focus/start intent in the merged
                // face. Delegate to the existing
                // click_route/tray_* methods exact
                // (modal redirect, toggle-minimize,
                // restore chain, marker/stale refuse
                // whole); id bounds mirror vmci-seat
                // id_ok (empty-id / field-too-long).
                if id.is_empty() {
                    self.refused += 1;
                    Err("empty-id".into())
                } else if id.len() > 64 {
                    self.refused += 1;
                    Err("field-too-long".into())
                } else {
                    self.click_route(id)
                }
            }
            ["tray-click", id] => {
                if id.is_empty() {
                    self.refused += 1;
                    Err("empty-id".into())
                } else if id.len() > 64 {
                    self.refused += 1;
                    Err("field-too-long".into())
                } else {
                    self.tray_click(id)
                }
            }
            ["tray-context", id] => {
                if id.is_empty() {
                    self.refused += 1;
                    Err("empty-id".into())
                } else if id.len() > 64 {
                    self.refused += 1;
                    Err("field-too-long".into())
                } else {
                    self.tray_context(id)
                }
            }
            ["tray-dblclick", id] => {
                if id.is_empty() {
                    self.refused += 1;
                    Err("empty-id".into())
                } else if id.len() > 64 {
                    self.refused += 1;
                    Err("field-too-long".into())
                } else {
                    self.tray_dblclick(id)
                }
            }
            ["tray-middleclick", id] => {
                if id.is_empty() {
                    self.refused += 1;
                    Err("empty-id".into())
                } else if id.len() > 64 {
                    self.refused += 1;
                    Err("field-too-long".into())
                } else {
                    self.tray_middleclick(id)
                }
            }
            ["task-order", ..] => {
                // Drag-reorder order (2026-12-25 weave):
                // vmci-seat host verb mirror exact -- the
                // seat ring owns shared truth both faces
                // paint, so the full painted order queues
                // kind task-order (guest kind 17) here too
                // instead of refusing unknown-record while
                // vmci-seat/guest C consume it. Grammar:
                // 1..128 ids, no duplicates, linux:/hwnd:
                // prefixed, clean fields, >=1 hwnd:, else
                // bad-task-order whole; hwnd ids current
                // top else stale-window/not-task-window;
                // linux: ids host paint positions, relative
                // order only. Newer drag replaces pending
                // in place latest-wins; win-remove drops a
                // pending order naming the closed window.
                let ids = &f[1..];
                let mut seen: Vec<&str> = Vec::new();
                let mut bad = ids.is_empty()
                    || ids.len() > 128
                    || !ids.iter().any(|x|
                        x.starts_with("hwnd:"));
                for x in ids {
                    if x.len() > 64
                        || x.trim() != *x
                        || !(x.starts_with("linux:")
                             || x.starts_with("hwnd:"))
                        || seen.contains(x)
                    {
                        bad = true;
                    }
                    seen.push(x);
                }
                if bad {
                    self.refused += 1;
                    return Err("bad-task-order".into());
                }
                for x in ids {
                    if !x.starts_with("hwnd:") {
                        continue;
                    }
                    match self.wins.get(*x) {
                        None => {
                            self.refused += 1;
                            return Err(format!(
                                "stale-window {x}"));
                        }
                        Some(w) if w.kind != "top" => {
                            self.refused += 1;
                            return Err(format!(
                                "not-task-window {x}"));
                        }
                        Some(_) => {}
                    }
                }
                let joined = ids.join("|");
                let n = if let Some(slot) = self.pending
                    .iter_mut()
                    .find(|(k, _)| *k == "task-order")
                {
                    slot.1 = joined.clone();
                    self.pending.len()
                } else {
                    self.queue_intent("task-order",
                                      &joined)?
                };
                Ok(format!(
                    "task-order {joined} \
                     route=guest-task-order \
                     task-order-pending={n}"))
            }
            ["app", ..] | ["app-remove", ..] => {
                // Unified catalog origination
                // (2026-12-25 weave): relevance plain --
                // seat ring owns shared truth both faces
                // paint into, one Start; vmci-seat, guest
                // C seat_core and shell_bridge consume
                // app|/app-remove| guest catalog truth,
                // but this mirror refused them
                // unknown-record, so the merged face
                // never painted the guest Start list the
                // seat already accepted. Mirror the
                // vmci-seat arm exact: shape/start
                // (bad-app-record), id slug capped 64
                // (bad-id), icon sha '-' or 64 lower hex
                // (bad-icon-sha256), sides exactly guest
                // (bad-sides), preferred guest
                // (preferred-not-in-sides), clean
                // name/icon-ref/profile-ref/save-ref
                // (bad-<what>), cap 512 (too-many-apps,
                // re-add at cap updates in place keeping
                // paint position); app-remove shape
                // unknown-record, stale stale-app;
                // app-remove cascades assocs naming it
                // (assoc arm below, vmci-seat exact) so
                // merged truth stays paintable; launch stale
                // check still none, mirror vmci-seat.
                let app_id_ok = |id: &str| -> bool {
                    let mut chars = id.chars();
                    id.len() <= 64
                        && matches!(chars.next(),
                            Some(c) if c.is_ascii_lowercase()
                                || c.is_ascii_digit())
                        && chars.all(|c|
                            c.is_ascii_lowercase()
                            || c.is_ascii_digit()
                            || matches!(c, '.' | '_' | '-'))
                };
                if f[0] == "app-remove" {
                    if f.len() != 2 {
                        self.refused += 1;
                        return Err(format!(
                            "unknown-record {rec}"));
                    }
                    let id = f[1];
                    if !app_id_ok(id) {
                        self.refused += 1;
                        return Err(format!("bad-id {id}"));
                    }
                    match self.apps.iter().position(
                        |(a, ..)| a == id) {
                        Some(i) => {
                            self.apps.remove(i);
                            self.assocs.retain(
                                |(a, ..)| a != id);
                            Ok(format!(
                                "app-removed {id} apps={}",
                                self.apps.len()))
                        }
                        None => {
                            self.refused += 1;
                            Err(format!("stale-app {id}"))
                        }
                    }
                } else {
                    if f.len() != 10
                        || !matches!(f[9], "0" | "1") {
                        self.refused += 1;
                        return Err(
                            "bad-app-record".into());
                    }
                    let (id, name, icon, sha, sides,
                         preferred, profile, save, start) =
                        (f[1], f[2], f[3], f[4], f[5],
                         f[6], f[7], f[8], f[9]);
                    if !app_id_ok(id) {
                        self.refused += 1;
                        return Err(format!("bad-id {id}"));
                    }
                    if sha != "-"
                        && !(sha.len() == 64
                            && sha.bytes().all(|b|
                                b.is_ascii_digit()
                                || (b'a'..=b'f')
                                    .contains(&b))) {
                        self.refused += 1;
                        return Err(
                            "bad-icon-sha256".into());
                    }
                    if sides != "guest" {
                        self.refused += 1;
                        return Err("bad-sides".into());
                    }
                    if preferred != "guest" {
                        self.refused += 1;
                        return Err(
                            "preferred-not-in-sides"
                                .into());
                    }
                    for (value, what) in [
                        (name, "name"),
                        (icon, "icon-ref"),
                        (profile, "profile-ref"),
                        (save, "save-ref"),
                    ] {
                        if value.is_empty()
                            || value.len() > 256
                            || value.trim() != value {
                            self.refused += 1;
                            return Err(format!(
                                "bad-{what}"));
                        }
                    }
                    let at = self.apps.iter().position(
                        |(a, ..)| a == id);
                    if at.is_none()
                        && self.apps.len() >= 512 {
                        self.refused += 1;
                        return Err(
                            "too-many-apps".into());
                    }
                    let entry = (
                        id.to_string(), name.to_string(),
                        icon.to_string(), sha.to_string(),
                        profile.to_string(),
                        save.to_string(), start == "1");
                    let updated = at.is_some();
                    match at {
                        Some(i) => self.apps[i] = entry,
                        None => self.apps.push(entry),
                    }
                    Ok(format!(
                        "{} {id} apps={}",
                        if updated { "app-updated" }
                        else { "app-added" },
                        self.apps.len()))
                }
            }
            ["assoc", ..] | ["assoc-remove", ..] => {
                // Assoc origination mirror
                // (2026-12-25 weave): relevance plain
                // -- seat ring owns shared truth both
                // faces paint into, one catalog;
                // vmci-seat, guest C seat_core and
                // shell_bridge consume assoc|/
                // assoc-remove| guest file-association
                // truth, but this mirror refused them
                // unknown-record, so the merged face
                // never painted the associations the
                // seat already accepted and host
                // double-click could not resolve guest
                // truth here. Mirror the vmci-seat arm
                // exact: remove shape unknown-record,
                // bad-id, ext bad-assoc-record,
                // stale-assoc; add shape/ext/priority
                // canonical/enabled/mime
                // bad-assoc-record, bad-id, enabled
                // naming no guest catalog app
                // stale-app (disabled may name none),
                // cap 512 too-many-assocs, re-add
                // updates in place keeping paint
                // position. Taskbar paints
                // assocs=[id:ext] in guest stack order.
                let id_ok = |id: &str| -> bool {
                    let mut chars = id.chars();
                    id.len() <= 64
                        && matches!(chars.next(),
                            Some(c) if c.is_ascii_lowercase()
                                || c.is_ascii_digit())
                        && chars.all(|c|
                            c.is_ascii_lowercase()
                            || c.is_ascii_digit()
                            || matches!(c, '.' | '_' | '-'))
                };
                let ext_ok = |e: &str| -> bool {
                    let mut chars = e.chars();
                    (1..=32).contains(&e.len())
                        && matches!(chars.next(),
                            Some(c) if c.is_ascii_lowercase()
                                || c.is_ascii_digit())
                        && chars.all(|c|
                            c.is_ascii_lowercase()
                            || c.is_ascii_digit()
                            || matches!(c, '.' | '_' | '+'
                                        | '-'))
                };
                if f[0] == "assoc-remove" {
                    if f.len() != 3 {
                        self.refused += 1;
                        return Err(format!(
                            "unknown-record {rec}"));
                    }
                    let (id, ext) = (f[1], f[2]);
                    if !id_ok(id) {
                        self.refused += 1;
                        return Err(format!("bad-id {id}"));
                    }
                    if !ext_ok(ext) {
                        self.refused += 1;
                        return Err(
                            "bad-assoc-record".into());
                    }
                    match self.assocs.iter().position(
                        |(a, e, ..)| a == id && e == ext) {
                        Some(i) => {
                            self.assocs.remove(i);
                            Ok(format!(
                                "assoc-removed {id} {ext} \
                                 assocs={}",
                                self.assocs.len()))
                        }
                        None => {
                            self.refused += 1;
                            Err(format!(
                                "stale-assoc {id} {ext}"))
                        }
                    }
                } else {
                    if f.len() != 6 {
                        self.refused += 1;
                        return Err(
                            "bad-assoc-record".into());
                    }
                    let (id, ext, prio, enabled, mime) =
                        (f[1], f[2], f[3], f[4], f[5]);
                    let digits = prio.strip_prefix('-')
                        .unwrap_or(prio);
                    let mime_ok = {
                        let parts: Vec<&str> =
                            mime.split('/').collect();
                        parts.len() == 2 && parts.iter()
                            .all(|part| {
                                let mut chars =
                                    part.chars();
                                matches!(chars.next(),
                                    Some(c) if c
                                        .is_ascii_lowercase()
                                        || c.is_ascii_digit())
                                    && chars.all(|c| c
                                        .is_ascii_lowercase()
                                        || c.is_ascii_digit()
                                        || matches!(c, '.'
                                            | '+' | '-'))
                            })
                    };
                    if !ext_ok(ext)
                        || digits.is_empty()
                        || digits.len() > 10
                        || !digits.bytes().all(
                            |b| b.is_ascii_digit())
                        || (digits.len() > 1
                            && digits.starts_with('0'))
                        || prio == "-0"
                        || !matches!(enabled, "0" | "1")
                        || !mime_ok {
                        self.refused += 1;
                        return Err(
                            "bad-assoc-record".into());
                    }
                    if !id_ok(id) {
                        self.refused += 1;
                        return Err(format!("bad-id {id}"));
                    }
                    if enabled == "1"
                        && !self.apps.iter().any(
                            |(a, ..)| a == id) {
                        self.refused += 1;
                        return Err(format!(
                            "stale-app {id}"));
                    }
                    let at = self.assocs.iter().position(
                        |(a, e, ..)| a == id && e == ext);
                    if at.is_none()
                        && self.assocs.len() >= 512 {
                        self.refused += 1;
                        return Err(
                            "too-many-assocs".into());
                    }
                    let entry = (id.to_string(),
                        ext.to_string(), prio.to_string(),
                        enabled == "1", mime.to_string());
                    let updated = at.is_some();
                    match at {
                        Some(i) => self.assocs[i] = entry,
                        None => self.assocs.push(entry),
                    }
                    Ok(format!(
                        "{} {id} {ext} assocs={}",
                        if updated { "assoc-updated" }
                        else { "assoc-added" },
                        self.assocs.len()))
                }
            }
            _ => { self.refused += 1; Err(format!("unknown-record {rec}")) }
        }
    }
    fn add_linux(&mut self, id: &str, group: &str, title: &str) -> Result<String, String> {
        if self.wins.contains_key(id) { self.refused += 1; return Err(format!("duplicate-window {id}")); }
        self.gen += 1;
        self.wins.insert(id.into(), Win { id: id.into(), group: group.into(), title: title.into(),
            side: "linux", focused: false, surface: None, gen: self.gen,
            owner: "-".into(), kind: "top",
            modal: false, geom: None,
            grab: false, minimized: false, maximized: false,
            flashing: false, fullscreen: false,
            tooltip: None });
        Ok(format!("linux-win-added {id}"))
    }
    fn click_route(&mut self, id: &str) -> Result<String, String> {
        if !self.wins.contains_key(id) {
            self.refused += 1;
            return Err(format!("stale-window {id}"));
        }
        // Modal owner cannot take focus (2026-12-24):
        // descend modal owned children (smallest id
        // first), cycle refuses whole, paint unchanged.
        let mut target = id.to_string();
        let mut seen = vec![target.clone()];
        loop {
            let child = self.wins.values()
                .find(|w| w.modal && w.owner == target)
                .map(|w| w.id.clone());
            match child {
                None => break,
                Some(cid) => {
                    if seen.contains(&cid) {
                        self.refused += 1;
                        return Err("modal-cycle".into());
                    }
                    seen.push(cid.clone());
                    target = cid;
                }
            }
        }
        let (side, group, surface) = {
            let w = &self.wins[&target];
            (w.side, w.group.clone(), w.surface)
        };
        // Task-button toggle (2026-12-24 classic
        // taskbar, svc86 mirror): click on the
        // already-focused top window (not minimized,
        // no modal child) minimizes: guest queues the
        // minimize intent (kind 5), linux is host
        // paint only here. Pressed paint clears;
        // guest min/focused truth re-originates from
        // the guest arm, never faked as established.
        let toggle = target == id && {
            let w = &self.wins[id];
            w.focused && w.kind == "top" && !w.minimized
        };
        // Pressed/focused paint flips host-side at
        // click; guest intent queues to cross back
        // through svc86 (guest confirms by
        // originating real focus). Queue full
        // refuses whole, paint unchanged.
        // Minimized coupling: restore intents for the
        // minimized chain (topmost first) before focus;
        // capacity whole, paint unchanged on refusal.
        let mut restore_ids: Vec<String> = Vec::new();
        if side == "guest" && !toggle {
            let mut cur = target.clone();
            let mut seen2: Vec<String> = Vec::new();
            loop {
                if seen2.contains(&cur) { break; }
                seen2.push(cur.clone());
                let Some(w) = self.wins.get(&cur)
                else { break; };
                if w.minimized {
                    restore_ids.push(cur.clone());
                }
                if w.kind == "top" { break; }
                cur = w.owner.clone();
            }
            restore_ids.reverse();
            let need = restore_ids.iter().filter(|rid|
                !self.pending.iter().any(|(k, i)|
                    *k == "restore" && i == *rid)).count()
                + (!self.pending.iter().any(|(k, i)|
                    *k == "focus" && i == &target)) as usize;
            if self.pending.len() + need > 16 {
                self.refused += 1;
                return Err("intent-queue-full".into());
            }
            for rid in &restore_ids {
                self.queue_intent("restore", rid)?;
            }
        }
        let pending = if side == "guest" {
            self.queue_intent(
                if toggle { "minimize" } else { "focus" },
                &target)?
        } else { self.pending.len() };
        for w in self.wins.values_mut() {
            w.focused = !toggle && w.id == target;
        }
        let surf = surface.map(|s| s.to_string()).unwrap_or_else(|| "none".into());
        let restore_suffix = if restore_ids.is_empty() {
            String::new()
        } else {
            format!(" restore=[{}]", restore_ids.join(","))
        };
        if target != id {
            Ok(format!("click {id} route=guest-focus-modal modal={target} group={group} rail_surface={surf} focus-pending={pending}{restore_suffix}"))
        } else if toggle {
            let route = if side == "guest" {
                "guest-minimize-toggle"
            } else { "linux-minimize-toggle" };
            Ok(format!("click {id} route={route} group={group} rail_surface={surf} minimize-pending={pending}"))
        } else {
            let route = if side == "guest" { "guest-focus" } else { "linux-focus" };
            Ok(format!("click {id} route={route} group={group} rail_surface={surf} focus-pending={pending}{restore_suffix}"))
        }
    }
    fn launch_guest(&mut self, id: &str, side: &str)
        -> Result<String, String>
    {
        // Start right-click choose-side mirror of
        // vmci-seat launch|id|guest exact: only guest
        // crosses, catalog-grammar app id capped at
        // seat id bound, markers refuse whole, bad
        // side refuses whole, dedup pending kind
        // launch (guest kind 11). Catalog truth is
        // the host sink's; no purge source here.
        if id.is_empty() {
            self.refused += 1;
            return Err("empty-id".into());
        }
        if id.len() > 64 {
            self.refused += 1;
            return Err("field-too-long".into());
        }
        if matches!(id, "tray:start" | "tray:identity"
                    | "tray:profile") {
            self.refused += 1;
            return Err(format!("marker-app {id}"));
        }
        let mut chars = id.chars();
        let id_bad = !matches!(chars.next(),
                Some(c) if c.is_ascii_lowercase()
                           || c.is_ascii_digit())
            || !chars.all(|c| c.is_ascii_lowercase()
                || c.is_ascii_digit()
                || matches!(c, '.' | '_' | '-'));
        if id_bad {
            self.refused += 1;
            return Err(format!("bad-app-id {id}"));
        }
        if side != "guest" {
            self.refused += 1;
            return Err(format!("bad-launch-side {side}"));
        }
        let pending = self.queue_intent("launch", id)?;
        Ok(format!(
            "launch {id} side=guest route=guest-launch \
             pending={pending}"))
    }
    fn tray_click(&mut self, id: &str) -> Result<String, String> {
        if id == "tray:identity" || id == "tray:profile" {
            // Session markers are truth, not icons.
            self.refused += 1;
            Err(format!("marker-tray {id}"))
        } else if self.tray.contains_key(id) {
            // Non-start icon queues tray intent (kind 7).
            let pending = if id == "tray:start" {
                self.queue_intent("start", id)?
            } else { self.queue_intent("tray", id)? };
            let mut d = format!("tray-click {id} route=guest-tray pending={pending}");
            if id != "tray:start" {
                if let Some((h, _, _, _)) = self.tray[id].owner {
                    d.push_str(&format!(" owner=hwnd:{h}"));
                }
            }
            Ok(d)
        }
        else { self.refused += 1; Err(format!("stale-tray {id}")) }
    }
    fn tray_context(&mut self, id: &str) -> Result<String, String> {
        // Right-click mirror of vmci-seat tray-context:
        // markers incl. tray:start refuse, distinct
        // pending kind from left tray-click.
        if id == "tray:identity" || id == "tray:profile"
            || id == "tray:start" {
            self.refused += 1;
            Err(format!("marker-tray {id}"))
        } else if self.tray.contains_key(id) {
            let pending = self.queue_intent("tray-context", id)?;
            let mut d = format!("tray-context {id} route=guest-tray pending={pending}");
            if let Some((h, _, _, _)) = self.tray[id].owner {
                d.push_str(&format!(" owner=hwnd:{h}"));
            }
            Ok(d)
        }
        else { self.refused += 1; Err(format!("stale-tray {id}")) }
    }
    fn tray_dblclick(&mut self, id: &str) -> Result<String, String> {
        // Double-click mirror of vmci-seat
        // tray-dblclick: markers incl. tray:start
        // refuse, distinct pending kind (guest kind 9).
        if id == "tray:identity" || id == "tray:profile"
            || id == "tray:start" {
            self.refused += 1;
            Err(format!("marker-tray {id}"))
        } else if self.tray.contains_key(id) {
            let pending = self.queue_intent("tray-dblclick", id)?;
            let mut d = format!("tray-dblclick {id} route=guest-tray pending={pending}");
            if let Some((h, _, _, _)) = self.tray[id].owner {
                d.push_str(&format!(" owner=hwnd:{h}"));
            }
            Ok(d)
        }
        else { self.refused += 1; Err(format!("stale-tray {id}")) }
    }
    fn tray_middleclick(&mut self, id: &str) -> Result<String, String> {
        // Middle-click mirror of vmci-seat
        // tray-middleclick: markers incl. tray:start
        // refuse, distinct pending kind (guest kind 10).
        if id == "tray:identity" || id == "tray:profile"
            || id == "tray:start" {
            self.refused += 1;
            Err(format!("marker-tray {id}"))
        } else if self.tray.contains_key(id) {
            let pending = self.queue_intent("tray-middleclick", id)?;
            let mut d = format!("tray-middleclick {id} route=guest-tray pending={pending}");
            if let Some((h, _, _, _)) = self.tray[id].owner {
                d.push_str(&format!(" owner=hwnd:{h}"));
            }
            Ok(d)
        }
        else { self.refused += 1; Err(format!("stale-tray {id}")) }
    }
    // Bound render: the only taskbar text a presenter/bar
    // may paint guest truth from. armed = svc82-armed
    // record (sid, session, profile); None = unarmed.
    // Mismatch/missing/malformed refuses whole -- Err
    // carries the exact reason and no taskbar text, so a
    // second user's windows never partially render.
    fn taskbar_bound(&self, armed: Option<(&str, u32, &str)>)
        -> Result<String, String>
    {
        let refuse = |r: &str|
            Err(format!("session-binding refused: {r}"));
        let Some((armed_sid, armed_session, armed_profile)) = armed
        else { return refuse("unarmed-session") };
        if armed_sid.is_empty() || armed_profile.is_empty() {
            return refuse("armed-record-incomplete");
        }
        if !self.tray.contains_key("tray:identity") {
            return refuse("missing-identity-marker");
        }
        let Some((sid, session)) = self.identity() else {
            return refuse("malformed-identity-marker");
        };
        if sid != armed_sid { return refuse("sid-mismatch"); }
        if session.parse::<u32>().ok() != Some(armed_session) {
            return refuse("session-mismatch");
        }
        let Some(profile) = self.profile() else {
            return refuse("missing-profile-marker");
        };
        if profile != armed_profile {
            return refuse("profile-mismatch");
        }
        Ok(format!("{} bound sid={} session={} profile={} established=false",
            self.taskbar(), sid, armed_session, profile))
    }
    fn taskbar(&self) -> String {
        // grouped: group -> window ids, both sides merged, sorted
        let mut groups: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        // Taskbar buttons top only; owned/popup under owner.
        for w in self.wins.values() {
            if w.kind == "top" {
                groups.entry(&w.group).or_default().push(&w.id);
            }
        }
        let g: Vec<String> = groups.iter().map(|(k, v)| format!("{k}:[{}]", v.join(","))).collect();
        // Markers are not tray tiles: identity/profile/
        // Start render as first-class fields, tray list
        // carries visible real tray icons only --
        // hidden/overflow icons stay in state (click
        // routes) but never paint in the main row.
        let t: Vec<&str> = self.tray.values()
            .filter(|tr| !tr.hidden)
            .map(|tr| tr.id.as_str())
            .filter(|id| !matches!(*id,
                "tray:start" | "tray:identity" | "tray:profile"))
            .collect();
        let ident = self.identity()
            .map(|(sid, s)| format!("{sid} session={s}"))
            .unwrap_or_else(|| "none".into());
        let pend: Vec<String> = self.pending.iter()
            .map(|(k, id)| format!("{k}:{id}")).collect();
        let mut pin_list: Vec<(&String, &u32)> =
            self.pins.iter().collect();
        pin_list.sort_by_key(|(_, o)| **o);
        let pin_seg: Vec<String> = pin_list.iter()
            .map(|(id, o)| format!("{id}@{o}")).collect();
        let toast_seg: Vec<String> = self.toasts.iter()
            .map(|(id, owner, _)| format!("{id}@{owner}"))
            .collect();
        let jump_seg: Vec<String> = self.jumps.iter()
            .map(|(a, s, o, _, _)| format!("{a}:{s}:{o}"))
            .collect();
        let app_seg: Vec<&str> = self.apps.iter()
            .map(|(a, ..)| a.as_str()).collect();
        let assoc_seg: Vec<String> = self.assocs.iter()
            .map(|(a, e, ..)| format!("{a}:{e}"))
            .collect();
        format!("taskbar groups={} tray=[{}] wins={} \
                 guest_start={} identity={} profile={} \
                 pinned=[{}] toasts=[{}] jumps=[{}] \
                 apps=[{}] assocs=[{}] \
                 focus-pending count={} ids=[{}]",
            g.join(" "), t.join(","), self.wins.len(),
            self.guest_start() as u32, ident,
            self.profile().unwrap_or("none"),
            pin_seg.join(","), toast_seg.join(","),
            jump_seg.join(","), app_seg.join(","),
            assoc_seg.join(","),
            self.pending.len(), pend.join(","))
    }
}

fn main() {
    let mut pass = 0; let mut fail = 0;
    let mut check = |name: &str, ok: bool, detail: String| {
        if ok { pass += 1; println!("PASS {name} {detail}"); }
        else { fail += 1; println!("FAIL {name} {detail}"); }
    };
    // guest agent role: recorded ManagedShell-shaped records over loopback
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let records = vec![
        "win|hwnd:1001|notepad|Untitled - Notepad|1|7",
        "win|hwnd:1002|notepad|notes.txt - Notepad|0|8",
        "win|hwnd:2001|explorer|Documents|0|9",
        "tray-add|tray:simplewall|simplewall 3.8.7",
        "tray-add|tray:volume|Volume",
        "tray-update|tray:volume|Volume 40%",
        "win|hwnd:1001|notepad|duplicate|0|10",       // duplicate refused
        "tray-update|tray:ghost|nope",                  // stale refused
        "bogus|record",                                  // unknown refused
        "win|hwnd:3001|bad|ZeroSurface|0|0",             // RAIL surface 0 refused
        "tray-add|tray:probe|Probe|hwnd:9301|uid:7|cb:32769|ver:4",
        "tray-add|tray:bad|Bad|hwnd:0|uid:1|cb:32769|ver:0", // bad-tray-owner
        "tray-remove|tray:simplewall",
        "tray-remove|tray:simplewall",                   // stale refused
        "win-remove|hwnd:2001",
        "win-remove|hwnd:2001",                          // stale refused
    ];
    let n = records.len();
    let seat_records = records.clone();
    let guest = thread::spawn(move || {
        let mut s = TcpStream::connect(addr).unwrap();
        for (i, r) in records.iter().enumerate() {
            s.write_all(&frame(6, i as u32, r)).unwrap();
        }
        s.write_all(&frame(6, 999, "quit")).unwrap();
    });
    let (mut stream, _) = listener.accept().unwrap();
    let mut host = Host::new();
    let mut results: Vec<String> = Vec::new();
    loop {
        match read_frame(&mut stream) {
            Some((6, _, p)) if p == "quit" => break,
            Some((6, _, p)) => results.push(match host.apply_guest(&p) {
                Ok(m) => m, Err(e) => format!("refused {e}") }),
            _ => { results.push("refused bad-frame".into()); break; }
        }
    }
    guest.join().unwrap();
    check("guest_records", results.len() == n, format!("records={} results={}", n, results.len()));
    check("grouped_windows", host.wins.len() == 2 && host.wins.values().all(|w| w.group == "notepad"),
        host.taskbar());
    check("tray_lifecycle", host.tray.len() == 2 && host.tray["tray:volume"].tip == "Volume 40%"
        && host.tray["tray:probe"].owner == Some((9301, 7, 32769, 4)),
        format!("tray={:?}", host.tray.keys().collect::<Vec<_>>()));
    let refused = results.iter().filter(|r| r.starts_with("refused")).count();
    check("fail_closed", refused == 7, format!("refused={refused} {:?}", results.iter().filter(|r| r.starts_with("refused")).collect::<Vec<_>>()));
    // Tray hidden/overflow (2026-12-24): hidden icon in
    // state, excluded from taskbar main row, click still
    // routes, malformed hidden refuses whole, old
    // 3-field update keeps, hidden:0 clears back in.
    {
        let mut hh = Host::new();
        let a = hh.apply_guest(
            "tray-add|tray:vol|Volume|hwnd:9301|uid:7|cb:32769|ver:0|hidden:0").unwrap();
        let b = hh.apply_guest(
            "tray-add|tray:hid|Hid|hidden:1").unwrap();
        let bad = hh.apply_guest(
            "tray-add|tray:bad|Bad|hidden:2").unwrap_err();
        let bar1 = hh.taskbar();
        let click = hh.tray_click("tray:hid").unwrap();
        hh.apply_guest("tray-update|tray:hid|Hid2").unwrap();
        let kept = hh.tray["tray:hid"].hidden;
        hh.apply_guest(
            "tray-update|tray:hid|Hid2|hidden:0").unwrap();
        check("tray_hidden_overflow",
            a == "tray-added tray:vol owner=hwnd:9301 uid=7 cb=32769 ver=0"
            && b == "tray-added tray:hid hidden=1"
            && bad == "bad-tray-hidden"
            && bar1.contains("tray=[tray:vol]")
            && click.contains("route=guest-tray")
            && kept && !hh.tray["tray:hid"].hidden
            && hh.taskbar().contains("tray=[tray:hid,tray:vol]"),
            format!("bar={bar1} click={click}"));
    }
    // Tray icon-ref (2026-12-24): trailing icon:<ref|->
    // exact vmci-seat, bad/marker refuse whole, absent
    // update keeps, icon:- clears, hidden preserved.
    {
        let mut hi = Host::new();
        let a = hi.apply_guest(
            "tray-add|tray:vol|Volume|hwnd:9301|uid:7|cb:32769|ver:0|hidden:1|icon:win-explorer").unwrap();
        let bad = hi.apply_guest(
            "tray-add|tray:bad|Bad|icon:").unwrap_err();
        let marker = hi.apply_guest(
            "tray-add|tray:start|Start|icon:win-explorer").unwrap_err();
        hi.apply_guest("tray-update|tray:vol|Volume 40%").unwrap();
        let kept = hi.tray["tray:vol"].icon.as_deref()
            == Some("win-explorer") && hi.tray["tray:vol"].hidden;
        let click = hi.tray_click("tray:vol").unwrap();
        hi.apply_guest(
            "tray-update|tray:vol|Volume 40%|icon:-").unwrap();
        check("tray_icon_ref",
            a == "tray-added tray:vol owner=hwnd:9301 uid=7 cb=32769 ver=0 hidden=1 icon=win-explorer"
            && bad == "bad-tray-icon"
            && marker == "bad-tray-icon"
            && kept && click.contains("route=guest-tray")
            && hi.tray["tray:vol"].icon.is_none()
            && hi.tray.len() == 1,
            format!("a={a} click={click}"));
    }
    // Tray tooltip (2026-12-24): trailing
    // tooltip:<text|-> after icon exact vmci-seat,
    // bad/marker refuse whole, absent update keeps,
    // tooltip:- clears, hidden/icon preserved.
    {
        let mut ht = Host::new();
        let a = ht.apply_guest(
            "tray-add|tray:vol|Volume|hwnd:9301|uid:7|cb:32769|ver:0|hidden:1|icon:win-explorer|tooltip:Volume 40%").unwrap();
        let bad = ht.apply_guest(
            "tray-add|tray:bad|Bad|tooltip:").unwrap_err();
        let marker = ht.apply_guest(
            "tray-add|tray:start|Start|tooltip:Start").unwrap_err();
        ht.apply_guest("tray-update|tray:vol|Volume 41%").unwrap();
        let kept = ht.tray["tray:vol"].tooltip.as_deref()
            == Some("Volume 40%")
            && ht.tray["tray:vol"].icon.as_deref()
                == Some("win-explorer")
            && ht.tray["tray:vol"].hidden;
        let click = ht.tray_click("tray:vol").unwrap();
        ht.apply_guest(
            "tray-update|tray:vol|Volume 41%|tooltip:-").unwrap();
        check("tray_tooltip",
            a == "tray-added tray:vol owner=hwnd:9301 uid=7 cb=32769 ver=0 hidden=1 icon=win-explorer tooltip=Volume 40%"
            && bad == "bad-tray-tooltip"
            && marker == "bad-tray-tooltip"
            && kept && click.contains("route=guest-tray")
            && ht.tray["tray:vol"].tooltip.is_none()
            && ht.tray.len() == 1,
            format!("a={a} click={click}"));
    }
    // Tray px pixels (2026-12-24): trailing
    // px:<-|16:<2048 lower hex>> after icon, before
    // tooltip, exact vmci-seat; bad/marker refuse
    // whole, absent update keeps, px:- clears.
    {
        let px = format!("16:{}", "00112233".repeat(256));
        let mut hp = Host::new();
        let a = hp.apply_guest(&format!(
            "tray-add|tray:vol|Volume|hwnd:9301|uid:7|cb:32769|ver:0|hidden:1|icon:win-explorer|px:{px}|tooltip:Volume 40%")).unwrap();
        let bad = hp.apply_guest(
            "tray-add|tray:bad|Bad|px:16:zz").unwrap_err();
        let marker = hp.apply_guest(&format!(
            "tray-add|tray:start|Start|px:{px}")).unwrap_err();
        hp.apply_guest("tray-update|tray:vol|Volume 41%").unwrap();
        let kept = hp.tray["tray:vol"].px.as_deref()
            == Some(px.as_str())
            && hp.tray["tray:vol"].icon.as_deref()
                == Some("win-explorer")
            && hp.tray["tray:vol"].tooltip.as_deref()
                == Some("Volume 40%");
        let click = hp.tray_click("tray:vol").unwrap();
        hp.apply_guest(
            "tray-update|tray:vol|Volume 41%|px:-").unwrap();
        check("tray_px",
            a == format!("tray-added tray:vol owner=hwnd:9301 uid=7 cb=32769 ver=0 hidden=1 icon=win-explorer px={px} tooltip=Volume 40%")
            && bad == "bad-tray-px"
            && marker == "bad-tray-px"
            && kept && click.contains("route=guest-tray")
            && hp.tray["tray:vol"].px.is_none()
            && hp.tray.len() == 1,
            format!("a={a} click={click}"));
    }
    // Tray right-click (2026-12-24): distinct pending
    // kind, markers incl. start/stale refuse, owner exact.
    {
        let mut hc = Host::new();
        hc.apply_guest("tray-add|tray:vol|Volume|hwnd:9301|uid:7|cb:32769|ver:4").unwrap();
        hc.apply_guest("tray-add|tray:start|Start").unwrap();
        let left = hc.tray_click("tray:vol").unwrap();
        let right = hc.tray_context("tray:vol").unwrap();
        let right2 = hc.tray_context("tray:vol").unwrap();
        let m1 = hc.tray_context("tray:start").unwrap_err();
        let m2 = hc.tray_context("tray:ghost").unwrap_err();
        check("tray_context_right_click",
            left.contains("pending=1")
            && right == "tray-context tray:vol route=guest-tray pending=2 owner=hwnd:9301"
            && right2.contains("pending=2")
            && m1 == "marker-tray tray:start"
            && m2 == "stale-tray tray:ghost"
            && hc.taskbar().contains(
                "ids=[tray:tray:vol,tray-context:tray:vol]"),
            format!("{left} | {right} | {}", hc.taskbar()));
        hc.apply_guest("tray-remove|tray:vol").unwrap();
        check("tray_context_purge",
            hc.taskbar().contains("focus-pending count=0 ids=[]"),
            hc.taskbar());
    }
    // Tray double-click (2026-12-24): third distinct
    // pending kind, markers incl. start/stale refuse.
    {
        let mut hd = Host::new();
        hd.apply_guest("tray-add|tray:vol|Volume|hwnd:9301|uid:7|cb:32769|ver:4").unwrap();
        hd.apply_guest("tray-add|tray:start|Start").unwrap();
        let left = hd.tray_click("tray:vol").unwrap();
        let right = hd.tray_context("tray:vol").unwrap();
        let dbl = hd.tray_dblclick("tray:vol").unwrap();
        let dbl2 = hd.tray_dblclick("tray:vol").unwrap();
        let m1 = hd.tray_dblclick("tray:start").unwrap_err();
        let m2 = hd.tray_dblclick("tray:ghost").unwrap_err();
        check("tray_dblclick_double_click",
            left.contains("pending=1")
            && right.contains("pending=2")
            && dbl == "tray-dblclick tray:vol route=guest-tray pending=3 owner=hwnd:9301"
            && dbl2.contains("pending=3")
            && m1 == "marker-tray tray:start"
            && m2 == "stale-tray tray:ghost"
            && hd.taskbar().contains(
                "ids=[tray:tray:vol,tray-context:tray:vol,tray-dblclick:tray:vol]"),
            format!("{dbl} | {}", hd.taskbar()));
        hd.apply_guest("tray-remove|tray:vol").unwrap();
        check("tray_dblclick_purge",
            hd.taskbar().contains("focus-pending count=0 ids=[]"),
            hd.taskbar());
    }
    // Tray middle-click (2026-12-24): fourth distinct
    // pending kind, markers incl. start/stale refuse.
    {
        let mut hm = Host::new();
        hm.apply_guest("tray-add|tray:vol|Volume|hwnd:9301|uid:7|cb:32769|ver:4").unwrap();
        hm.apply_guest("tray-add|tray:start|Start").unwrap();
        let left = hm.tray_click("tray:vol").unwrap();
        let right = hm.tray_context("tray:vol").unwrap();
        let dbl = hm.tray_dblclick("tray:vol").unwrap();
        let mid = hm.tray_middleclick("tray:vol").unwrap();
        let mid2 = hm.tray_middleclick("tray:vol").unwrap();
        let m1 = hm.tray_middleclick("tray:start").unwrap_err();
        let m2 = hm.tray_middleclick("tray:ghost").unwrap_err();
        check("tray_middleclick_middle_click",
            left.contains("pending=1")
            && right.contains("pending=2")
            && dbl.contains("pending=3")
            && mid == "tray-middleclick tray:vol route=guest-tray pending=4 owner=hwnd:9301"
            && mid2.contains("pending=4")
            && m1 == "marker-tray tray:start"
            && m2 == "stale-tray tray:ghost"
            && hm.taskbar().contains(
                "ids=[tray:tray:vol,tray-context:tray:vol,tray-dblclick:tray:vol,tray-middleclick:tray:vol]"),
            format!("{mid} | {}", hm.taskbar()));
        hm.apply_guest("tray-remove|tray:vol").unwrap();
        check("tray_middleclick_purge",
            hm.taskbar().contains("focus-pending count=0 ids=[]"),
            hm.taskbar());
    }
    // Start choose-side launch (2026-12-24): guest
    // side queues kind launch, dedup exact; host
    // side/marker/bad id refuse whole exact.
    {
        let mut hl = Host::new();
        let a = hl.apply_guest("launch|notepad|guest")
            .unwrap();
        let a2 = hl.launch_guest("notepad", "guest")
            .unwrap();
        let host_side = hl.launch_guest("notepad", "host")
            .unwrap_err();
        let marker = hl.apply_guest(
            "launch|tray:profile|guest").unwrap_err();
        let bad = hl.launch_guest("Bad Id", "guest")
            .unwrap_err();
        check("launch_choose_guest",
            a == "launch notepad side=guest \
                  route=guest-launch pending=1"
            && a2.contains("pending=1")
            && host_side == "bad-launch-side host"
            && marker == "marker-app tray:profile"
            && bad == "bad-app-id Bad Id"
            && hl.taskbar().contains(
                "focus-pending count=1 ids=[launch:notepad]"),
            format!("{a} | {}", hl.taskbar()));
    }
    // host merge: Linux windows same taskbar
    let l1 = host.add_linux("wayland:dolphin", "dolphin", "Home - Dolphin").unwrap();
    let l2 = host.add_linux("wayland:konsole", "konsole", "Konsole").unwrap();
    let dup = host.add_linux("hwnd:1001", "x", "x").unwrap_err();
    check("linux_merge", host.wins.len() == 4, format!("{l1} {l2} dup={dup} {}", host.taskbar()));
    // click routing exact both sides + tray + stale
    let c1 = host.click_route("hwnd:1001").unwrap();
    let c2 = host.click_route("wayland:dolphin").unwrap();
    let c3 = host.tray_click("tray:volume").unwrap();
    let c3b = host.tray_click("tray:probe").unwrap();
    let c4 = host.click_route("hwnd:2001").unwrap_err();
    let c5 = host.tray_click("tray:simplewall").unwrap_err();
    check("click_routes", c1.contains("route=guest-minimize-toggle") && c1.contains("rail_surface=7")
        && c2.contains("route=linux-focus") && c3.contains("route=guest-tray")
        && c3b.contains("owner=hwnd:9301")
        && c4.contains("stale") && c5.contains("stale"),
        format!("{c1} | {c2} | {c3} | {c4} | {c5}"));
    let focused: Vec<&str> = host.wins.values().filter(|w| w.focused).map(|w| w.id.as_str()).collect();
    // Host clicks above flipped pressed paint: last
    // click was the Linux window, so it holds focus.
    check("focus_truth", focused == vec!["wayland:dolphin"], format!("focused={focused:?}"));
    check("counters", host.refused == 10, format!("refused_total={} gen={}", host.refused, host.gen));
    // svc86 seat leg: same recorded records (stub agent
    // payload, labelled exact) over the real seat channel
    // into the stub answerer state; host reads merged
    // guest truth back via snapshot + click-route.
    // established=false throughout: no real ManagedShell
    // agent, no guest run, membrane only.
    let (seat_addr, _seat_server) =
        rt_vmci_seat::spawn_stub_nk_tcp().unwrap();
    let mut seat = rt_vmci_seat::SeatClient::connect_tcp(
        &seat_addr, std::time::Duration::from_secs(2)).unwrap();
    let mut seat_accepted: Vec<bool> = Vec::new();
    let mut seat_established_any = false;
    for rec in &seat_records {
        let r = seat.shell(rec).unwrap();
        seat_accepted.push(r.accepted);
        seat_established_any |= r.established;
    }
    let rtr1_accepted: Vec<bool> = results.iter()
        .map(|r| !r.starts_with("refused")).collect();
    check("seat_records_match",
        seat_accepted == rtr1_accepted && !seat_established_any,
        format!("svc86 accepted={seat_accepted:?} rtr1={rtr1_accepted:?} established=false"));
    let snap = seat.shell("snapshot").unwrap();
    check("seat_snapshot",
        snap.accepted && !snap.established
            && snap.wins == 2 && snap.tray == 2
            && snap.text.contains(
                "taskbar groups=notepad:[hwnd:1001,hwnd:1002] tray=[tray:probe,tray:volume] wins=2")
            && snap.text.contains("tray tray:volume tip=Volume 40%"),
        format!("svc86 wins={} tray={} established=false", snap.wins, snap.tray));
    let sc1 = seat.shell("click|hwnd:1001").unwrap();
    let sc2 = seat.shell("tray-click|tray:volume").unwrap();
    let sc2b = seat.shell("tray-click|tray:probe").unwrap();
    check("seat_tray_owner_click",
        sc2b.accepted && sc2b.text.contains(
            "tray-click tray:probe route=guest-tray pending=3 owner=hwnd:9301"),
        "svc86 tray owner click exact established=false".into());
    let sc3 = seat.shell("click|hwnd:2001").unwrap();
    check("seat_click_routes",
        sc1.accepted && sc1.text.contains("route=guest-minimize-toggle")
            && sc1.text.contains("rail_surface=7")
            && sc2.accepted && sc2.text.contains("route=guest-tray")
            && !sc3.accepted && sc3.text.contains("stale-window hwnd:2001")
            && !sc1.established && !sc2.established && !sc3.established,
        "svc86 click guest-minimize-toggle/tray + stale refused established=false".into());
    // Focus/taskbar sync both sides + markers lifted:
    // fresh host, agent-shaped records incl. reserved
    // identity/profile/Start markers. Markers are
    // first-class state, not tray tiles; host click
    // flips pressed paint + queues guest intent deduped;
    // start click queues start intent; stale queues
    // nothing; win-remove purges its pending intent.
    let mut h2 = Host::new();
    for rec in [
        "win|hwnd:7001|notepad|agent notes - Notepad|1|7001",
        "win|hwnd:7002|explorer|Documents|0|7002",
        "tray-add|tray:volume|Volume",
        "tray-add|tray:start|Start",
        "tray-add|tray:identity|sid=S-1-5-21-111-222-333-1001 session=1",
        "tray-add|tray:profile|C:\\Users\\mikal",
    ] { h2.apply_guest(rec).unwrap(); }
    check("markers_lifted",
        h2.guest_start()
            && h2.identity() == Some((
                "S-1-5-21-111-222-333-1001".into(), "1".into()))
            && h2.profile() == Some("C:\\Users\\mikal")
            && h2.taskbar().contains("tray=[tray:volume]")
            && h2.taskbar().contains("guest_start=1")
            && h2.taskbar().contains("profile=C:\\Users\\mikal"),
        h2.taskbar());
    let fc = h2.click_route("hwnd:7002").unwrap();
    let fc2 = h2.click_route("hwnd:7002").unwrap();
    let st = h2.tray_click("tray:start").unwrap();
    let tc = h2.tray_click("tray:volume").unwrap();
    let marker = h2.tray_click("tray:identity").unwrap_err();
    let stale = h2.click_route("hwnd:9999").unwrap_err();
    check("focus_pending_sync",
        fc.contains("route=guest-focus")
            && fc.contains("focus-pending=1")
            && fc2.contains("route=guest-minimize-toggle")
            && fc2.contains("minimize-pending=2")
            && st.contains("pending=3")
            && tc.contains("pending=4")
            && marker.contains("marker-tray")
            && stale.contains("stale")
            && !h2.wins["hwnd:7002"].focused
            && !h2.wins["hwnd:7001"].focused
            && h2.taskbar().contains(
                "focus-pending count=4 ids=[focus:hwnd:7002,minimize:hwnd:7002,start:tray:start,tray:tray:volume]"),
        format!("{fc} | {fc2} | {st} | {}", h2.taskbar()));
    h2.apply_guest("win-remove|hwnd:7002").unwrap();
    h2.apply_guest("tray-remove|tray:start").unwrap();
    h2.apply_guest("tray-remove|tray:volume").unwrap();
    check("pending_purged_on_remove",
        h2.pending.is_empty() && !h2.guest_start()
            && h2.taskbar().contains("focus-pending count=0 ids=[]"),
        h2.taskbar());
    // svc86 leg of the same sync: click queues intent in
    // seat state, snapshot pending line exact, focused
    // flags stay guest truth (7001-style flip is host
    // paint only until guest applies + originates).
    let sfc = seat.shell("click|hwnd:1002").unwrap();
    let ssnap = seat.shell("snapshot").unwrap();
    check("seat_focus_pending",
        sfc.accepted && !sfc.established
            && sfc.text.contains("focus-pending=")
            && ssnap.text.contains("focus-pending count=")
            && ssnap.text.contains("focus:hwnd:1002")
            && ssnap.text.contains(
                "win hwnd:1001 group=notepad title=Untitled - Notepad focused=1")
            && ssnap.text.contains(
                "win hwnd:1002 group=notepad title=notes.txt - Notepad focused=0"),
        "svc86 click queues intent, guest focus truth unflipped established=false".into());
    // One-user session binding leg: arm svc82 with the
    // expected SID/profile on a fresh seat, feed the same
    // agent markers through svc86, binding passes and the
    // bound bar renders; every mismatch/unarmed/malformed
    // case refuses whole with its exact reason and renders
    // nothing. established=false throughout.
    let sid = "S-1-5-21-111-222-333-1001";
    let profile = "C:\\Users\\mikal";
    let mut bseat = rt_vmci_seat::StubNkSeat::default();
    let cfg = nk_logon::LogonConfig {
        user: "mikal".into(), domain: "RUSTYTREE".into(),
        secret_ref: "lsa:DefaultPassword".into(),
        target_session: 1, sid: sid.into(),
        profile: profile.into(), ..Default::default()
    };
    let payload = nk_logon::encode_arm_request(&cfg).unwrap();
    let (status, data) = bseat.handle(
        rt_vmci_seat::SVC_LOGON_ARM, &payload);
    let arm_ok = status == rt_vmci_seat::STATUS_OK
        && rt_vmci_seat::parse_logon_arm_result(&data)
            .map(|r| r.established).unwrap_or(false);
    for rec in [
        "win|hwnd:7001|notepad|agent notes - Notepad|1|7001",
        "tray-add|tray:start|Start",
        "tray-add|tray:identity|sid=S-1-5-21-111-222-333-1001 session=1",
        "tray-add|tray:profile|C:\\Users\\mikal",
    ] {
        let p = rt_vmci_seat::encode_shell_request(rec).unwrap();
        let (status, data) = bseat.handle(
            rt_vmci_seat::SVC_SHELL, &p);
        assert_eq!(status, rt_vmci_seat::STATUS_OK);
        assert!(rt_vmci_seat::parse_shell_result(&data)
            .map(|r| r.accepted && !r.established).unwrap_or(false));
    }
    let bound = bseat.shell_binding();
    let bar = h2.taskbar_bound(Some((sid, 1, profile)));
    check("session_binding_matched",
        arm_ok && bound.as_ref().map(|b| !b.established
            && b.sid == sid && b.session == 1
            && b.profile == profile).unwrap_or(false)
            && bar.as_ref().map(|t| t.contains("bound sid=")
                && t.contains("established=false")).unwrap_or(false),
        format!("bound={bound:?}"));
    let refusals: Vec<String> = [
        h2.taskbar_bound(None),
        h2.taskbar_bound(Some(("", 1, ""))),
        h2.taskbar_bound(Some(("S-1-5-21-111-222-333-1002", 1, profile))),
        h2.taskbar_bound(Some((sid, 2, profile))),
        h2.taskbar_bound(Some((sid, 1, "C:\\Users\\other"))),
        Host::new().taskbar_bound(Some((sid, 1, profile))),
    ].into_iter().map(|r| r.unwrap_err()).collect();
    check("session_binding_refusals",
        refusals == [
            "session-binding refused: unarmed-session",
            "session-binding refused: armed-record-incomplete",
            "session-binding refused: sid-mismatch",
            "session-binding refused: session-mismatch",
            "session-binding refused: profile-mismatch",
            "session-binding refused: missing-identity-marker",
        ],
        format!("refusals={refusals:?}"));
    // Frame/input ring leg (svc87): bound guest frame
    // paints into the host presenter with exact pixel-
    // read; torn/stale refused; host input queues only
    // for the focused bound window and poll drains it.
    // Membrane pattern frame, established=false always.
    {
        let p = rt_vmci_seat::encode_shell_request(
            "win|hwnd:7002|explorer|Documents|0|7002").unwrap();
        let (status, _) = bseat.handle(
            rt_vmci_seat::SVC_SHELL, &p);
        assert_eq!(status, rt_vmci_seat::STATUS_OK);
    }
    let frame_rec = rt_vmci_seat::FrameRecord {
        hwnd: 7001, seq: 1, x: 10, y: 20, w: 64, h: 48,
        format: rt_vmci_seat::FRAME_FORMAT_BGRA8,
        payload_kind: rt_vmci_seat::FRAME_PAYLOAD_INLINE,
        buffer_id: 0, buffer_offset: 0,
        dirty: vec![(0, 0, 64, 48)],
        pixels: rt_vmci_seat::render_test_frame(64, 48, 1),
    };
    let send87 = |seat: &mut rt_vmci_seat::StubNkSeat,
                  payload: &[u8]| {
        let (status, data) = seat.handle(
            rt_vmci_seat::SVC_FRAME_INPUT, payload);
        assert_eq!(status, rt_vmci_seat::STATUS_OK);
        rt_vmci_seat::parse_frame_input_result(&data).unwrap()
    };
    let fp = rt_vmci_seat::encode_frame_request(
        sid, 1, &frame_rec).unwrap();
    let fr = send87(&mut bseat, &fp);
    let (nonzero, checksum, corner, center) = bseat
        .frame_input.presenter.pixel_read(7001).unwrap();
    let mut torn = fp.clone();
    let last = torn.len() - 1;
    torn[last] ^= 0xff;
    let tr = send87(&mut bseat, &torn);
    let dup = send87(&mut bseat, &fp);
    check("frame_presenter_pixel_read",
        fr.accepted && !fr.established
            && fr.text.contains("nonzero-pixels=3072")
            && nonzero == 3072
            && checksum == rt_vmci_seat::frame_checksum(
                &rt_vmci_seat::render_test_frame(64, 48, 1))
            && corner == [32, 128, 64, 255]
            && center == [127, 127, 200, 255]
            && !tr.accepted
            && tr.text.contains("refusal: torn-frame")
            && dup.accepted
            && dup.text.contains("repainted=0"),
        format!("svc87 frame hwnd=7001 64x48 nonzero={nonzero} \
                 checksum={checksum:08x} corner={corner:?} \
                 center={center:?} torn refused, duplicate \
                 idempotent, established=false"));
    let key = rt_vmci_seat::InputEvent::key(7001, 0x41, true);
    let ir = send87(&mut bseat,
        &rt_vmci_seat::encode_frame_input_request(
            sid, 1, 1, &key).unwrap());
    let unfocused = rt_vmci_seat::InputEvent::key(7002, 0x41, true);
    let ur = send87(&mut bseat,
        &rt_vmci_seat::encode_frame_input_request(
            sid, 1, 1, &unfocused).unwrap());
    let wrong_sid = send87(&mut bseat,
        &rt_vmci_seat::encode_frame_input_request(
            "S-1-5-21-111-222-333-1002", 1, 2, &key).unwrap());
    let poll = send87(&mut bseat,
        &rt_vmci_seat::encode_frame_poll_request(
            sid, 1, rt_vmci_seat::FRAME_VERB_POLL_INPUT).unwrap());
    check("input_routing_refusals",
        ir.accepted && ir.count == 1 && !ir.established
            && !ur.accepted
            && ur.text.contains("refusal: unfocused-input-target")
            && !wrong_sid.accepted
            && wrong_sid.text.contains("refusal: sid-mismatch")
            && poll.accepted && poll.count == 1
            && poll.text.contains(
                "input-record hwnd=7001 seq=1 kind=4"),
        "svc87 input focused queued+drained, unfocused/sid \
         refused whole, established=false".into());
    // Popup/owned parenting (2026-12-24): owned/popup
    // records accepted with owner/kind, taskbar groups
    // top only, bad-kind/bad-owner refuse exact.
    {
        let mut h3 = Host::new();
        let d1 = h3.apply_guest(
            "win|hwnd:100|notepad|notes|0|100").unwrap();
        let d2 = h3.apply_guest(
            "win|hwnd:101|notepad|Save As|1|101|hwnd:100|owned")
            .unwrap();
        let d3 = h3.apply_guest(
            "win|hwnd:102|notepad|File menu|0|102|hwnd:100|popup")
            .unwrap();
        let e1 = h3.apply_guest(
            "win|hwnd:103|g|T|0|7|hwnd:100|child").unwrap_err();
        let e2 = h3.apply_guest(
            "win|hwnd:104|g|T|0|7|-|owned").unwrap_err();
        check("popup_owned_parenting",
            d1.contains("win-added hwnd:100")
            && d2.contains("owner=hwnd:100 kind=owned")
            && d3.contains("owner=hwnd:100 kind=popup")
            && e1 == "bad-kind" && e2 == "bad-owner"
            && h3.taskbar().contains(
                "groups=notepad:[hwnd:100]")
            && h3.taskbar().contains("wins=3"),
            h3.taskbar());
    }
    // Modal + geometry (2026-12-24): owner click
    // redirects paint+intent to modal, modal close
    // queues focus-return, bad-modal/bad-geometry and
    // modal-cycle refuse whole.
    {
        let mut h4 = Host::new();
        h4.apply_guest(
            "win|hwnd:100|notepad|notes|1|100|-|top|0|100,50,800,600")
            .unwrap();
        let d = h4.apply_guest(
            "win|hwnd:101|notepad|Save As|0|101|hwnd:100|owned|1|300,200,400,300")
            .unwrap();
        let c = h4.click_route("hwnd:100").unwrap();
        let e1 = h4.apply_guest(
            "win|hwnd:102|g|T|0|7|hwnd:100|popup|1|-")
            .unwrap_err();
        let e2 = h4.apply_guest(
            "win|hwnd:103|g|T|0|7|hwnd:100|popup|0|1,2,0,4")
            .unwrap_err();
        let focused: Vec<String> = h4.wins.values()
            .filter(|w| w.focused)
            .map(|w| w.id.clone()).collect();
        let rm = h4.apply_guest("win-remove|hwnd:101")
            .unwrap();
        let c2 = h4.click_route("hwnd:100").unwrap();
        check("modal_geometry_redirect",
            d.contains("kind=owned modal=1 geom=300,200,400,300")
            && c.contains("route=guest-focus-modal modal=hwnd:101")
            && focused == vec!["hwnd:101".to_string()]
            && e1 == "bad-modal" && e2 == "bad-geometry"
            && rm.contains("focus-return=hwnd:100")
            && c2.contains("route=guest-focus group=notepad")
            && h4.taskbar().contains(
                "focus-pending count=1 ids=[focus:hwnd:100]"),
            format!("{c} | {rm} | {}", h4.taskbar()));
        let mut h5 = Host::new();
        h5.apply_guest(
            "win|hwnd:201|g|A|0|1|hwnd:202|owned|1|-").unwrap();
        h5.apply_guest(
            "win|hwnd:202|g|B|0|2|hwnd:201|owned|1|-").unwrap();
        let e3 = h5.click_route("hwnd:201").unwrap_err();
        check("modal_cycle_refused",
            e3 == "modal-cycle" && h5.pending.is_empty(),
            format!("err={e3} pending={}", h5.pending.len()));
    }
    // Popup grab/dismiss + owned minimize/restore
    // (2026-12-24): grab popup-only, dismiss queues
    // guest intent, owner minimize hides owned/popup
    // derived, click queues restore+focus to modal,
    // bad tokens refuse whole.
    {
        let mut h6 = Host::new();
        h6.apply_guest(
            "win|hwnd:100|notepad|notes|1|100|-|top|0|-|0|0")
            .unwrap();
        h6.apply_guest(
            "win|hwnd:101|notepad|Save|0|101|hwnd:100|owned|1|-|0|0")
            .unwrap();
        let d = h6.apply_guest(
            "win|hwnd:102|notepad|File|0|102|hwnd:100|popup|0|-|1|0")
            .unwrap();
        let dis = h6.apply_guest("dismiss|hwnd:102").unwrap();
        let e1 = h6.apply_guest("grab|hwnd:100|1").unwrap_err();
        let e2 = h6.apply_guest(
            "win|hwnd:103|g|T|0|7|-|top|0|-|0|2").unwrap_err();
        let mn = h6.apply_guest("minimize|hwnd:100").unwrap();
        let hidden_owned = h6.hidden("hwnd:101");
        let hidden_popup = h6.hidden("hwnd:102");
        let c = h6.click_route("hwnd:100").unwrap();
        let rs = h6.apply_guest("restore|hwnd:100").unwrap();
        check("grab_dismiss_minimize_coupling",
            d.contains("kind=popup grab=1")
            && dis.contains("route=guest-dismiss")
            && e1 == "bad-grab" && e2 == "bad-minimized"
            && mn.contains("min=1 coupled=2")
            && hidden_owned && hidden_popup
            && c.contains("route=guest-focus-modal modal=hwnd:101")
            && c.contains("restore=[hwnd:100]")
            && rs.contains("min=0 coupled=2")
            && !h6.hidden("hwnd:101")
            && h6.taskbar().contains(
                "ids=[dismiss:hwnd:102,restore:hwnd:100,focus:hwnd:101]"),
            format!("{c} | {}", h6.taskbar()));
    }
    // Classic task menu host intents (2026-12-24):
    // task-minimize/task-close queue minimize/close,
    // top only, already-minimized/modal-open refuse,
    // guest min truth never faked, purge on remove.
    {
        let mut h7 = Host::new();
        for rec in [
            "win|hwnd:500|notepad|notes|1|500|-|top|0|-|0|0",
            "win|hwnd:501|notepad|Save|0|501|hwnd:500|owned|1|-|0|0",
            "win|hwnd:503|wordpad|doc|0|503|-|top|0|-|0|1",
        ] { h7.apply_guest(rec).unwrap(); }
        let e1 = h7.apply_guest("task-close|hwnd:500")
            .unwrap_err();
        let e2 = h7.apply_guest("task-minimize|hwnd:503")
            .unwrap_err();
        let e3 = h7.apply_guest("task-close|hwnd:501")
            .unwrap_err();
        let tm = h7.apply_guest("task-minimize|hwnd:500")
            .unwrap();
        let min_faked = h7.wins["hwnd:500"].minimized;
        h7.apply_guest("win-remove|hwnd:501").unwrap();
        let tc = h7.apply_guest("task-close|hwnd:500")
            .unwrap();
        let pend = h7.taskbar();
        h7.apply_guest("win-remove|hwnd:500").unwrap();
        check("task_menu_intents",
            e1 == "modal-open modal=hwnd:501"
            && e2 == "already-minimized hwnd:503"
            && e3 == "not-task-window hwnd:501"
            && tm.contains("route=guest-minimize")
            && !min_faked
            && tc.contains("route=guest-close")
            && pend.contains(
                "ids=[minimize:hwnd:500,focus:hwnd:500,close:hwnd:500]")
            && h7.pending.is_empty(),
            format!("{tm} | {tc} | {pend}"));
    }
    // Maximize (2026-12-24 weave): win max:1 truth +
    // task-maximize queue, refusals exact, purge.
    {
        let mut h8 = Host::new();
        for rec in [
            "win|hwnd:510|notepad|notes|1|510|-|top|0|-|0|0|max:0",
            "win|hwnd:511|wordpad|max|0|511|-|top|0|-|0|0|max:1",
            "win|hwnd:512|wordpad|doc|0|512|-|top|0|-|0|1",
        ] { h8.apply_guest(rec).unwrap(); }
        let e1 = h8.apply_guest("task-maximize|hwnd:511")
            .unwrap_err();
        let e2 = h8.apply_guest("task-maximize|hwnd:512")
            .unwrap_err();
        let e3 = h8.apply_guest(
            "win|hwnd:513|a|t|0|513|hwnd:510|owned|0|-|0|0|max:1")
            .unwrap_err();
        let tm = h8.apply_guest("task-maximize|hwnd:510")
            .unwrap();
        let max_faked = h8.wins["hwnd:510"].maximized;
        let pend = h8.taskbar();
        h8.apply_guest("win-remove|hwnd:510").unwrap();
        check("task_menu_maximize",
            e1 == "already-maximized hwnd:511"
            && e2 == "already-minimized hwnd:512"
            && e3 == "bad-maximized"
            && tm.contains("route=guest-maximize")
            && tm.contains("maximize-pending=1")
            && !max_faked
            && pend.contains("ids=[maximize:hwnd:510]")
            && h8.pending.is_empty(),
            format!("{tm} | {pend}"));
    }
    // Restore-from-maximized (2026-12-24 weave):
    // task-restore queue max+min, refusals, purge.
    {
        let mut h9 = Host::new();
        for rec in [
            "win|hwnd:610|notepad|notes|1|610|-|top|0|-|0|0|max:0",
            "win|hwnd:611|wordpad|max|0|611|-|top|0|-|0|0|max:1",
            "win|hwnd:612|wordpad|doc|0|612|-|top|0|-|0|1",
            "win|hwnd:613|notepad|Save|0|613|hwnd:611|owned|1|-|0|0",
        ] { h9.apply_guest(rec).unwrap(); }
        let e1 = h9.apply_guest("task-restore|hwnd:610")
            .unwrap_err();
        let e2 = h9.apply_guest("task-restore|hwnd:613")
            .unwrap_err();
        let e3 = h9.apply_guest("task-restore|hwnd:999")
            .unwrap_err();
        let tr = h9.apply_guest("task-restore|hwnd:611")
            .unwrap();
        let tr2 = h9.apply_guest("task-restore|hwnd:611")
            .unwrap();
        let tr3 = h9.apply_guest("task-restore|hwnd:612")
            .unwrap();
        let max_faked = !h9.wins["hwnd:611"].maximized;
        let pend = h9.taskbar();
        h9.apply_guest("win-remove|hwnd:611").unwrap();
        check("task_menu_restore",
            e1 == "not-restorable hwnd:610"
            && e2 == "not-task-window hwnd:613"
            && e3 == "stale-window hwnd:999"
            && tr.contains("route=guest-restore")
            && tr.contains("task-restore-pending=1")
            && tr2.contains("task-restore-pending=1")
            && tr3.contains("task-restore-pending=2")
            && !max_faked
            && pend.contains(
                "ids=[task-restore:hwnd:611,\
                 task-restore:hwnd:612]")
            && h9.pending.len() == 1,
            format!("{tr} | {pend}"));
    }
    {
        // Window attention/flashing (2026-12-24):
        // 14-field flash:1 top+unfocused truth stored,
        // focused/owned/malformed bad-flashing whole,
        // clear re-originates without it.
        let mut h10 = Host::new();
        let a1 = h10.apply_guest(
            "win|hwnd:710|chat|ping|0|710|-|top|0|-|0|0|max:0|flash:1")
            .unwrap();
        let e1 = h10.apply_guest(
            "win|hwnd:711|a|t|1|711|-|top|0|-|0|0|max:0|flash:1")
            .unwrap_err();
        let e2 = h10.apply_guest(
            "win|hwnd:711|a|t|0|711|hwnd:710|owned|0|-|0|0|max:0|flash:1")
            .unwrap_err();
        let e3 = h10.apply_guest(
            "win|hwnd:711|a|t|0|711|-|top|0|-|0|0|max:0|flash:2")
            .unwrap_err();
        let stored = h10.wins["hwnd:710"].flashing;
        h10.apply_guest("win-remove|hwnd:710").unwrap();
        h10.apply_guest("win|hwnd:710|chat|ping|1|710")
            .unwrap();
        check("window_flashing",
            a1.contains("flash=1") && stored
            && e1 == "bad-flashing" && e2 == "bad-flashing"
            && e3 == "bad-flashing"
            && !h10.wins["hwnd:710"].flashing,
            format!("{a1} | {e1} {e2} {e3}"));
    }
    // Task-button tooltip (2026-12-24): trailing
    // tooltip:<text|-> after any win form, top only,
    // tooltip:-/absent none, malformed/misplaced/
    // non-top bad-win-tooltip whole.
    {
        let mut h11 = Host::new();
        let a1 = h11.apply_guest(
            "win|hwnd:720|notepad|agent notes - Notepad|0|720|tooltip:agent notes - Notepad")
            .unwrap();
        h11.apply_guest(
            "win|hwnd:721|wordpad|doc|0|721|tooltip:-")
            .unwrap();
        h11.apply_guest("win|hwnd:722|wordpad|old|0|722")
            .unwrap();
        let e1 = h11.apply_guest(
            "win|hwnd:723|a|t|0|723|tooltip: x")
            .unwrap_err();
        let e2 = h11.apply_guest(
            "win|hwnd:723|a|t|0|723|hwnd:720|owned|tooltip:X")
            .unwrap_err();
        let e3 = h11.apply_guest(
            "win|hwnd:723|a|t|0|723|tooltip:X|hidden:1")
            .unwrap_err();
        check("task_button_tooltip",
            a1.contains("tooltip=agent notes - Notepad")
            && h11.wins["hwnd:720"].tooltip.as_deref()
                == Some("agent notes - Notepad")
            && h11.wins["hwnd:721"].tooltip.is_none()
            && h11.wins["hwnd:722"].tooltip.is_none()
            && e1 == "bad-win-tooltip"
            && e2 == "bad-win-tooltip"
            && e3 == "bad-win-tooltip"
            && !h11.wins.contains_key("hwnd:723"),
            format!("{a1} | {e1} {e2} {e3}"));
    }
    // Pinned truth (2026-12-24): guest pin-add/
    // update/remove, host pin/unpin intents only,
    // taskbar pinned=[id@order] order-sorted,
    // dup/stale/already/not refuse whole.
    {
        let mut h12 = Host::new();
        let a1 = h12.apply_guest("pin|notepad").unwrap();
        let a2 = h12.apply_guest("pin-add|wordpad|1")
            .unwrap();
        h12.apply_guest("pin-add|notepad|0").unwrap();
        let e1 = h12.apply_guest("pin-add|steam|0")
            .unwrap_err();
        let e2 = h12.apply_guest("pin|notepad")
            .unwrap_err();
        let e3 = h12.apply_guest("unpin|steam")
            .unwrap_err();
        let a3 = h12.apply_guest("unpin|notepad")
            .unwrap();
        h12.apply_guest("pin-remove|notepad").unwrap();
        check("pinned_quick_launch",
            a1.contains("route=guest-pin")
            && a2 == "pin-added wordpad order=1 pins=1"
            && e1 == "duplicate-pin-order 0"
            && e2 == "already-pinned notepad"
            && e3 == "not-pinned steam"
            && a3.contains("route=guest-unpin")
            && h12.taskbar().contains(
                "pinned=[wordpad@1]")
            && h12.pending.is_empty(),
            format!("{a1} | {a2} | {}", h12.taskbar()));
    }
    // Toast truth (2026-12-24 guest toast
    // origination): exact host grammar, owner
    // current top, re-add updates in place,
    // stale/bad/bad-owner refuse whole, owner
    // win-remove cascades, taskbar toasts segment.
    {
        let mut h13 = Host::new();
        h13.apply_guest(
            "win|hwnd:9101|notepad|Toast Owner|0|9101")
            .unwrap();
        let a1 = h13.apply_guest(
            "toast-add|toast:save|hwnd:9101|Saved")
            .unwrap();
        h13.apply_guest(
            "toast-add|toast:dl|hwnd:9101|Download done")
            .unwrap();
        let a2 = h13.apply_guest(
            "toast-add|toast:save|hwnd:9101|Saved v2")
            .unwrap();
        let e1 = h13.apply_guest(
            "toast-add|toast:Bad|hwnd:9101|X")
            .unwrap_err();
        let e2 = h13.apply_guest(
            "toast-add|toast:x|hwnd:9999|X")
            .unwrap_err();
        let e3 = h13.apply_guest("toast-remove|toast:ghost")
            .unwrap_err();
        let seg = h13.taskbar();
        h13.apply_guest("win-remove|hwnd:9101").unwrap();
        check("toast_truth",
            a1 == "toast-added toast:save \
                   owner=hwnd:9101 toasts=1"
            && a2 == "toast-updated toast:save \
                      owner=hwnd:9101 toasts=2"
            && e1 == "bad-toast toast:Bad"
            && e2 == "bad-toast-owner hwnd:9999"
            && e3 == "stale-toast toast:ghost"
            && seg.contains(
                "toasts=[toast:save@hwnd:9101,\
                 toast:dl@hwnd:9101]")
            && h13.toasts.is_empty(),
            format!("{a1} | {a2} | {seg}"));
    }
    {
        // Jump List truth (2026-12-24): svc86 mirror
        // exact -- add/update/remove, host jump|
        // queues kind 16 by key, stale/bad refuse.
        let mut h14 = Host::new();
        let a1 = h14.apply_guest(
            "jump-add|wordpad|recent|0|notes.rtf|\
             C:\\Users\\mikal\\notes.rtf").unwrap();
        let a2 = h14.apply_guest(
            "jump-add|wordpad|recent|0|notes v2.rtf|\
             C:\\n2.rtf").unwrap();
        let j1 = h14.apply_guest("jump|wordpad|recent|0")
            .unwrap();
        let e1 = h14.apply_guest("jump|wordpad|recent|9")
            .unwrap_err();
        let e2 = h14.apply_guest(
            "jump-add|wordpad|frequent|0|X|C:\\x")
            .unwrap_err();
        let seg = h14.taskbar();
        let r1 = h14.apply_guest(
            "jump-remove|wordpad|recent|0").unwrap();
        let a3 = h14.apply_guest(
            "jump-add|wordpad|custom|0|Pinned: Doc|\
             C:\\docs\\a.txt").unwrap();
        check("jump_list_truth",
            a1 == "jump-added wordpad recent 0 jumps=1"
            && a2 == "jump-updated wordpad recent 0 jumps=1"
            && j1 == "jump wordpad:recent:0 route=guest-jump pending=1"
            && e1 == "stale-jump wordpad recent 9"
            && e2 == "bad-jump wordpad frequent 0"
            && seg.contains("jumps=[wordpad:recent:0]")
            && seg.contains(
                "ids=[jump:wordpad:recent:0]")
            && r1 == "jump-removed wordpad recent 0 jumps=0"
            && a3 == "jump-added wordpad custom 0 jumps=1"
            && h14.pending.is_empty(),
            format!("{a1} | {j1} | {seg}"));
    }
    {
        // Task-order host verb (2026-12-25 weave):
        // vmci-seat mirror exact -- drag order queues
        // kind task-order latest-wins, bad/stale/non-top
        // refuse whole, win-remove purges it.
        let mut h15 = Host::new();
        h15.apply_guest(
            "win|hwnd:100|notepad|Untitled|1|7").unwrap();
        h15.apply_guest(
            "win|hwnd:200|explorer|Documents|0|8")
            .unwrap();
        h15.apply_guest(
            "win|hwnd:300|notepad|Find|0|9|hwnd:100|owned")
            .unwrap();
        let a1 = h15.apply_guest(
            "task-order|linux:-a1-|hwnd:200|hwnd:100")
            .unwrap();
        let a2 = h15.apply_guest(
            "task-order|hwnd:100|hwnd:200").unwrap();
        let seg = h15.taskbar();
        let e1 = h15.apply_guest(
            "task-order|linux:-a1-|linux:-b2-")
            .unwrap_err();
        let e2 = h15.apply_guest(
            "task-order|hwnd:100|hwnd:100").unwrap_err();
        let e3 = h15.apply_guest(
            "task-order|tray:start|hwnd:100")
            .unwrap_err();
        let e4 = h15.apply_guest("task-order|hwnd:999")
            .unwrap_err();
        let e5 = h15.apply_guest("task-order|hwnd:300")
            .unwrap_err();
        let kept = h15.pending.len() == 1
            && h15.pending[0].1 == "hwnd:100|hwnd:200";
        h15.apply_guest("win-remove|hwnd:200").unwrap();
        check("task_order_host_verb",
            a1 == "task-order linux:-a1-|hwnd:200|hwnd:100 \
                   route=guest-task-order \
                   task-order-pending=1"
            && a2.contains("task-order-pending=1")
            && seg.contains(
                "ids=[task-order:hwnd:100|hwnd:200]")
            && e1 == "bad-task-order"
            && e2 == "bad-task-order"
            && e3 == "bad-task-order"
            && e4 == "stale-window hwnd:999"
            && e5 == "not-task-window hwnd:300"
            && kept && h15.pending.is_empty(),
            format!("{a1} | {seg}"));
    }
    {
        // Click/tray record verbs (2026-12-25 weave):
        // vmci-seat mirror exact -- record-form
        // click|id queues focus, tray-click|tray:start
        // queues start, tray context/dbl/middle/click
        // queue distinct kinds, marker/stale/empty/
        // bad-shape refuse whole, pending untouched.
        let mut h16 = Host::new();
        h16.apply_guest(
            "win|hwnd:100|notepad|Untitled|0|7").unwrap();
        h16.apply_guest("tray-add|tray:start|Start")
            .unwrap();
        h16.apply_guest(
            "tray-add|tray:vol|Volume|hwnd:9301|\
             uid:7|cb:32769|ver:4").unwrap();
        h16.apply_guest(
            "tray-add|tray:identity|sid=S-1-5-21-1 \
             session=1").unwrap();
        let a1 = h16.apply_guest("click|hwnd:100")
            .unwrap();
        let a2 = h16.apply_guest("tray-click|tray:start")
            .unwrap();
        let a3 = h16.apply_guest("tray-context|tray:vol")
            .unwrap();
        let a4 = h16.apply_guest("tray-dblclick|tray:vol")
            .unwrap();
        let a5 = h16.apply_guest(
            "tray-middleclick|tray:vol").unwrap();
        let a6 = h16.apply_guest("tray-click|tray:vol")
            .unwrap();
        let e1 = h16.apply_guest("tray-context|tray:start")
            .unwrap_err();
        let e2 = h16.apply_guest("click|hwnd:999")
            .unwrap_err();
        let e3 = h16.apply_guest(
            "tray-click|tray:identity").unwrap_err();
        let e4 = h16.apply_guest("click|").unwrap_err();
        let e5 = h16.apply_guest("tray-click|")
            .unwrap_err();
        let e6 = h16.apply_guest("click|hwnd:100|extra")
            .unwrap_err();
        let kinds: Vec<&str> = h16.pending.iter()
            .map(|(k, _)| *k).collect();
        check("click_tray_record_verbs",
            a1.contains("route=guest-focus")
            && a1.contains("focus-pending=1")
            && a2 == "tray-click tray:start \
                      route=guest-tray pending=2"
            && a3.contains("owner=hwnd:9301")
            && a4.contains("tray-dblclick tray:vol")
            && a5.contains("tray-middleclick tray:vol")
            && a6.contains("pending=6")
            && e1 == "marker-tray tray:start"
            && e2 == "stale-window hwnd:999"
            && e3 == "marker-tray tray:identity"
            && e4 == "empty-id" && e5 == "empty-id"
            && e6 == "unknown-record click|hwnd:100|extra"
            && kinds == ["focus", "start",
                         "tray-context", "tray-dblclick",
                         "tray-middleclick", "tray"],
            format!("{a1} | {a2} | {kinds:?}"));
    }
    {
        // Seat envelope (2026-12-25 weave): vmci-seat
        // mirror exact -- enveloped guest win + host
        // click apply, replay/older-lsn refuse whole
        // no double intent, refused inner consumes no
        // lsn, newer epoch resets, stale epoch and
        // malformed/nested/snapshot refuse
        // bad-envelope, bare legacy still applies.
        let mut h17 = Host::new();
        let a1 = h17.apply_guest(
            "env|guest|1|1|win|hwnd:100|notepad|Doc|1|7")
            .unwrap();
        let a2 = h17.apply_guest(
            "env|host|1|1|click|hwnd:100").unwrap();
        let e1 = h17.apply_guest(
            "env|host|1|1|click|hwnd:100").unwrap_err();
        let e2 = h17.apply_guest(
            "env|guest|1|1|win-remove|hwnd:100")
            .unwrap_err();
        let e3 = h17.apply_guest(
            "env|host|1|2|click|hwnd:999").unwrap_err();
        let a3 = h17.apply_guest(
            "env|host|1|2|tray-add|tray:net|Network")
            .unwrap();
        let a4 = h17.apply_guest(
            "env|host|2|1|tray-update|tray:net|Network 2")
            .unwrap();
        let e4 = h17.apply_guest(
            "env|host|1|99|tray-update|tray:net|old")
            .unwrap_err();
        let bad: Vec<String> = ["env",
            "env|bogus|1|1|click|hwnd:100",
            "env|host|0|1|click|hwnd:100",
            "env|host|02|1|click|hwnd:100",
            "env|host|2|0|click|hwnd:100",
            "env|host|2|2|snapshot",
            "env|host|2|2|env|host|2|2|click|hwnd:100",
            "env|host|2|2|"]
            .iter().map(|r| h17.apply_guest(r)
                .unwrap_err()).collect();
        let a5 = h17.apply_guest(
            "env|host|2|10|tray-update|tray:net|Network 3")
            .unwrap();
        let a6 = h17.apply_guest(
            "tray-update|tray:net|Network bare").unwrap();
        check("seat_envelope_mirror",
            a1.contains("win-added hwnd:100")
            && a2.contains("minimize-pending=1")
            && e1 == "duplicate-lsn host epoch=1 lsn=1"
            && e2 == "duplicate-lsn guest epoch=1 lsn=1"
            && e3 == "stale-window hwnd:999"
            && a3 == "tray-added tray:net"
            && a4.contains("tray-updated tray:net")
            && e4 == "stale-epoch host epoch=1 current=2"
            && bad.iter().all(|b| b == "bad-envelope")
            && a5.contains("Network 3")
            && a6.contains("Network bare")
            && h17.wins.len() == 1
            && h17.pending.len() == 1
            && h17.env_host == (2, 10)
            && h17.env_guest == (1, 1),
            format!("{a1} | {a2} | {e1} | {e4}"));
    }
    {
        // Catalog app records (2026-12-25 weave):
        // vmci-seat mirror exact -- app| adds/updates
        // in place, taskbar apps=[..] paints guest
        // Start truth, grammar refusals whole in
        // vmci order, app-remove/stale exact, enveloped
        // app record applies, replay refuses.
        let mut h18 = Host::new();
        let sha = "a".repeat(64);
        let a1 = h18.apply_guest(&format!(
            "app|wordpad|WordPad|wordpad.ico|{sha}|\
             guest|guest|prof|save|1")).unwrap();
        let a2 = h18.apply_guest(
            "app|notepad|Notepad|-|-|guest|guest|\
             prof|save|0").unwrap();
        let a3 = h18.apply_guest(
            "app|wordpad|WordPad 2|-|-|guest|guest|\
             prof|save|1").unwrap();
        let seg = h18.taskbar();
        let errs: Vec<String> = [
            "app|wordpad|WordPad|-|-|guest|guest|prof|save",
            "app|wordpad|WordPad|-|-|guest|guest|prof|save|2",
            "app|Bad|WordPad|-|-|guest|guest|prof|save|1",
            "app|wordpad|WordPad|-|XYZ|guest|guest|prof|save|1",
            "app|wordpad|WordPad|-|-|host|guest|prof|save|1",
            "app|wordpad|WordPad|-|-|guest|host|prof|save|1",
            "app|wordpad||-|-|guest|guest|prof|save|1",
            "app|wordpad|WordPad| |-|guest|guest|prof|save|1",
            "app-remove|wordpad|extra",
            "app-remove|Bad",
            "app-remove|ghost",
        ].iter().map(|r| h18.apply_guest(r)
            .unwrap_err()).collect();
        let a4 = h18.apply_guest(
            "env|guest|1|1|app|paint|Paint|-|-|guest|\
             guest|prof|save|1").unwrap();
        let e_env = h18.apply_guest(
            "env|guest|1|1|app-remove|paint")
            .unwrap_err();
        let r1 = h18.apply_guest("app-remove|notepad")
            .unwrap();
        check("catalog_app_records",
            a1 == "app-added wordpad apps=1"
            && a2 == "app-added notepad apps=2"
            && a3 == "app-updated wordpad apps=2"
            && seg.contains("apps=[wordpad,notepad]")
            && h18.apps[0].1 == "WordPad 2"
            && h18.apps[0].6
            && errs == ["bad-app-record",
                        "bad-app-record",
                        "bad-id Bad",
                        "bad-icon-sha256",
                        "bad-sides",
                        "preferred-not-in-sides",
                        "bad-name",
                        "bad-icon-ref",
                        "unknown-record \
                         app-remove|wordpad|extra",
                        "bad-id Bad",
                        "stale-app ghost"]
            && a4 == "app-added paint apps=3"
            && e_env == "duplicate-lsn guest epoch=1 lsn=1"
            && r1 == "app-removed notepad apps=2"
            && h18.taskbar().contains(
                "apps=[wordpad,paint]")
            && {
                let mut h19 = Host::new();
                for i in 0..512 {
                    h19.apply_guest(&format!(
                        "app|app{i}|A|-|-|guest|guest|\
                         p|s|0")).unwrap();
                }
                h19.apply_guest(
                    "app|overflow|A|-|-|guest|guest|\
                     p|s|0").unwrap_err()
                    == "too-many-apps"
                && h19.apply_guest(
                    "app|app0|A2|-|-|guest|guest|p|s|1")
                    .unwrap()
                    == "app-updated app0 apps=512"
            },
            format!("{a1} | {a3} | {seg}"));
    }
    {
        // Assoc records (2026-12-25 weave): vmci-seat
        // mirror exact -- assoc| adds/updates in
        // place, taskbar assocs=[id:ext] paints guest
        // truth, grammar refusals whole in vmci
        // order, enabled stale-app, disabled may name
        // no app, assoc-remove/stale exact,
        // app-remove cascades, enveloped assoc
        // applies, replay refuses, cap 512.
        let mut h20 = Host::new();
        h20.apply_guest(
            "app|wordpad|WordPad|-|-|guest|guest|\
             prof|save|1").unwrap();
        let a1 = h20.apply_guest(
            "assoc|wordpad|rtf|10|1|text/rtf").unwrap();
        let a2 = h20.apply_guest(
            "assoc|ghost|xyz|0|0|application/x-xyz")
            .unwrap();
        let a3 = h20.apply_guest(
            "assoc|wordpad|rtf|-5|1|text/rtf").unwrap();
        let seg = h20.taskbar();
        let errs: Vec<String> = [
            "assoc|wordpad|rtf|10|1",
            "assoc|wordpad|RTF|10|1|text/rtf",
            "assoc|wordpad|rtf|010|1|text/rtf",
            "assoc|wordpad|rtf|-0|1|text/rtf",
            "assoc|wordpad|rtf|10|2|text/rtf",
            "assoc|wordpad|rtf|10|1|text",
            "assoc|Bad|rtf|10|1|text/rtf",
            "assoc|ghost|rtf|10|1|text/rtf",
            "assoc-remove|wordpad",
            "assoc-remove|Bad|rtf",
            "assoc-remove|wordpad|RTF",
            "assoc-remove|wordpad|doc",
        ].iter().map(|r| h20.apply_guest(r)
            .unwrap_err()).collect();
        let a4 = h20.apply_guest(
            "env|guest|1|1|assoc|wordpad|doc|3|1|\
             application/msword").unwrap();
        let e_env = h20.apply_guest(
            "env|guest|1|1|assoc-remove|wordpad|doc")
            .unwrap_err();
        let r1 = h20.apply_guest(
            "assoc-remove|ghost|xyz").unwrap();
        let r2 = h20.apply_guest(
            "app-remove|wordpad").unwrap();
        check("assoc_records",
            a1 == "assoc-added wordpad rtf assocs=1"
            && a2 == "assoc-added ghost xyz assocs=2"
            && a3 == "assoc-updated wordpad rtf assocs=2"
            && seg.contains(
                "assocs=[wordpad:rtf,ghost:xyz]")
            && h20.assocs.is_empty()
            && errs == ["bad-assoc-record",
                        "bad-assoc-record",
                        "bad-assoc-record",
                        "bad-assoc-record",
                        "bad-assoc-record",
                        "bad-assoc-record",
                        "bad-id Bad",
                        "stale-app ghost",
                        "unknown-record \
                         assoc-remove|wordpad",
                        "bad-id Bad",
                        "bad-assoc-record",
                        "stale-assoc wordpad doc"]
            && a4 == "assoc-added wordpad doc assocs=3"
            && e_env == "duplicate-lsn guest epoch=1 lsn=1"
            && r1 == "assoc-removed ghost xyz assocs=2"
            && r2 == "app-removed wordpad apps=0"
            && h20.taskbar().contains("assocs=[]")
            && {
                let mut h21 = Host::new();
                for i in 0..512 {
                    h21.apply_guest(&format!(
                        "assoc|ghost|e{i}|0|0|text/x"))
                        .unwrap();
                }
                h21.apply_guest(
                    "assoc|ghost|overflow|0|0|text/x")
                    .unwrap_err()
                    == "too-many-assocs"
                && h21.apply_guest(
                    "assoc|ghost|e0|1|0|text/x")
                    .unwrap()
                    == "assoc-updated ghost e0 assocs=512"
            },
            format!("{a1} | {a3} | {seg}"));
    }
    {
        // Guest focus flip (2026-12-25 weave): focus|id
        // mirror exact nested/vmci, target sole guest
        // focused, minimized+flashing clear, linux:
        // paint never guest focus truth, refusals
        // whole, enveloped flip applies, replay
        // refuses.
        let mut h22 = Host::new();
        h22.apply_guest(
            "win|hwnd:100|notepad|Untitled|1|7").unwrap();
        h22.apply_guest(
            "win|hwnd:200|explorer|Documents|0|8|-|top|0|-|0|1|max:0|flash:1")
            .unwrap();
        h22.add_linux("linux:dolphin", "dolphin",
            "Files").unwrap();
        let e_already = h22.apply_guest("focus|hwnd:100")
            .unwrap_err();
        let f1 = h22.apply_guest(
            "env|guest|1|1|focus|hwnd:200").unwrap();
        let e_replay = h22.apply_guest(
            "env|guest|1|1|focus|hwnd:100").unwrap_err();
        let errs: Vec<String> = [
            "focus|",
            "focus|hwnd:999",
            "focus|linux:dolphin",
            "focus|hwnd:200|extra",
        ].iter().map(|r| h22.apply_guest(r)
            .unwrap_err()).collect();
        let e_long = h22.apply_guest(
            &format!("focus|{}", "x".repeat(65)))
            .unwrap_err();
        check("focus_records",
            e_already == "already-focused hwnd:100"
            && f1 == "focus hwnd:200 focused=1"
            && !h22.wins["hwnd:100"].focused
            && h22.wins["hwnd:200"].focused
            && !h22.wins["hwnd:200"].minimized
            && !h22.wins["hwnd:200"].flashing
            && e_replay
                == "duplicate-lsn guest epoch=1 lsn=1"
            && errs == ["empty-id",
                        "stale-window hwnd:999",
                        "stale-window linux:dolphin",
                        "unknown-record \
                         focus|hwnd:200|extra"]
            && e_long == "field-too-long",
            format!("{f1} | {errs:?}"));
    }
    {
        // Guest maximized flip (2026-12-25 weave):
        // maximize|id / unmaximize|id mirror exact
        // nested/vmci, linux: paint never guest max
        // truth, refusals whole, enveloped flip
        // applies, replay refuses.
        let mut h23 = Host::new();
        h23.apply_guest(
            "win|hwnd:100|notepad|Untitled|1|7").unwrap();
        h23.apply_guest(
            "win|hwnd:200|explorer|Documents|0|8|-|top|0|-|0|1|max:0")
            .unwrap();
        h23.apply_guest(
            "win|hwnd:300|notepad|Save As|0|9|hwnd:100|owned")
            .unwrap();
        h23.add_linux("linux:dolphin", "dolphin",
            "Files").unwrap();
        let errs: Vec<String> = [
            "maximize|hwnd:200",
            "maximize|hwnd:300",
            "unmaximize|hwnd:300",
            "unmaximize|hwnd:100",
            "maximize|linux:dolphin",
            "maximize|",
            "maximize|hwnd:999",
            "maximize|hwnd:100|extra",
        ].iter().map(|r| h23.apply_guest(r)
            .unwrap_err()).collect();
        let m1 = h23.apply_guest(
            "env|guest|1|1|maximize|hwnd:100").unwrap();
        let e_again = h23.apply_guest("maximize|hwnd:100")
            .unwrap_err();
        let e_replay = h23.apply_guest(
            "env|guest|1|1|unmaximize|hwnd:100")
            .unwrap_err();
        let was_max = h23.wins["hwnd:100"].maximized;
        let u1 = h23.apply_guest("unmaximize|hwnd:100")
            .unwrap();
        let e_long = h23.apply_guest(
            &format!("unmaximize|{}", "x".repeat(65)))
            .unwrap_err();
        check("maximize_records",
            errs == ["already-minimized hwnd:200",
                     "not-task-window hwnd:300",
                     "not-task-window hwnd:300",
                     "not-restorable hwnd:100",
                     "stale-window linux:dolphin",
                     "empty-id",
                     "stale-window hwnd:999",
                     "unknown-record \
                      maximize|hwnd:100|extra"]
            && m1 == "maximize hwnd:100 max=1"
            && was_max
            && e_again == "already-maximized hwnd:100"
            && e_replay
                == "duplicate-lsn guest epoch=1 lsn=1"
            && u1 == "unmaximize hwnd:100 max=0"
            && !h23.wins["hwnd:100"].maximized
            && e_long == "field-too-long",
            format!("{m1} | {errs:?}"));
    }
    {
        // Guest fullscreen flip (2026-12-25 weave):
        // fullscreen|id / unfullscreen|id + win
        // |fs:0|1 mirror exact nested/vmci, linux:
        // paint never guest fs truth, malformed fs
        // bad-fullscreen, refusals whole, enveloped
        // flip applies, replay refuses.
        let mut h24 = Host::new();
        h24.apply_guest(
            "win|hwnd:100|notepad|Untitled|1|7").unwrap();
        h24.apply_guest(
            "win|hwnd:200|explorer|Documents|0|8|-|top|0|-|0|1|max:0")
            .unwrap();
        h24.apply_guest(
            "win|hwnd:300|notepad|Save As|0|9|hwnd:100|owned")
            .unwrap();
        h24.add_linux("linux:dolphin", "dolphin",
            "Files").unwrap();
        let errs: Vec<String> = [
            "fullscreen|hwnd:200",
            "fullscreen|hwnd:300",
            "unfullscreen|hwnd:300",
            "unfullscreen|hwnd:100",
            "fullscreen|linux:dolphin",
            "fullscreen|",
            "fullscreen|hwnd:999",
            "fullscreen|hwnd:100|extra",
            "win|hwnd:400|g|T|0|10|-|top|0|-|0|0|max:0|flash:0|fs:2",
            "win|hwnd:400|g|T|0|10|hwnd:100|owned|0|-|0|0|max:0|flash:0|fs:1",
        ].iter().map(|r| h24.apply_guest(r)
            .unwrap_err()).collect();
        let f1 = h24.apply_guest(
            "env|guest|1|1|fullscreen|hwnd:100").unwrap();
        let e_again = h24.apply_guest("fullscreen|hwnd:100")
            .unwrap_err();
        let e_replay = h24.apply_guest(
            "env|guest|1|1|unfullscreen|hwnd:100")
            .unwrap_err();
        let was_fs = h24.wins["hwnd:100"].fullscreen;
        let w1 = h24.apply_guest(
            "win|hwnd:400|game|Game|0|10|-|top|0|0,0,1920,1080|0|0|max:0|flash:0|fs:1")
            .unwrap();
        let stored_fs = h24.wins["hwnd:400"].fullscreen;
        let u1 = h24.apply_guest("unfullscreen|hwnd:100")
            .unwrap();
        let e_long = h24.apply_guest(
            &format!("unfullscreen|{}", "x".repeat(65)))
            .unwrap_err();
        check("fullscreen_records",
            errs == ["already-minimized hwnd:200",
                     "not-task-window hwnd:300",
                     "not-task-window hwnd:300",
                     "not-fullscreen hwnd:100",
                     "stale-window linux:dolphin",
                     "empty-id",
                     "stale-window hwnd:999",
                     "unknown-record \
                      fullscreen|hwnd:100|extra",
                     "bad-fullscreen",
                     "bad-fullscreen"]
            && f1 == "fullscreen hwnd:100 fs=1"
            && was_fs
            && e_again == "already-fullscreen hwnd:100"
            && e_replay
                == "duplicate-lsn guest epoch=1 lsn=1"
            && w1.contains("win-added hwnd:400")
            && w1.contains("fs=1")
            && stored_fs
            && u1 == "unfullscreen hwnd:100 fs=0"
            && !h24.wins["hwnd:100"].fullscreen
            && e_long == "field-too-long",
            format!("{f1} | {errs:?}"));
    }
    println!("shell-merge PASS={pass} FAIL={fail} wins={} tray={} refused={}",
        host.wins.len(), host.tray.len(), host.refused);
    if fail > 0 { std::process::exit(1); }
}
