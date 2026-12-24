#!/usr/bin/env python3
"""Plasma widget shell core (membrane, established=false).

Relevance: end goal Mikal 2026-12-23 ~20:17 PST -- no KDE task
manager; existing bar becomes widgets; Start button paged into a
KDE/Plasma widget. Thin plasmoids page seat state in: merged
svc86/weston-nest records from a state file, click emits routing
record to owning side. No PC/VM run; guest run only exact yes.
State file shape (one record per line, svc86 grammar):
  win|<linux:id|hwnd:id>|<group>|<title>|<focused 0/1>|<surface>
      [|<owner>|<owned|popup>[|<modal 0/1>|<geom>
      [|<grab 0/1>|<min 0/1>[|<icon-ref|->]]]]]
      (icon-ref: seat/task icon truth 2026-12-24, '-'
      or absent = catalog app icon by group, else '-')
      (non-top: no taskbar button; modal=1 only owned,
      geom '-' or x,y,w,h seat truth 2026-12-24;
      grab=1 only popup, min=1 minimized, owned/popup
      hidden under minimized owner 2026-12-24)
  app|<id>|<name>|<icon-ref>|...  (svc88 catalog record,
      catalog.parse_line shape; Start menu paints start=1
      entries with this icon-ref + running/pressed truth
      from win groups, click emits sink 'launch <id>
      [side=host|guest]' for svc89 launch split)
  tray-add|<id>|<title>[|hidden:0|1][|icon:<ref|->]
      tray-remove|<id>
      (hidden/overflow + icon-ref guest truth 2026-12-24:
      absent hidden = visible old record, absent icon =
      keep/'-', icon ref format exact win field-13,
      malformed/marker icon refuses whole bad-tray-icon;
      tray_buttons main row excludes hidden, tray_overflow
      is the ^ popup list, both paint icon, click routes)
  guest|awake|asleep      established=false
"""
import os, re, sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'app-catalog'))
import catalog as _catalog
MAX_WINS=128

_GEOM=re.compile(r'^(-?(?:0|[1-9][0-9]*)),(-?(?:0|[1-9][0-9]*)),([1-9][0-9]*),([1-9][0-9]*)$')
def parse_geom(s):
    """svc86 geom field: '-' -> None, x,y,w,h -> tuple,
    anything else False (bad-geometry, refuse whole)."""
    if s=='-': return None
    m=_GEOM.match(s)
    if not m: return False
    x,y,w,h=(int(v) for v in m.groups())
    if not (-100000<=x<=100000 and -100000<=y<=100000
            and 1<=w<=16384 and 1<=h<=16384):
        return False
    return (x,y,w,h)

def modal_target(state,record_id):
    """Modal descendant id, record_id itself when no modal
    child, None on owner cycle (refuse whole)."""
    cur,seen=record_id,{record_id}
    while True:
        child=[w['id'] for w in state['windows']
               if w.get('modal') and w.get('owner')==cur]
        if not child: return cur
        cur=sorted(child)[0]
        if cur in seen: return None
        seen.add(cur)

def hidden(state,record_id):
    """Owned/popup under a minimized owner ancestor
    (derived, cycle-safe; svc86 hidden=1 mirror)."""
    by={w['id']:w for w in state['windows']}
    cur,seen=record_id,{record_id}
    while True:
        w=by.get(cur)
        if not w or w.get('kind','top')=='top': return False
        owner=w.get('owner')
        if owner in seen: return False
        o=by.get(owner)
        if not o: return False
        if o.get('minimized'): return True
        seen.add(owner); cur=owner

def restore_chain(state,target):
    """Minimized chain target-up, topmost first."""
    by={w['id']:w for w in state['windows']}
    out,cur,seen=[],target,set()
    while cur not in seen:
        seen.add(cur)
        w=by.get(cur)
        if not w: break
        if w.get('minimized'): out.append(cur)
        if w.get('kind','top')=='top': break
        cur=w.get('owner')
    return list(reversed(out))

def parse_state(text):
    wins,tray,apps,guest_awake,established=[],{},[],False,False
    tray_hidden={}
    tray_icon={}
    seen=set()
    for line in text.splitlines():
        line=line.strip()
        if not line: continue
        if line=='established=false': continue
        if line=='established=true': established=True; continue
        p=line.split('|')
        if p[0]=='win':
            if len(p) not in (6,8,10,12,13) or p[4] not in ('0','1'): raise ValueError('bad-win '+line)
            owner,kind=('-','top') if len(p)==6 else (p[6],p[7])
            if kind not in ('top','owned','popup') or \
               (kind=='top') != (owner=='-') or owner==p[1] or \
               not owner or len(owner)>64:
                raise ValueError('bad-win-owner '+line)
            modal,geom,grab,minimized,icon=False,None,False,False,None
            if len(p)>=10:
                if p[8] not in ('0','1') or \
                   (p[8]=='1' and kind!='owned'):
                    raise ValueError('bad-win-modal '+line)
                modal=p[8]=='1'
                geom=parse_geom(p[9])
                if geom is False:
                    raise ValueError('bad-win-geometry '+line)
            if len(p)>=12:
                if p[10] not in ('0','1') or \
                   (p[10]=='1' and kind!='popup'):
                    raise ValueError('bad-win-grab '+line)
                if p[11] not in ('0','1'):
                    raise ValueError('bad-win-minimized '+line)
                grab=p[10]=='1'; minimized=p[11]=='1'
            if len(p)==13:
                if p[12]!='-' and (not p[12] or len(p[12])>256
                        or p[12]!=p[12].strip()
                        or any(ord(c)<32 for c in p[12])):
                    raise ValueError('bad-win-icon '+line)
                icon=None if p[12]=='-' else p[12]
            if p[1] in seen: raise ValueError('duplicate-window '+p[1])
            if not (p[1].startswith('linux:') or p[1].startswith('hwnd:')):
                raise ValueError('unknown-window-side '+p[1])
            seen.add(p[1])
            wins.append({'id':p[1],'group':p[2],'title':p[3],
                         'focused':p[4]=='1','surface':p[5],
                         'owner':owner,'kind':kind,
                         'modal':modal,'geom':geom,
                         'grab':grab,'minimized':minimized,'icon_ref':icon,
                         'side':'linux' if p[1].startswith('linux:') else 'guest'})
        elif p[0]=='app':
            a=_catalog.parse_line(line)
            if a['id'] in {x['id'] for x in apps}:
                raise ValueError('duplicate-app '+a['id'])
            apps.append(a)
        elif p[0]=='tray-add':
            if len(p) not in (3,4,5): raise ValueError('bad-tray '+line)
            # Trailing icon:<ref|-> exact svc86/win
            # field-13; misplaced/marker/bad refuses.
            icon=None
            if p[-1].startswith('icon:'):
                if len(p)-1 not in (3,4) or p[1] in (
                        'tray:start','tray:identity',
                        'tray:profile'):
                    raise ValueError('bad-tray-icon '+line)
                r=p[-1][5:]
                if r!='-' and (not r or len(r)>256
                        or r!=r.strip()
                        or any(ord(c)<32 for c in r)):
                    raise ValueError('bad-tray-icon '+line)
                icon='-' if r=='-' else r
                p=p[:-1]
            elif any(x.startswith('icon:') for x in p[3:]):
                raise ValueError('bad-tray-icon '+line)
            if len(p)==4 and p[3] not in ('hidden:0','hidden:1'):
                raise ValueError('bad-tray-hidden '+line)
            tray[p[1]]=p[2]
            # Absent field on re-add keeps prior hidden/
            # icon truth (svc86 tray-update mirror); a
            # first old 3-field record visible/iconless.
            if len(p)==4: tray_hidden[p[1]]=(p[3]=='hidden:1')
            elif p[1] not in tray_hidden: tray_hidden[p[1]]=False
            if icon is not None: tray_icon[p[1]]=icon
            elif p[1] not in tray_icon: tray_icon[p[1]]='-'
        elif p[0]=='tray-remove':
            tray.pop(p[1] if len(p)>1 else '',None)
            tray_hidden.pop(p[1] if len(p)>1 else '',None)
            tray_icon.pop(p[1] if len(p)>1 else '',None)
        elif p[0]=='guest':
            guest_awake=(len(p)>1 and p[1]=='awake')
        else:
            raise ValueError('unknown-record '+line)
    if len(wins)>MAX_WINS: raise ValueError('too-many-windows')
    if sum(w['focused'] for w in wins)>1: raise ValueError('two-focused')
    return {'windows':wins,'apps':apps,
            'tray':[{'id':k,'title':v,
                     'hidden':tray_hidden.get(k,False),
                     'icon':tray_icon.get(k,'-')}
                    for k,v in tray.items()],
            'guest_awake':guest_awake,'established':established}

def paint_icon(state,ref):
    """Paintable icon name for a seat icon-ref (2026-12-24
    weave): win-<group> is guest identity truth, not a
    freedesktop icon name -- Kirigami painting it raw shows
    missing-icon. Resolve win-<group> through the svc88
    catalog app with id=<group> when its icon-ref is itself
    paintable (not win-* identity, not '-'); no catalog app
    or identity-only catalog icon -> '-' (QML paints its
    'window' fallback, never a fake app icon). Non-win refs
    are already paintable names/paths, pass exact. Raw ref
    stays in models as icon_ref; pixels remain later seam."""
    if not ref or ref=='-': return '-'
    if ref.startswith('win-'):
        group=ref[4:]
        for a in state.get('apps',[]):
            if a['id']==group:
                ci=a.get('icon_ref') or '-'
                return ci if ci!='-' and not ci.startswith('win-') else '-'
        return '-'
    return ref

def task_buttons(state):
    """Task widget model: merged buttons, pressed = focused.
    Owned/popup windows get no button (they paint under
    their owner); a focused dialog/menu presses its
    owner's button, Windows taskbar shape."""
    focused_owner={w['owner'] for w in state['windows']
                   if w['focused'] and w.get('kind','top')!='top'
                   and not hidden(state,w['id'])}
    icons={a['id']:a['icon_ref'] for a in state.get('apps',[])}
    return [{'id':w['id'],'label':w['title'],'group':w['group'],
             'icon_ref':w.get('icon_ref') or icons.get(w['group'],'-'),
             'icon':paint_icon(state,w.get('icon_ref')
                                or icons.get(w['group'],'-')),
             'pressed':(w['focused'] or w['id'] in focused_owner)
                       and not w.get('minimized'),
             'side':w['side']} for w in state['windows']
            if w.get('kind','top')=='top']

def start_menu(state):
    """Start-menu model: catalog menu_entries (start apps,
    name order, same icon-ref the task buttons fall back to)
    plus running/pressed truth from the same seat windows:
    running = a top window whose group is the app id,
    pressed = that group's task button is pressed (focused,
    not minimized). One icon/pressed truth, both faces."""
    pressed={b['group'] for b in task_buttons(state) if b['pressed']}
    running={w['group'] for w in state['windows']
             if w.get('kind','top')=='top'}
    return [dict(e,icon=paint_icon(state,e['icon_ref']),
                 running=e['id'] in running,
                 pressed=e['id'] in pressed)
            for e in _catalog.menu_entries(state.get('apps',[]))]

MENU_MARKERS=('tray:start','tray:identity','tray:profile')
def menu_click_route(state,app_id,side=None):
    """Start-menu click record in the shape shell_bridge.sink
    already consumes ('launch <id> [side=host|guest]', svc89
    launch split decides there; widget claim never trusted).
    Unknown or non-Start app and unavailable explicit side
    refuse here, fail closed, catalog refusal names.
    Identity/profile/Start markers are session truth, not
    apps: marker-app refusal whole, never a launch."""
    if app_id in MENU_MARKERS:
        return f"refused marker-app {app_id}"
    entry={e['id']:e for e in start_menu(state)}.get(
        (app_id or '').lower())
    if entry is None: return f"refused stale-app {app_id}"
    if side is None: return f"launch {entry['id']}"
    if side not in entry['sides']:
        return f"refused side-unavailable {entry['id']} {side}"
    return f"launch {entry['id']} side={side}"

MENU_ACTIONS=('host','guest')
def start_menu_context(state,app_id):
    """Start-item right-click menu model (2026-12-24,
    approved ring plan right-click choose side): plain
    'Open here' / 'Open in guest' only -- no silent
    flip to the other side, no invented entries.
    Enabled is catalog truth: host needs the host side,
    guest needs the guest side AND guest awake (asleep
    guest paints disabled, power-on stays the Start
    header, never a faked launch). Marker/stale refuse
    string, same shape as task_menu."""
    if app_id in MENU_MARKERS:
        return f"refused marker-app {app_id}"
    entry={e['id']:e for e in start_menu(state)}.get(
        (app_id or '').lower())
    if entry is None: return f"refused stale-app {app_id}"
    return [
        {'action':'host','label':'Open here',
         'enabled':'host' in entry['sides']},
        {'action':'guest','label':'Open in guest',
         'enabled':'guest' in entry['sides']
                   and bool(state['guest_awake'])}]

def menu_context_route(state,app_id,action):
    """Right-click menu click record: explicit side
    always carried ('launch <id> side=host|guest') so
    the sink/seat see the choice, never auto. Bad
    action refuses bad-launch-side; marker/stale/
    unavailable side refuse exact as menu_click_route;
    guest chosen while asleep refuses guest-asleep
    (menu paints it disabled, a claimed record is
    never trusted)."""
    if action not in MENU_ACTIONS:
        return f"refused bad-launch-side {action}"
    route=menu_click_route(state,app_id,action)
    if route.startswith('refused'): return route
    if action=='guest' and not state['guest_awake']:
        entry={e['id']:e for e in start_menu(state)}.get(
            (app_id or '').lower())
        return (f"refused guest-asleep {entry['id']} "
                f"power-on-available")
    return route

def click_route(state,record_id):
    """Mirror weston_nest.click_route exactly. Modal owner
    cannot take focus: route redirects to the modal
    (2026-12-24), cycle refuses whole. Task-button toggle
    (2026-12-24 classic Windows taskbar): clicking the
    already-focused top window's button minimizes it --
    guest rides the existing task-minimize intent (seat
    kind 5, guest re-originates min truth, pressed clears
    from that truth, never faked here), linux rides the
    KWin minimize script. Minimized focused truth is not
    pressed, so it restores/raises as before; a modal
    child still takes the click (no toggle under modal);
    owned/popup have no button, direct click focuses."""
    by={w['id']:w for w in state['windows']}
    w=by.get(record_id)
    if not w: return f"refused stale-window {record_id}"
    if record_id.startswith('linux:'):
        if w['focused'] and w.get('kind','top')=='top':
            return (f"task minimize {record_id} "
                    f"route=kwin-minimize toggle=1")
        return f"click {record_id} route=kwin-raise"
    target=modal_target(state,record_id)
    if target is None: return "refused modal-cycle"
    if (target==record_id and w['focused']
            and w.get('kind','top')=='top'
            and not w.get('minimized')):
        return (f"task minimize {record_id} "
                f"route=guest-minimize toggle=1")
    restore=restore_chain(state,target)
    suffix=f" restore=[{','.join(restore)}]" if restore else ""
    if target!=record_id:
        return f"click {record_id} route=guest-focus-modal modal={target}{suffix}"
    return f"click {record_id} route=guest-focus{suffix}"

TASK_ACTIONS=('restore','minimize','close')
def task_menu(state,record_id):
    """Classic task-button right-click menu model
    (2026-12-24, Mikal confirmed classic right-click):
    Restore/Minimize/Close only -- no Move/Size/Maximize
    entries, seat carries no max truth to paint them
    from. Guest minimized truth decides Restore vs
    Minimize enabled; a modal child disables Close
    (dialog blocks owner close, Windows semantics).
    Linux records carry no minimized field (6-field
    kwin record), so Restore/Minimize both stay enabled
    host-side and the KWin script is idempotent -- no
    invented truth. Owned/popup have no task button, so
    no menu: refusal string, same shape as routes."""
    by={w['id']:w for w in state['windows']}
    w=by.get(record_id)
    if not w: return f"refused stale-window {record_id}"
    if w.get('kind','top')!='top':
        return f"refused not-task-window {record_id}"
    target=modal_target(state,record_id)
    if target is None: return "refused modal-cycle"
    linux=w['side']=='linux'
    return [
        {'action':'restore','label':'Restore',
         'enabled':linux or bool(w.get('minimized'))},
        {'action':'minimize','label':'Minimize',
         'enabled':linux or not w.get('minimized')},
        {'action':'close','label':'Close',
         'enabled':target==record_id}]

def task_menu_route(state,record_id,action):
    """Task-menu click record, sink-consumed shape
    'task <action> <id> route=...'. Fail closed exact:
    bad action, stale, owned/popup target, guest
    Restore when not minimized / Minimize when already
    minimized, Close under a modal child (modal-open,
    dialog must close first), modal cycle. Guest
    Restore rides the click coupling (restore chain +
    focus to modal target, svc86 click verb in sink);
    guest Minimize/Close are host-originated intents
    (svc86 task-minimize/task-close in sink) -- never
    the guest-truth minimize|/restore| verbs, host
    never fakes guest window state. Linux routes
    kwin-side scripts, never to the guest."""
    if action not in TASK_ACTIONS:
        return f"refused bad-task-action {action}"
    by={w['id']:w for w in state['windows']}
    w=by.get(record_id)
    if not w: return f"refused stale-window {record_id}"
    if w.get('kind','top')!='top':
        return f"refused not-task-window {record_id}"
    if w['side']=='linux':
        return f"task {action} {record_id} route=kwin-{action}"
    target=modal_target(state,record_id)
    if target is None: return "refused modal-cycle"
    modal=f" modal={target}" if target!=record_id else ""
    if action=='restore':
        if not w.get('minimized'):
            return f"refused not-minimized {record_id}"
        restore=restore_chain(state,target)
        suffix=(f" restore=[{','.join(restore)}]"
                if restore else "")
        return (f"task restore {record_id} "
                f"route=guest-restore{modal}{suffix}")
    if action=='minimize':
        if w.get('minimized'):
            return f"refused already-minimized {record_id}"
        return (f"task minimize {record_id} "
                f"route=guest-minimize{modal}")
    if target!=record_id:
        return f"refused modal-open modal={target}"
    return f"task close {record_id} route=guest-close"

def dismiss_route(state,record_id):
    """Host outside-click on grabbed popup routes
    dismiss intent to guest (svc86 dismiss mirror);
    grab truth stays guest-side, never cleared here."""
    by={w['id']:w for w in state['windows']}
    w=by.get(record_id)
    if not w: return f"refused stale-window {record_id}"
    if w.get('kind')!='popup': return "refused bad-dismiss"
    if not w.get('grab'): return "refused not-grabbed"
    return f"dismiss {record_id} route=guest-dismiss grab=1"

def start_route(state):
    """Mirror weston_nest.start_route: bar/widget owns both calls."""
    if state['guest_awake']:
        return 'start route=host-menu+guest-intent tray-click|tray:start'
    return 'start route=host-menu guest-asleep power-on-available'

def start_button(state,expanded=False):
    """Start-button model: pressed = menu expanded, same
    pressed paint as task buttons (oliveDark/white in QML);
    guest_awake is seat truth, route is start_route(state)
    so the button, menu header, and sink agree. Expanded
    is widget-local menu truth, never seat-claimed."""
    return {'label':'start','pressed':bool(expanded),
            'guest_awake':bool(state['guest_awake']),
            'route':start_route(state)}

def tray_context(state,tray_id):
    # Right-click (2026-12-24): classic tray context --
    # guest app owns its menu, host only forwards the
    # intent (svc86 tray-context, guest kind 8 posts
    # WM_RBUTTONUP / VERSION_4 WM_CONTEXTMENU to the
    # originated owner). Markers incl. tray:start are
    # not guest icons: Start right-click is the host
    # taskbar menu, never a guest tray callback.
    if tray_id in ('tray:identity','tray:profile',
                   'tray:start'):
        return f"refused marker-tray {tray_id}"
    if tray_id not in {t['id'] for t in state['tray']}:
        return f"refused stale-tray {tray_id}"
    return f"tray-context|{tray_id} route=guest-tray"

def tray_overflow_context(state,tray_id):
    """Right-click from overflow popup: same
    tray-context record, visible/stale/marker refuse
    exact as tray_overflow_click."""
    if tray_id in ('tray:identity','tray:profile'):
        return f"refused marker-tray {tray_id}"
    t={x['id']:x for x in state['tray']}.get(tray_id)
    if t is None or tray_id in TRAY_MARKERS:
        return f"refused stale-tray {tray_id}"
    if not t.get('hidden'):
        return f"refused not-hidden-tray {tray_id}"
    return f"tray-context|{tray_id} route=guest-tray"

def tray_dblclick(state,tray_id):
    # Double-click (2026-12-24): classic tray default
    # action -- guest app owns it, host forwards intent
    # (svc86 tray-dblclick, guest kind 9 posts
    # WM_LBUTTONDBLCLK to originated owner, Microsoft
    # NOTIFYICONDATA mouse-message lParam). Markers
    # incl. tray:start refuse: Start double-click is
    # host menu truth, never a guest tray callback.
    if tray_id in ('tray:identity','tray:profile',
                   'tray:start'):
        return f"refused marker-tray {tray_id}"
    if tray_id not in {t['id'] for t in state['tray']}:
        return f"refused stale-tray {tray_id}"
    return f"tray-dblclick|{tray_id} route=guest-tray"

def tray_overflow_dblclick(state,tray_id):
    """Double-click from overflow popup: same
    tray-dblclick record, visible/stale/marker refuse
    exact as tray_overflow_context."""
    if tray_id in ('tray:identity','tray:profile'):
        return f"refused marker-tray {tray_id}"
    t={x['id']:x for x in state['tray']}.get(tray_id)
    if t is None or tray_id in TRAY_MARKERS:
        return f"refused stale-tray {tray_id}"
    if not t.get('hidden'):
        return f"refused not-hidden-tray {tray_id}"
    return f"tray-dblclick|{tray_id} route=guest-tray"

def tray_middleclick(state,tray_id):
    # Middle-click (2026-12-24): guest app owns it,
    # host forwards intent (svc86 tray-middleclick,
    # guest kind 10 posts WM_MBUTTONUP to originated
    # owner, Microsoft NOTIFYICONDATA mouse-message
    # lParam). Markers incl. tray:start refuse: Start
    # middle-click is host menu truth, never a guest
    # tray callback.
    if tray_id in ('tray:identity','tray:profile',
                   'tray:start'):
        return f"refused marker-tray {tray_id}"
    if tray_id not in {t['id'] for t in state['tray']}:
        return f"refused stale-tray {tray_id}"
    return f"tray-middleclick|{tray_id} route=guest-tray"

def tray_overflow_middleclick(state,tray_id):
    """Middle-click from overflow popup: same
    tray-middleclick record, visible/stale/marker
    refuse exact as tray_overflow_context."""
    if tray_id in ('tray:identity','tray:profile'):
        return f"refused marker-tray {tray_id}"
    t={x['id']:x for x in state['tray']}.get(tray_id)
    if t is None or tray_id in TRAY_MARKERS:
        return f"refused stale-tray {tray_id}"
    if not t.get('hidden'):
        return f"refused not-hidden-tray {tray_id}"
    return f"tray-middleclick|{tray_id} route=guest-tray"

def tray_click(state,tray_id):
    # Identity/profile markers are session truth, not
    # icons: click refuses whole, never forwards (seat
    # mirrors marker-tray; guest kind 7 tray intent).
    if tray_id in ('tray:identity','tray:profile'):
        return f"refused marker-tray {tray_id}"
    if tray_id not in {t['id'] for t in state['tray']}:
        return f"refused stale-tray {tray_id}"
    return f"tray-click|{tray_id} route=guest-focus"

# Session markers ride tray records (shell_bridge.session_
# markers) but are identity truth, not paintable tray icons:
# tray:identity/profile must never paint SID/profile into
# the bar, tray:start paints as the Start button instead.
TRAY_MARKERS={'tray:identity','tray:profile','tray:start'}
def tray_buttons(state):
    """Tray widget paint model: seat tray order (tray-add
    update keeps first position, tray-remove drops, both
    parse_state dict semantics), markers excluded, and
    hidden/overflow icons excluded from the main row
    (guest hidden truth, 2026-12-24; they stay in state
    and tray_click still routes them). No pressed/focus
    field exists on tray records, so none is invented."""
    return [{'id':t['id'],'title':t['title'],
             'icon_ref':t.get('icon','-'),
             'icon':paint_icon(state,t.get('icon','-'))}
            for t in state['tray']
            if t['id'] not in TRAY_MARKERS
            and not t.get('hidden')]

def tray_overflow(state):
    """Overflow (^) popup paint model (2026-12-24): the
    hidden icons tray_buttons excludes, seat tray order,
    markers excluded even if a marker record carries
    hidden:1. Same {id,title,icon} shape as main row;
    empty list = no ^ button paints."""
    return [{'id':t['id'],'title':t['title'],
             'icon_ref':t.get('icon','-'),
             'icon':paint_icon(state,t.get('icon','-'))}
            for t in state['tray']
            if t['id'] not in TRAY_MARKERS
            and t.get('hidden')]

def tray_overflow_click(state,tray_id):
    """Click from the overflow popup: same tray-click
    record tray_click emits (sink -> svc86 tray-click ->
    guest kind-7 intent), fail closed exact -- marker
    and stale refuse as tray_click, a visible icon is
    not in the popup so it refuses not-hidden instead
    of routing through the wrong face."""
    if tray_id in ('tray:identity','tray:profile'):
        return f"refused marker-tray {tray_id}"
    t={x['id']:x for x in state['tray']}.get(tray_id)
    if t is None or tray_id in TRAY_MARKERS:
        return f"refused stale-tray {tray_id}"
    if not t.get('hidden'):
        return f"refused not-hidden-tray {tray_id}"
    return f"tray-click|{tray_id} route=guest-focus"

def tray_hidden_count(state):
    """Hidden/overflow icons in state, markers excluded:
    exactly len(tray_overflow(state)), one truth."""
    return len(tray_overflow(state))

if __name__=='__main__':
    args=sys.argv[1:]
    state=parse_state(open(args[args.index('--state')+1]).read())
    if '--click' in args: print(click_route(state,args[args.index('--click')+1]))
    elif '--start-button' in args:
        b=start_button(state,'expanded' in args)
        print(f"start-button|{b['label']}|{1 if b['pressed'] else 0}|"
              f"{'awake' if b['guest_awake'] else 'asleep'}|{b['route']}")
    elif '--start' in args: print(start_route(state))
    elif '--buttons' in args:
        for b in task_buttons(state):
            print(f"button|{b['id']}|{b['label']}|{1 if b['pressed'] else 0}|{b['side']}|{b['icon']}")
    elif '--menu' in args:
        for e in start_menu(state):
            print(f"menu|{e['id']}|{e['label']}|{e['icon']}|"
                  f"{'+'.join(e['sides'])}|{e['preferred']}|"
                  f"{1 if e['running'] else 0}|{1 if e['pressed'] else 0}")
    elif '--tray' in args:
        for t in tray_buttons(state):
            print(f"tray|{t['id']}|{t['title']}|{t['icon']}")
    elif '--tray-overflow' in args:
        for t in tray_overflow(state):
            print(f"tray-overflow|{t['id']}|{t['title']}|{t['icon']}")
    elif '--tray-dblclick' in args:
        print(tray_dblclick(
            state,args[args.index('--tray-dblclick')+1]))
    elif '--tray-overflow-dblclick' in args:
        print(tray_overflow_dblclick(
            state,
            args[args.index('--tray-overflow-dblclick')+1]))
    elif '--tray-middleclick' in args:
        print(tray_middleclick(
            state,args[args.index('--tray-middleclick')+1]))
    elif '--tray-overflow-middleclick' in args:
        print(tray_overflow_middleclick(
            state,
            args[args.index('--tray-overflow-middleclick')+1]))
    elif '--tray-context' in args:
        print(tray_context(
            state,args[args.index('--tray-context')+1]))
    elif '--tray-overflow-context' in args:
        print(tray_overflow_context(
            state,args[args.index('--tray-overflow-context')+1]))
    elif '--tray-overflow-click' in args:
        print(tray_overflow_click(
            state,args[args.index('--tray-overflow-click')+1]))
    elif '--task-menu' in args:
        m=task_menu(state,args[args.index('--task-menu')+1])
        if isinstance(m,str): print(m)
        else:
            for e in m:
                print(f"task-menu|{e['action']}|{e['label']}|"
                      f"{1 if e['enabled'] else 0}")
    elif '--task' in args:
        i=args.index('--task')
        print(task_menu_route(state,args[i+1],args[i+2]))
    elif '--menu-context' in args:
        i=args.index('--menu-context')
        if len(args)>i+2:
            print(menu_context_route(state,args[i+1],
                                     args[i+2]))
        else:
            m=start_menu_context(state,args[i+1])
            if isinstance(m,str): print(m)
            else:
                for e in m:
                    print(f"menu-context|{e['action']}|"
                          f"{e['label']}|"
                          f"{1 if e['enabled'] else 0}")
    elif '--launch' in args:
        i=args.index('--launch')
        print(menu_click_route(state,args[i+1],
              args[i+2] if len(args)>i+2 else None))
    print('established=false',file=sys.stderr)
