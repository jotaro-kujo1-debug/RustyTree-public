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
             grab: bool, minimized: bool }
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
    icon: Option<String> }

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
fn tray_base_len(f: &[&str]) -> usize {
    if f[f.len() - 1].starts_with("icon:") { f.len() - 1 }
    else { f.len() }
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
    /// Pending host->guest intents FIFO, same shape/cap
    /// as svc86: ("focus", win id) / ("start","tray:start").
    pending: Vec<(&'static str, String)>,
    gen: u64,
    refused: u32,
}
impl Host {
    fn new() -> Self { Host { wins: BTreeMap::new(), tray: BTreeMap::new(),
        pending: Vec::new(), gen: 0, refused: 0 } }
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
    //   task-minimize|id task-close|id (host menu intents)
    // tray-add|id|tip[|owner][|hidden:0|1][|icon:<ref|->]
    // tray-update same, tray-remove|id win-remove|id
    // (old records visible/iconless)
    fn apply_guest(&mut self, rec: &str) -> Result<String, String> {
        let f: Vec<&str> = rec.split('|').collect();
        self.gen += 1;
        let g = self.gen;
        let win_fields = match f.as_slice() {
            ["win", id, group, title, focused, surface] =>
                Some((*id, *group, *title, *focused, *surface,
                      "-", "top", "0", "-", "0", "0")),
            ["win", id, group, title, focused, surface,
             owner, kind] =>
                Some((*id, *group, *title, *focused, *surface,
                      *owner, *kind, "0", "-", "0", "0")),
            ["win", id, group, title, focused, surface,
             owner, kind, modal, geom] =>
                Some((*id, *group, *title, *focused, *surface,
                      *owner, *kind, *modal, *geom, "0", "0")),
            ["win", id, group, title, focused, surface,
             owner, kind, modal, geom, grab, min] =>
                Some((*id, *group, *title, *focused, *surface,
                      *owner, *kind, *modal, *geom,
                      *grab, *min)),
            _ => None,
        };
        match f.as_slice() {
            ["win", ..] if win_fields.is_some() => {
                let (id, group, title, focused, surface,
                     owner, kind, modal, geom, grab, min) =
                    win_fields.unwrap();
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
                self.wins.insert(id.to_string(), Win { id: id.to_string(), group: group.to_string(),
                    title: title.to_string(), side: "guest", focused: focused == "1",
                    surface: Some(surf), gen: g,
                    owner: owner.to_string(), kind: kind_static,
                    modal: modal_flag, geom: geom_val,
                    grab: grab_flag, minimized: min_flag });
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
                if self.hidden(id) {
                    detail.push_str(" hidden=1");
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
                        self.pending.retain(|(k, i)|
                            !((*k == "focus" || *k == "dismiss"
                               || *k == "restore"
                               || *k == "minimize"
                               || *k == "close") && i == id));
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
            | ["tray-add", id, tip, _, _, _, _]
            | ["tray-add", id, tip, _, _, _, _, _]
            | ["tray-add", id, tip, _, _, _, _, _, _] => {
                let icon = match parse_tray_icon(&f, id) {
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
                self.tray.insert(id.to_string(), Tray { id: id.to_string(), tip: tip.to_string(), gen: g, owner, hidden, icon: icon.clone() });
                let mut d = format!("tray-added {id}");
                if let Some((h, u, c, v)) = owner {
                    d.push_str(&format!(
                        " owner=hwnd:{h} uid={u} cb={c} ver={v}"));
                }
                if hidden { d.push_str(" hidden=1"); }
                if let Some(icon) = &icon {
                    d.push_str(&format!(" icon={icon}"));
                }
                Ok(d)
            }
            ["tray-update", id, tip]
            | ["tray-update", id, tip, _]
            | ["tray-update", id, tip, _, _]
            | ["tray-update", id, tip, _, _, _, _]
            | ["tray-update", id, tip, _, _, _, _, _]
            | ["tray-update", id, tip, _, _, _, _, _, _] => {
                let icon = match parse_tray_icon(&f, id) {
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
                        let mut d = format!(
                            "tray-updated {id} tip={tip}");
                        if t.hidden { d.push_str(" hidden=1"); }
                        if let Some(icon) = &t.icon {
                            d.push_str(&format!(" icon={icon}"));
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
            ["task-minimize", id] | ["task-close", id] => {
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
                    if verb == "task-minimize" {
                        ("minimize", "guest-minimize")
                    } else {
                        ("close", "guest-close")
                    };
                let n = self.queue_intent(kind, id)?;
                Ok(format!("{verb} {id} route={route} \
                    {kind}-pending={n}"))
            }
            ["launch", id, side] => self.launch_guest(id, side),
            ["minimize", id] | ["restore", id] => {
                let verb = f[0];
                if !self.wins.contains_key(*id) {
                    self.refused += 1;
                    return Err(format!("stale-window {id}"));
                }
                let minimized = verb == "minimize";
                self.wins.get_mut(*id).unwrap().minimized =
                    minimized;
                Ok(format!("{verb} {id} min={} coupled={}",
                    minimized as u32,
                    self.coupled_count(id)))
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
            grab: false, minimized: false });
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
        format!("taskbar groups={} tray=[{}] wins={} \
                 guest_start={} identity={} profile={} \
                 focus-pending count={} ids=[{}]",
            g.join(" "), t.join(","), self.wins.len(),
            self.guest_start() as u32, ident,
            self.profile().unwrap_or("none"),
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
    println!("shell-merge PASS={pass} FAIL={fail} wins={} tray={} refused={}",
        host.wins.len(), host.tray.len(), host.refused);
    if fail > 0 { std::process::exit(1); }
}
