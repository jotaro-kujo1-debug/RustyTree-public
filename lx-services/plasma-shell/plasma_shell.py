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
      [|<grab 0/1>|<min 0/1>[|<icon-ref|->[|max:0|1
      [|flash:0|1[|fs:0|1]]]]]]][|tooltip:<text|->]
      (fs:1 = guest fullscreen truth 2026-12-25,
      top only never minimized, bad-win-fullscreen
      otherwise, task button carries fullscreen)
      (icon-ref: seat/task icon truth 2026-12-24, '-'
      or absent = catalog app icon by group, else '-';
      flash:1 = guest attention/flashing truth
      2026-12-24, top+unfocused only, bad-win-flashing
      otherwise, task button paints attention;
      tooltip = task-button hover truth 2026-12-24,
      real full title top only, tooltip:- explicit
      none, absent old-record none, malformed/
      misplaced/non-top bad-win-tooltip whole, QML
      ToolTip paints it, never exe/group label)
      (non-top: no taskbar button; modal=1 only owned,
      geom '-' or x,y,w,h seat truth 2026-12-24;
      grab=1 only popup, min=1 minimized, owned/popup
      hidden under minimized owner 2026-12-24)
  app|<id>|<name>|<icon-ref>|...  (svc88 catalog record,
      catalog.parse_line shape; Start menu paints start=1
      entries with this icon-ref + running/pressed truth
      from win groups, click emits sink 'launch <id>
      [side=host|guest]' for svc89 launch split; Start
      search 2026-12-24 filters that same start=1 list
      widget-locally -- start_search ranking exact/prefix/
      word-prefix/substring, every token must match label
      or id, non-Start never surfaces, bad query refuses
      bad-search-query, Enter = start_search_route
      selected match launch record (Up/Down wrap via
      start_search_nav, index 0 = top match), empty/no
      match refuses no-search-match, query and
      selection never cross the seat)
  tray-add|<id>|<title>[|hidden:0|1][|icon:<ref|->]
      [|px:<-|16:<2048 lower hex>>][|tooltip:<text|->]
      tray-remove|<id>
      (hidden/overflow + icon-ref + px + tooltip guest
      truth 2026-12-24: absent hidden = visible old
      record, absent icon/px/tooltip = keep/'-', icon
      ref format exact win field-13, px = real guest
      16x16 BGRA tray pixels (seat ring shared truth;
      catalog win-<exe> art wrong when real icon
      differs), tooltip = real szTip hover text 1..128
      no lead/trail space/control, malformed/marker
      icon/px/tooltip refuses whole bad-tray-icon/
      bad-tray-px/bad-tray-tooltip; tray_buttons main
      row excludes hidden, tray_overflow is the ^ popup
      list, both paint px PNG data URI when present
      else catalog icon-ref + hover tooltip, click
      routes; markers/stale tooltip refuses exact)
  pin-add|<app-id>|<order> / pin-update|<app-id>|<order>
      / pin-remove|<app-id>
  toast-add|toast:<id>|<linux:id|hwnd:id>|<title>
      toast-remove|toast:<id>
      (toast click-through 2026-12-24: notification
      truth rides the seat like tray truth, owner is
      a top window either side, cap 8, re-add updates
      in place; click raises the owner -- modal child
      takes it, minimized restores, focused owner
      never toggle-minimizes -- and dismisses the
      toast, close dismisses without raising)
      (pinned/quick-launch truth 2026-12-24: guest
      taskbar pinned row crosses the seat, host Olive
      quick-launch paints the same list joined to the
      svc88 catalog -- host never invents a pinned
      app, unknown-catalog pin paints nothing, order
      canonical 0..63 unique, marker/bad/dup/stale
      refuse whole bad-pin-*/duplicate-pin/stale-pin;
      pinned paint + pin/unpin/click fail closed
      without valid tray:identity+tray:profile
      SID/session/profile markers, guest profile
      truth; click emits the existing launch record
      for svc89/kind-11, right-click Pin/Unpin emits
      pin/unpin record, sink queues svc86 pin|/unpin|
      intent kind 14/15, guest re-originates truth,
      host never flips pinned state itself)
  mru|<top-id>[|<top-id>...]
      (Alt-Tab focus history 2026-12-24: host writer
      observed-focus order, most recent first, top
      windows only; writer carries it forward across
      publishes, closed windows drop, never-observed
      windows are absent here and paint after the
      observed order in alt_tab -- history is never
      invented. Dup/unknown/non-top/second mru line
      refuses whole bad-mru/duplicate-mru)
  recent|<app-id>:<uses>[|<app-id>:<uses>...]
      (Start recent/frequent 2026-12-24: host writer
      observed-appearance history, most recent first,
      uses = times the writer saw a top window of that
      start=1 catalog app appear (bootstrap counts
      already-running once; still-running never
      recounts; close+reappear recounts, saturates
      9999, cap 16, catalog-shrink drops). History is
      observed seat truth both Start faces paint, not
      a host-only list and never invented for apps
      never seen running. Dup/unknown/non-Start/bad
      count/second line refuses whole
      bad-recent/duplicate-recent; start_recent paints
      stored order, start_frequent uses-desc tie
      recent order, click = existing launch record)
  task-order|<top-id>[|<top-id>...]
      (drag-reorder task buttons 2026-12-24: user
      drag on the host Olive taskbar becomes seat
      order truth in this record -- one window
      order both faces paint, never a host-only
      widget list. task_buttons paints listed ids
      in stored order first, then top windows not
      listed (new windows) in state order at the
      end. Writer carries prior order across
      publishes, closed windows drop, new windows
      are not added to the line until a drag
      names the full painted order. Sink persists
      an accepted drag back into this file atomic;
      no guest verb is faked for it. Dup/unknown/
      non-top/empty/second line refuses whole
      bad-task-order/duplicate-task-order)
  route-badge|<app-id>|<host|guest>|<instant-local|warm-guest>
      (svc89 launch-route paint 2026-12-24: the agreed
      launch-route truth the seat consumer validated
      against catalog + bound session, emitted as a
      presenter line so the Olive Start/pinned faces
      paint which side an app runs on -- route_badge
      side + route_pressed choice state on start_menu/
      pinned_buttons, plain click honours the badge
      side, explicit right-click side still wins.
      Writer drops a badge whose app left the catalog
      or whose side was withdrawn (refusal clears
      paint, catalog-shrink precedent); a badge line
      in this file naming no catalog app / unoffered
      side / wrong mode / duplicate app refuses whole
      bad-route-badge/duplicate-route-badge. Epoch
      restart clears routes at the consumer, so no
      badge line paints. Nothing launches from paint;
      sink dispatch stays would-run argv only)
  jump-add|<app-id>|<pinned|recent|custom|task>|<order>|<label>|<target>
  jump-remove|<app-id>|<pinned|recent|custom|task>|<order>
      (taskbar Jump List 2026-12-24: per-app pinned/
      recent destinations + app tasks are guest
      profile truth originated by the guest shell
      agent, seat ring owns the shared list both
      faces paint; host Olive right-click menu paints
      jump_list above the classic window menu / pinned
      Unpin, click emits 'jump <app> <section> <order>
      route=guest-jump', sink queues svc86 jump|
      intent kind 16, guest looks the key up in its
      own originated truth and executes that target
      -- target never crosses back from the host, so
      a forged click cannot name a path. Order
      canonical 0..15 per app+section, cap 64 total,
      label 1..128 / target 1..256 no lead/trail/
      control, re-add same key updates in place,
      stale remove refuses whole bad-jump/stale-jump/
      too-many-jumps; paint/route fail closed without
      valid identity/profile markers, guest asleep
      paints disabled + route refuses guest-asleep)
  guest|awake|asleep      established=false
Clock/calendar click (2026-12-24): tray clock is host
truth (host Date paints it), click toggles the host
Olive calendar popup and emits sink record
'clock-click route=host-calendar open=0|1'; shell_bridge
validates exact shape, recomputes route, emits
host-calendar, no svc86 guest intent faked (calendar
works guest awake or asleep, guest clock never read).
calendar_model is the Sunday-first 6x7 month grid both
faces paint (adjacent-month days dimmed, today exact),
bad date refuses whole. Open/nav state is widget-local
paint truth like Start expanded / tray overflow, never
seat-claimed established.
Clock right-click (2026-12-24): classic taskbar context
menu is host shell truth -- right-click toggles the
host Olive menu ('clock-context route=host-taskbar-menu
open=0|1'), entries Adjust date/time / Taskbar settings
route host ('clock-menu <action> route=host-datetime|
host-taskbar-settings'); shell_bridge validates exact
shape, recomputes route, emits host token, no svc86
guest intent (host clock/taskbar settings, guest
awake/asleep changes nothing, guest settings never
opened). Bad/marker action refuses whole.
Taskbar empty-area right-click (2026-12-24): classic
menu on the empty Olive bar, backed entries only --
Show the desktop (existing per-window minimize verbs:
guest svc86 task-minimize / linux KWin minimize
script, targets recomputed exact, already-minimized
guest windows excluded, modal cycle refuses whole,
no windows = entry disabled + route refused
no-windows-to-minimize) and Taskbar settings (host
token, same as clock menu). No Cascade/Tile/Task
Manager entries: seat carries no such truth yet, so
those actions refuse bad-taskbar-action, never dead
items. Toggle record 'taskbar-context
route=host-taskbar-menu open=0|1', entry record
'taskbar-menu <action> route=...'; shell_bridge
validates exact (bad-taskbar-record whole), host-only
entry leaks no guest intent, established=false.
"""
import base64, binascii, os, re, struct, sys, zlib
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'app-catalog'))
import catalog as _catalog
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'rt-publish'))
import publish_bridge as _publish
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

_PX=re.compile(r'^16:[0-9a-f]{2048}$')
def valid_px(px):
    """svc86 tray px value exact: '16:' + 2048 lower
    hex (16x16 BGRA, 1024 bytes). '-' / None / any
    other shape is not paintable pixels."""
    return isinstance(px,str) and bool(_PX.match(px))

def paint_px(px):
    """Paintable PNG data URI for a tray px payload
    (2026-12-24): BGRA -> RGBA scanlines, stored
    (uncompressed) zlib block, deterministic bytes
    byte-exact with trayclock seat.js trayPxDataUri
    (bun parity). Invalid/absent/marker px -> '-'
    (QML falls back to catalog icon-ref, never
    paints malformed/marker pixels, none invented)."""
    if not valid_px(px): return '-'
    bgra=bytes.fromhex(px[3:])
    raw=bytearray()
    for y in range(16):
        raw.append(0)
        row=bgra[y*64:(y+1)*64]
        for x in range(16):
            b,g,r,a=row[x*4:x*4+4]
            raw += bytes((r,g,b,a))
    def chunk(tag,data):
        return (struct.pack('>I',len(data))+tag+data
                +struct.pack('>I',
                    binascii.crc32(tag+data)&0xffffffff))
    ihdr=struct.pack('>IIBBBBB',16,16,8,6,0,0,0)
    n=len(raw)
    idat=(b'\x78\x01\x01'+struct.pack('<H',n)
          +struct.pack('<H',n^0xffff)+bytes(raw)
          +struct.pack('>I',zlib.adler32(bytes(raw))
                       &0xffffffff))
    png=(b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',ihdr)
         +chunk(b'IDAT',idat)+chunk(b'IEND',b''))
    return ('data:image/png;base64,'
            +base64.b64encode(png).decode('ascii'))

def parse_state(text):
    wins,tray,apps,assocs,guest_awake,established=[],{},[],[],False,False
    toasts={}
    pins={}
    jumps={}
    mru=None
    recent=None
    task_order=None
    task_order=None
    tray_hidden={}
    tray_icon={}
    tray_px={}
    tray_tooltip={}
    route_badges={}
    seen=set()
    for line in text.splitlines():
        line=line.strip()
        if not line: continue
        if line=='established=false': continue
        if line=='established=true': established=True; continue
        p=line.split('|')
        if p[0]=='win':
            # Trailing tooltip:<text|-> strips first
            # (any win form, svc86 mirror exact).
            win_tooltip=None
            if p[-1].startswith('tooltip:'):
                if len(p)-1 not in (6,8,10,12,13,14,15,16):
                    raise ValueError('bad-win-tooltip '+line)
                r=p[-1][8:]
                if r!='-' and (not r or len(r)>128
                        or r!=r.strip()
                        or any(ord(c)<32 for c in r)):
                    raise ValueError('bad-win-tooltip '+line)
                win_tooltip='-' if r=='-' else r
                p=p[:-1]
            elif any(x.startswith('tooltip:')
                     for x in p[4:]):
                raise ValueError('bad-win-tooltip '+line)
            if len(p) not in (6,8,10,12,13,14,15,16) or p[4] not in ('0','1'): raise ValueError('bad-win '+line)
            owner,kind=('-','top') if len(p)==6 else (p[6],p[7])
            if kind not in ('top','owned','popup') or \
               (kind=='top') != (owner=='-') or owner==p[1] or \
               not owner or len(owner)>64:
                raise ValueError('bad-win-owner '+line)
            modal,geom,grab,minimized,icon,maximized,flashing,fullscreen=False,None,False,False,None,False,False,False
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
            if len(p)>=13:
                if p[12]!='-' and (not p[12] or len(p[12])>256
                        or p[12]!=p[12].strip()
                        or any(ord(c)<32 for c in p[12])):
                    raise ValueError('bad-win-icon '+line)
                icon=None if p[12]=='-' else p[12]
            if len(p)>=14:
                # Field 14 max:0|1 guest maximized truth
                # (svc86 13-field max, top only exact).
                if p[13] not in ('max:0','max:1') or \
                   (p[13]=='max:1' and kind!='top'):
                    raise ValueError('bad-win-maximized '+line)
                maximized=p[13]=='max:1'
            if len(p)>=15:
                # Field 15 flash:0|1 guest attention
                # truth (svc86 14-field flash after max;
                # flash:1 top+unfocused only exact --
                # flashing stops on foreground).
                if p[14] not in ('flash:0','flash:1') or \
                   (p[14]=='flash:1' and
                    (kind!='top' or p[4]=='1')):
                    raise ValueError('bad-win-flashing '+line)
                flashing=p[14]=='flash:1'
            if len(p)==16:
                # Field 16 fs:0|1 guest fullscreen
                # truth (svc86 15-field fs after flash,
                # 2026-12-25 weave; fs:1 top only,
                # never minimized exact).
                if p[15] not in ('fs:0','fs:1') or \
                   (p[15]=='fs:1' and
                    (kind!='top' or minimized)):
                    raise ValueError('bad-win-fullscreen '+line)
                fullscreen=p[15]=='fs:1'
            if win_tooltip not in (None,'-') and kind!='top':
                raise ValueError('bad-win-tooltip '+line)
            if p[1] in seen: raise ValueError('duplicate-window '+p[1])
            if not (p[1].startswith('linux:') or p[1].startswith('hwnd:')):
                raise ValueError('unknown-window-side '+p[1])
            seen.add(p[1])
            wins.append({'id':p[1],'group':p[2],'title':p[3],
                         'focused':p[4]=='1','surface':p[5],
                         'owner':owner,'kind':kind,
                         'modal':modal,'geom':geom,
                         'grab':grab,'minimized':minimized,
                         'maximized':maximized,'flashing':flashing,
                         'fullscreen':fullscreen,
                         'tooltip':win_tooltip,
                         'icon_ref':icon,
                         'side':'linux' if p[1].startswith('linux:') else 'guest'})
        elif p[0]=='app':
            a=_catalog.parse_line(line)
            if a['id'] in {x['id'] for x in apps}:
                raise ValueError('duplicate-app '+a['id'])
            apps.append(a)
        elif p[0]=='assoc':
            # rt-publish file association (double-click truth):
            # assoc|<app-id>|<ext>|<priority>|<enabled 0/1>|<mime>
            a=_publish.parse_assoc_line(line)
            if (a['id'],a['ext']) in {(x['id'],x['ext']) for x in assocs}:
                raise ValueError('duplicate-assoc '+a['id']+' '+a['ext'])
            assocs.append(a)
        elif p[0]=='tray-add':
            if len(p) not in (3,4,5,6,7): raise ValueError('bad-tray '+line)
            # Trailing tooltip:<text|-> after px exact
            # svc86; misplaced/marker/bad refuses whole.
            tooltip=None
            if p[-1].startswith('tooltip:'):
                if len(p)-1 not in (3,4,5,6) or p[1] in (
                        'tray:start','tray:identity',
                        'tray:profile'):
                    raise ValueError('bad-tray-tooltip '+line)
                r=p[-1][8:]
                if r!='-' and (not r or len(r)>128
                        or r!=r.strip()
                        or any(ord(c)<32 for c in r)):
                    raise ValueError('bad-tray-tooltip '+line)
                tooltip='-' if r=='-' else r
                p=p[:-1]
            elif any(x.startswith('tooltip:') for x in p[3:]):
                raise ValueError('bad-tray-tooltip '+line)
            # Trailing px:<-|16:<hex>> after icon exact
            # svc86; misplaced/marker/bad refuses whole.
            px=None
            if p[-1].startswith('px:'):
                if len(p)-1 not in (3,4,5) or p[1] in (
                        'tray:start','tray:identity',
                        'tray:profile'):
                    raise ValueError('bad-tray-px '+line)
                r=p[-1][3:]
                if r!='-' and not valid_px(r):
                    raise ValueError('bad-tray-px '+line)
                px='-' if r=='-' else r
                p=p[:-1]
            elif any(x.startswith('px:') for x in p[3:]):
                raise ValueError('bad-tray-px '+line)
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
            if px is not None: tray_px[p[1]]=px
            elif p[1] not in tray_px: tray_px[p[1]]='-'
            if tooltip is not None: tray_tooltip[p[1]]=tooltip
            elif p[1] not in tray_tooltip: tray_tooltip[p[1]]='-'
        elif p[0]=='tray-remove':
            tray.pop(p[1] if len(p)>1 else '',None)
            tray_hidden.pop(p[1] if len(p)>1 else '',None)
            tray_icon.pop(p[1] if len(p)>1 else '',None)
            tray_px.pop(p[1] if len(p)>1 else '',None)
            tray_tooltip.pop(p[1] if len(p)>1 else '',None)
        elif p[0] in ('pin-add','pin-update','pin-remove'):
            # Pinned truth mirror svc86 exact: catalog
            # grammar id, markers never, order
            # canonical 0..63 unique, cap 64.
            if len(p)!=(2 if p[0]=='pin-remove' else 3):
                raise ValueError('bad-pin-record '+line)
            if p[1] in ('tray:start','tray:identity',
                        'tray:profile'):
                raise ValueError('marker-app '+p[1])
            if len(p[1])>64 or not re.match(
                    r'^[a-z0-9][a-z0-9._-]*$',p[1]):
                raise ValueError('bad-app-id '+p[1])
            if p[0]=='pin-remove':
                if p[1] not in pins:
                    raise ValueError('stale-pin '+p[1])
                del pins[p[1]]
            else:
                o=p[2]
                if (not o.isdigit()
                        or (len(o)>1 and o[0]=='0')
                        or int(o)>=64):
                    raise ValueError('bad-pin-order '+line)
                order=int(o)
                if p[0]=='pin-add' and p[1] in pins:
                    raise ValueError('duplicate-pin '+p[1])
                if p[0]=='pin-update' and p[1] not in pins:
                    raise ValueError('stale-pin '+p[1])
                if order in [v for k,v in pins.items()
                             if k!=p[1]]:
                    raise ValueError(
                        'duplicate-pin-order %d'%order)
                if p[0]=='pin-add' and len(pins)>=64:
                    raise ValueError('too-many-pins')
                pins[p[1]]=order
        elif p[0]=='mru':
            # Alt-Tab focus history (2026-12-24): one
            # line, top ids most-recent-first; shape
            # validated here, existence/top after the
            # loop (record order in file is free).
            if mru is not None:
                raise ValueError('duplicate-mru '+line)
            mru=p[1:]
            if len(mru)>MAX_WINS or len(set(mru))!=len(mru) \
               or any(not (x.startswith('linux:')
                           or x.startswith('hwnd:'))
                      or len(x)>64 or x!=x.strip()
                      or any(ord(c)<32 for c in x)
                      for x in mru):
                raise ValueError('bad-mru '+line)
        elif p[0]=='recent':
            # Start recent/frequent (2026-12-24): one
            # line, app-id:uses most-recent-first;
            # shape here, Start-catalog existence
            # after the loop (record order free).
            if recent is not None:
                raise ValueError('duplicate-recent '+line)
            recent=[]
            if len(p)-1>16:
                raise ValueError('bad-recent '+line)
            for x in p[1:]:
                aid,sep,cnt=x.rpartition(':')
                if not sep or len(aid)>64 or not re.match(
                        r'^[a-z0-9][a-z0-9._-]*$',aid) \
                   or not cnt.isdigit() \
                   or (len(cnt)>1 and cnt[0]=='0') \
                   or not 1<=int(cnt)<=9999 \
                   or aid in {r['id'] for r in recent}:
                    raise ValueError('bad-recent '+line)
                recent.append({'id':aid,'uses':int(cnt)})
            if not recent:
                raise ValueError('bad-recent '+line)
        elif p[0]=='task-order':
            # Drag-reorder order truth (2026-12-24):
            # one line, top ids in painted button
            # order; shape here, existence/top after
            # the loop (record order in file is free).
            if task_order is not None:
                raise ValueError('duplicate-task-order '+line)
            task_order=p[1:]
            if not task_order or len(task_order)>MAX_WINS \
               or len(set(task_order))!=len(task_order) \
               or any(not (x.startswith('linux:')
                           or x.startswith('hwnd:'))
                      or len(x)>64 or x!=x.strip()
                      or any(ord(c)<32 for c in x)
                      for x in task_order):
                raise ValueError('bad-task-order '+line)
        elif p[0]=='task-order':
            # Drag-reorder order truth (2026-12-24):
            # one line, top ids in painted button
            # order; shape here, existence/top after
            # the loop (record order in file is free).
            if task_order is not None:
                raise ValueError('duplicate-task-order '+line)
            task_order=p[1:]
            if not task_order or len(task_order)>MAX_WINS \
               or len(set(task_order))!=len(task_order) \
               or any(not (x.startswith('linux:')
                           or x.startswith('hwnd:'))
                      or len(x)>64 or x!=x.strip()
                      or any(ord(c)<32 for c in x)
                      for x in task_order):
                raise ValueError('bad-task-order '+line)
        elif p[0] in ('jump-add','jump-remove'):
            # Jump List truth (2026-12-24): key is
            # (app,section,order); re-add updates in
            # place keeping paint position, stale
            # remove refuses whole.
            if len(p)!=(6 if p[0]=='jump-add' else 4) \
               or p[1] in ('tray:start','tray:identity',
                           'tray:profile') \
               or len(p[1])>64 or not re.match(
                    r'^[a-z0-9][a-z0-9._-]*$',p[1]) \
               or p[2] not in ('pinned','recent','custom','task') \
               or not p[3].isdigit() \
               or (len(p[3])>1 and p[3][0]=='0') \
               or int(p[3])>=16:
                raise ValueError('bad-jump '+line)
            key=(p[1],p[2],int(p[3]))
            if p[0]=='jump-remove':
                if key not in jumps:
                    raise ValueError('stale-jump '+line)
                del jumps[key]
            else:
                if (not p[4] or len(p[4])>128
                        or p[4]!=p[4].strip()
                        or any(ord(c)<32 for c in p[4])
                        or not p[5] or len(p[5])>256
                        or p[5]!=p[5].strip()
                        or any(ord(c)<32 for c in p[5])):
                    raise ValueError('bad-jump '+line)
                if key not in jumps and len(jumps)>=64:
                    raise ValueError('too-many-jumps')
                jumps[key]={'app':p[1],'section':p[2],
                            'order':int(p[3]),
                            'label':p[4],'target':p[5]}
        elif p[0] in ('toast-add','toast-remove'):
            # Toast truth (2026-12-24): id toast:<slug>,
            # owner top window either side (existence
            # after loop, record order free), title
            # 1..128 no lead/trail/control, cap 8,
            # re-add updates in place (balloon re-show
            # keeps stack position), stale remove
            # refuses whole -- a toast nobody raised
            # is never silently dropped or painted.
            if len(p)!=(4 if p[0]=='toast-add' else 2) \
               or len(p[1])>64 or not re.match(
                    r'^toast:[a-z0-9][a-z0-9._-]*$',p[1]):
                raise ValueError('bad-toast '+line)
            if p[0]=='toast-remove':
                if p[1] not in toasts:
                    raise ValueError('stale-toast '+p[1])
                del toasts[p[1]]
            else:
                if not (p[2].startswith('linux:')
                        or p[2].startswith('hwnd:')) \
                   or len(p[2])>64 \
                   or not p[3] or len(p[3])>128 \
                   or p[3]!=p[3].strip() \
                   or any(ord(c)<32 for c in p[3]):
                    raise ValueError('bad-toast '+line)
                if p[1] not in toasts and len(toasts)>=8:
                    raise ValueError('too-many-toasts')
                toasts[p[1]]={'id':p[1],'owner':p[2],
                              'title':p[3]}
        elif p[0]=='route-badge':
            # svc89 agreed-route paint (2026-12-24):
            # shape here, catalog/side existence after
            # the loop (record order free).
            modes={'host':'instant-local',
                   'guest':'warm-guest'}
            if len(p)!=4 or len(p[1])>64 or not re.match(
                    r'^[a-z0-9][a-z0-9._-]*$',p[1]) \
               or p[2] not in modes or p[3]!=modes[p[2]]:
                raise ValueError('bad-route-badge '+line)
            if p[1] in route_badges:
                raise ValueError(
                    'duplicate-route-badge '+p[1])
            route_badges[p[1]]={'id':p[1],'side':p[2],
                                'mode':p[3]}
        elif p[0]=='guest':
            guest_awake=(len(p)>1 and p[1]=='awake')
        else:
            raise ValueError('unknown-record '+line)
    if len(wins)>MAX_WINS: raise ValueError('too-many-windows')
    if sum(w['focused'] for w in wins)>1: raise ValueError('two-focused')
    if mru:
        top_ids={w['id'] for w in wins
                 if w.get('kind','top')=='top'}
        for x in mru:
            if x not in top_ids:
                raise ValueError('bad-mru '+x)
    if task_order:
        top_ids={w['id'] for w in wins
                 if w.get('kind','top')=='top'}
        for x in task_order:
            if x not in top_ids:
                raise ValueError('bad-task-order '+x)
    if task_order:
        top_ids={w['id'] for w in wins
                 if w.get('kind','top')=='top'}
        for x in task_order:
            if x not in top_ids:
                raise ValueError('bad-task-order '+x)
    # An enabled association must name a painted app; a disabled
    # one may name an unpublished app (disabled-only refusal).
    if recent:
        start_ids={a['id'] for a in apps if a['start']}
        for r in recent:
            if r['id'] not in start_ids:
                raise ValueError('bad-recent '+r['id'])
    if toasts:
        top_ids={w['id'] for w in wins
                 if w.get('kind','top')=='top'}
        for t in toasts.values():
            if t['owner'] not in top_ids:
                raise ValueError('bad-toast-owner '
                                 +t['owner'])
    app_ids={a['id'] for a in apps}
    for b in route_badges.values():
        app=next((a for a in apps if a['id']==b['id']),
                 None)
        if app is None or b['side'] not in app['sides']:
            raise ValueError('bad-route-badge '+b['id'])
    for a in assocs:
        if a['enabled'] and a['id'] not in app_ids:
            raise ValueError('assoc-unknown-app '+a['id'])
    return {'windows':wins,'apps':apps,'assocs':assocs,
            'pins':[{'id':k,'order':v} for k,v in
                    sorted(pins.items(),
                           key=lambda kv:kv[1])],
            'tray':[{'id':k,'title':v,
                     'hidden':tray_hidden.get(k,False),
                     'icon':tray_icon.get(k,'-'),
                     'px':tray_px.get(k,'-'),
                     'tooltip':tray_tooltip.get(k,'-')}
                    for k,v in tray.items()],
            'mru':mru or [],'recent':recent or [],
            'toasts':list(toasts.values()),
            'jumps':list(jumps.values()),
            'task_order':task_order or [],
            'task_order':task_order or [],
            'route_badges':[route_badges[k] for k in
                            sorted(route_badges)],
            'guest_awake':guest_awake,'established':established}

def route_badge(state,app_id):
    """Agreed svc89 route badge for an app or None
    (2026-12-24): seat truth both faces paint; absent
    badge = no agreed route, never a guessed side."""
    for b in state.get('route_badges',[]):
        if b['id']==app_id: return b
    return None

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
    stays in models as icon_ref; tray px pixels
    paint ahead of it (paint_px, 2026-12-24)."""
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
    owner's button, Windows taskbar shape. flashing =
    guest attention truth (2026-12-24), QML paints the
    classic flashing button while not pressed.
    tooltip = hover truth (2026-12-24) or '-' none
    known; QML ToolTip shows it exact, label/exe
    never dressed as hover truth. Paint order is
    the task-order seat truth (2026-12-24 drag
    reorder): listed ids in stored order first,
    unlisted top windows (new) after in state
    order; 'order' is the painted rank both
    faces show."""
    focused_owner={w['owner'] for w in state['windows']
                   if w['focused'] and w.get('kind','top')!='top'
                   and not hidden(state,w['id'])}
    icons={a['id']:a['icon_ref'] for a in state.get('apps',[])}
    buttons=[{'id':w['id'],'label':w['title'],'group':w['group'],
             'icon_ref':w.get('icon_ref') or icons.get(w['group'],'-'),
             'icon':paint_icon(state,w.get('icon_ref')
                                or icons.get(w['group'],'-')),
             'pressed':(w['focused'] or w['id'] in focused_owner)
                       and not w.get('minimized'),
             'flashing':bool(w.get('flashing')),
             'fullscreen':bool(w.get('fullscreen')),
             'tooltip':w.get('tooltip') or '-',
             'side':w['side']} for w in state['windows']
            if w.get('kind','top')=='top']
    rank={x:i for i,x in enumerate(state.get('task_order',[]))}
    buttons.sort(key=lambda b:(0,rank[b['id']])
                 if b['id'] in rank else (1,0))
    for i,b in enumerate(buttons): b['order']=i
    return buttons

def task_reorder_route(state,record_id,index):
    """Drag-reorder commit record (2026-12-24):
    'task-reorder <id> index=<n>
    route=seat-task-order order=[<id>,...]' --
    the full painted order after moving record_id
    to index in the current task_buttons paint,
    so the sink persists exactly what both faces
    will paint next, unlisted new windows named
    too. Fail closed: stale/non-top window,
    index not int 0..len-1, or a drop on its own
    slot (task-order-unchanged -- a no-op drag is
    never dressed as a reorder)."""
    wins={w['id']:w for w in state['windows']}
    w=wins.get(record_id)
    if w is None:
        return f"refused stale-window {record_id}"
    if w.get('kind','top')!='top':
        return f"refused not-task-window {record_id}"
    order=[b['id'] for b in task_buttons(state)]
    if not isinstance(index,int) \
       or isinstance(index,bool) \
       or not 0<=index<len(order):
        return f"refused bad-task-order-index {index}"
    if order[index]==record_id:
        return f"refused task-order-unchanged {record_id}"
    order.remove(record_id)
    order.insert(index,record_id)
    return (f"task-reorder {record_id} index={index} "
            f"route=seat-task-order "
            f"order=[{','.join(order)}]")

def alt_tab(state):
    """Alt-Tab switcher model (2026-12-24): one order
    both sides paint into -- current window first
    (focused top, or the top owner of a focused
    owned/popup, same pressed truth as task_buttons),
    then the writer-observed mru history in order,
    then never-observed top windows in state order
    (labelled observed=0, history never invented for
    them). Minimized/flashing windows stay in the
    list (classic Alt-Tab includes them); owned/
    popup get no entry, they ride their owner."""
    tops=[w for w in state['windows']
          if w.get('kind','top')=='top']
    by={w['id']:w for w in tops}
    current=None
    for w in state['windows']:
        if w['focused']:
            current=w['id'] if w.get('kind','top')=='top' \
                else w.get('owner')
    order=[]
    if current in by: order.append(current)
    for x in state.get('mru',[]):
        if x in by and x not in order: order.append(x)
    observed=set(order)
    for w in tops:
        if w['id'] not in order: order.append(w['id'])
    icons={a['id']:a['icon_ref']
           for a in state.get('apps',[])}
    out=[]
    for rid in order:
        w=by[rid]
        raw=w.get('icon_ref') or icons.get(w['group'],'-')
        out.append({'id':rid,'label':w['title'],
                    'group':w['group'],'icon_ref':raw,
                    'icon':paint_icon(state,raw),
                    'side':w['side'],
                    'current':rid==current,
                    'observed':rid in observed,
                    'minimized':bool(w.get('minimized')),
                    'fullscreen':bool(w.get('fullscreen')),
                    'flashing':bool(w.get('flashing'))})
    return out

def alt_tab_route(state,steps=1):
    """Alt-Tab commit record, sink-consumed shape
    'alt-tab steps=<n> target=<id> route=...':
    steps counts Tab presses from current in the
    alt_tab order, wrapping; the route tail is the
    existing click_route(target) route exact (guest
    focus/modal/restore, linux kwin-raise -- target
    is never the focused window, so the task-button
    toggle never fires). Fail closed: bad steps
    (not int 1..128), fewer than two switchable
    windows (no-alt-tab-target), wrap landing back
    on current (alt-tab-current, a no-op is never
    dressed as a switch), modal cycle passes
    through from click_route whole."""
    if not isinstance(steps,int) \
       or isinstance(steps,bool) \
       or not 1<=steps<=MAX_WINS:
        return f"refused bad-alt-tab-steps {steps}"
    entries=alt_tab(state)
    if len(entries)<2:
        return "refused no-alt-tab-target"
    # No current window: first Tab lands on the most
    # recent entry itself, not past it.
    base=0 if any(e['current'] for e in entries) else -1
    target=entries[(base+steps)%len(entries)]
    if target['current']:
        return f"refused alt-tab-current {target['id']}"
    route=click_route(state,target['id'])
    if route.startswith('refused'): return route
    tail=route.split(' ',2)[2]  # route=... exact
    return (f"alt-tab steps={steps} "
            f"target={target['id']} {tail}")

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
    pinned={x['id'] for x in state.get('pins',[])} \
        if pin_markers_ok(state) else set()
    recent={r['id']:(i,r['uses']) for i,r in
            enumerate(state.get('recent',[]))}
    badges={b['id']:b for b in state.get('route_badges',[])}
    return [dict(e,icon=paint_icon(state,e['icon_ref']),
                 running=e['id'] in running,
                 pressed=e['id'] in pressed,
                 pinned=e['id'] in pinned,
                 route_badge=(badges[e['id']]['side']
                              if e['id'] in badges
                              else None),
                 route_mode=(badges[e['id']]['mode']
                             if e['id'] in badges
                             else None),
                 route_pressed=e['id'] in badges,
                 uses=recent.get(e['id'],(-1,0))[1],
                 recent_rank=recent.get(e['id'],(-1,0))[0])
            for e in _catalog.menu_entries(state.get('apps',[]))]

def start_pinned(state):
    """Start Pinned model (2026-12-24): start_menu
    entries the guest pin truth names, in guest pin
    order exact (state pins sorted by order at parse).
    Pinned flag is marker-gated in start_menu, so
    absent/bad SID/session/profile markers paint no
    section whole; a pin naming a non-Start or
    unknown-catalog app paints in the taskbar pinned
    row only, never invented here. Click rides
    menu_click_route launch record."""
    by={e['id']:e for e in start_menu(state)}
    return [by[p['id']] for p in state.get('pins',[])
            if p['id'] in by and by[p['id']]['pinned']]

def start_recent(state):
    """Start Recent model (2026-12-24): start_menu
    entries the writer has observed running, stored
    most-recent-first order exact, uses carried.
    Never-observed apps absent -- no invented history;
    click rides menu_click_route launch record."""
    by={e['id']:e for e in start_menu(state)}
    return [by[r['id']] for r in state.get('recent',[])
            if r['id'] in by]

def start_frequent(state):
    """Start Frequent model (2026-12-24): same observed
    entries as start_recent, uses descending, ties
    keep recent order (stable). One history truth,
    two paints; no second counter anywhere."""
    return sorted(start_recent(state),
                  key=lambda e:-e['uses'])

def _search_tokens(query):
    """Normalized Start-search tokens, or None = bad query
    (not str, over 64 chars, '|' or control char -- a query
    is widget-local paint input, never a seat record, and
    a malformed one refuses whole instead of filtering on
    a silently mangled claim)."""
    if not isinstance(query,str) or len(query)>64:
        return None
    if any(c=='|' or ord(c)<32 or ord(c)==127 for c in query):
        return None
    return query.lower().split()

def start_search(state,query):
    """Start-menu search filtering the catalog (2026-12-24):
    relevance plain -- one catalog crosses the seat (svc88)
    and both Start faces paint it, so search filters that
    same start=1 list, never a second invented app list;
    non-Start apps stay out even on an exact name match.
    Every query token must substring-match the label or the
    id (case-insensitive); ranking exact label/id, then
    label/id prefix, then word prefix, then substring, ties
    keep start_menu name order. Empty query = start_menu
    exact. Bad query refuses 'refused bad-search-query'
    whole (string shape, like task_menu refusals); no
    match = empty list, never a fabricated entry. Running/
    pressed/icon truth rides start_menu unchanged."""
    tokens=_search_tokens(query)
    if tokens is None:
        return 'refused bad-search-query'
    entries=start_menu(state)
    if not tokens:
        return entries
    q=' '.join(tokens)
    def score(e):
        label=e['label'].lower(); app_id=e['id'].lower()
        if not all(t in label or t in app_id for t in tokens):
            return None
        if q in (label,app_id):
            return 0
        if label.startswith(q) or app_id.startswith(q):
            return 1
        words=re.split(r'[\s\-_.]+',label)+re.split(
            r'[\s\-_.]+',app_id)
        if any(w.startswith(q) for w in words):
            return 2
        return 3
    ranked=[(score(e),i,e) for i,e in enumerate(entries)]
    return [e for s,i,e in sorted(
        (r for r in ranked if r[0] is not None),
        key=lambda r:(r[0],r[1]))]

def start_all_programs(state,expanded=False,query=''):
    """Start All Programs expand/collapse (2026-12-24):
    classic disclosure over the one svc88 catalog --
    collapsed paints no catalog rows (Pinned/Recent/
    Frequent sections above still paint their seat
    truth), expanded paints start_menu exact (name
    order, running/pressed/icon truth unchanged, click
    rides menu_click_route launch record). Expanded is
    widget-local paint truth like Start expanded /
    search query, never a seat record and never
    seat-claimed established; non-bool expanded
    refuses 'refused bad-all-programs' whole (a truthy
    claim is never dressed as the user's toggle). A
    search query overrides collapse -- hits paint via
    start_search exact whether expanded or not, bad
    query refuses 'refused bad-search-query' whole.
    count = catalog size either way so the row paints
    only when programs exist; empty catalog count 0,
    no invented entries."""
    if not isinstance(expanded,bool):
        return 'refused bad-all-programs'
    tokens=_search_tokens(query)
    if tokens is None:
        return 'refused bad-search-query'
    catalog=start_menu(state)
    if tokens:
        entries=start_search(state,query)
    elif expanded:
        entries=catalog
    else:
        entries=[]
    return {'label':'All Programs','expanded':expanded,
            'count':len(catalog),'entries':entries}

def start_search_nav(state,query,index,delta):
    """Start search keyboard nav (2026-12-24): Up/Down
    move the selection over the same start_search hits
    the menu paints, wrapping at both ends; selection
    is widget-local paint like the query, never a seat
    record. Returns the new index (int), or a refusal
    string whole: bad query exact as start_search,
    empty query / no hits 'refused no-search-match'
    (nav never invents a selection over the full menu
    the user did not search), non-int/bool index or
    delta other than +-1 'refused bad-search-nav'. A
    stale index (seat refresh shrank the hits under
    the widget) recovers to the nearest end instead
    of wedging: Down from past-the-end lands on 0,
    Up from before-the-start lands on the last hit."""
    tokens=_search_tokens(query)
    if tokens is None:
        return 'refused bad-search-query'
    if (not isinstance(index,int)
            or isinstance(index,bool)
            or not isinstance(delta,int)
            or isinstance(delta,bool)
            or delta not in (1,-1)):
        return 'refused bad-search-nav'
    if not tokens:
        return 'refused no-search-match'
    hits=start_search(state,query)
    if not hits:
        return 'refused no-search-match'
    if index<0 or index>=len(hits):
        return 0 if delta==1 else len(hits)-1
    return (index+delta)%len(hits)

def start_search_route(state,query,index=0):
    """Enter in the Start search box: launch record for
    the selected search match (index 0 = top match,
    the pre-nav behavior exact; Up/Down move it via
    start_search_nav), exact menu_click_route shape
    (sink/svc89 decide side, claim never trusted).
    Empty query has no match to claim and no match
    refuses 'refused no-search-match' -- Enter never
    launches an app the user did not search for; bad
    query refuses exact as start_search; a non-int/
    bool or out-of-range index refuses
    'refused bad-search-index' whole, never a clamped
    launch of an entry the user did not select."""
    tokens=_search_tokens(query)
    if tokens is None:
        return 'refused bad-search-query'
    if not tokens:
        return 'refused no-search-match'
    hits=start_search(state,query)
    if not hits:
        return 'refused no-search-match'
    if (not isinstance(index,int)
            or isinstance(index,bool)
            or index<0 or index>=len(hits)):
        return 'refused bad-search-index'
    return menu_click_route(state,hits[index]['id'])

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
    if side is None and entry.get('route_badge'):
        # Agreed svc89 route is the plain-click side;
        # explicit right-click side below still wins.
        return f"launch {entry['id']} side={entry['route_badge']}"
    if side is None: return f"launch {entry['id']}"
    if side not in entry['sides']:
        return f"refused side-unavailable {entry['id']} {side}"
    return f"launch {entry['id']} side={side}"

MENU_ACTIONS=('host','guest','pin','unpin')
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
    pin_action='unpin' if entry.get('pinned') else 'pin'
    return [
        {'action':'host','label':'Open here',
         'enabled':'host' in entry['sides']},
        {'action':'guest','label':'Open in guest',
         'enabled':'guest' in entry['sides']
                   and bool(state['guest_awake'])},
        {'action':pin_action,
         'label':('Unpin from taskbar'
                  if pin_action=='unpin'
                  else 'Pin to taskbar'),
         'enabled':'guest' in entry['sides']
                   and bool(state['guest_awake'])
                   and pin_markers_ok(state)}]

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
    if action in ('pin','unpin'):
        return (pin_route(state,app_id)
                if action=='pin'
                else unpin_route(state,app_id))
    route=menu_click_route(state,app_id,action)
    if route.startswith('refused'): return route
    if action=='guest' and not state['guest_awake']:
        entry={e['id']:e for e in start_menu(state)}.get(
            (app_id or '').lower())
        return (f"refused guest-asleep {entry['id']} "
                f"power-on-available")
    return route

def pin_markers_ok(state):
    """Guest SID/session/profile markers valid exact
    (shell_bridge.session_markers shape mirror):
    pinned rows are guest profile truth, so paint/
    pin/unpin/click fail closed without them --
    absent or malformed markers paint no pins,
    never a host-invented quick-launch row."""
    tray={t['id']:t['title'] for t in state.get('tray',[])}
    ident,profile=tray.get('tray:identity'),tray.get('tray:profile')
    if not ident or not profile:
        return False
    if not (ident.startswith('sid=')
            and ' session=' in ident):
        return False
    sid,_,sess=ident[4:].partition(' session=')
    groups=sid[4:].split('-') if sid.startswith('S-1-') else []
    if not (len(groups)>=2
            and all(g.isdigit() for g in groups)
            and sess.isdigit() and int(sess)>=1
            and not (len(sess)>1 and sess[0]=='0')):
        return False
    return (len(profile)<=128
            and profile.strip()==profile
            and all(0x20<=ord(c)<=0x7e and c!='|'
                    for c in profile))

def _pin_marker_refusal(state):
    tray={t['id'] for t in state.get('tray',[])}
    if 'tray:identity' not in tray:
        return 'refused missing-identity-marker'
    if 'tray:profile' not in tray:
        return 'refused missing-profile-marker'
    if not pin_markers_ok(state):
        return 'refused malformed-identity-marker'
    return None

def pinned_buttons(state):
    """Quick-launch pinned row model (2026-12-24):
    guest pin truth in guest order, joined to the
    svc88 catalog for label/icon/sides (any start
    flag -- pinned need not be a Start entry);
    pin naming no catalog app paints nothing (host
    never invents label/icon), markers absent/bad
    paint nothing whole. Running/pressed from the
    same seat windows as task buttons."""
    if not pin_markers_ok(state):
        return []
    apps={a['id']:a for a in state.get('apps',[])}
    pressed={b['group'] for b in task_buttons(state)
             if b['pressed']}
    running={w['group'] for w in state['windows']
             if w.get('kind','top')=='top'}
    out=[]
    for pin in state.get('pins',[]):
        a=apps.get(pin['id'])
        if a is None: continue
        out.append({'id':a['id'],'label':a['name'],
                    'icon_ref':a['icon_ref'],
                    'icon':paint_icon(state,a['icon_ref']),
                    'order':pin['order'],
                    'sides':list(a['sides']),
                    'preferred':a['preferred'],
                    'running':a['id'] in running,
                    'pressed':a['id'] in pressed,
                    'route_badge':(route_badge(state,a['id'])
                                   or {}).get('side'),
                    'route_mode':(route_badge(state,a['id'])
                                  or {}).get('mode'),
                    'route_pressed':route_badge(
                        state,a['id']) is not None,
                    'pinned':True})
    return out

def pinned_click_route(state,app_id,side=None):
    """Pinned-row click: existing launch record for
    svc89 launch split / guest kind 11, sink decides
    side exact. Marker/not-pinned/stale-catalog/
    unavailable-side/missing-markers refuse whole;
    a forged launch for an unpinned app is a Start
    launch, never dressed as pinned truth here."""
    if app_id in MENU_MARKERS:
        return f"refused marker-app {app_id}"
    refusal=_pin_marker_refusal(state)
    if refusal: return refusal
    app=(app_id or '').lower()
    if app not in {x['id'] for x in state.get('pins',[])}:
        return f"refused not-pinned {app_id}"
    entry={a['id']:a for a in state.get('apps',[])}.get(app)
    if entry is None:
        return f"refused stale-app {app_id}"
    if side is None:
        badge=route_badge(state,entry['id'])
        if badge:
            return (f"launch {entry['id']} "
                    f"side={badge['side']}")
        return f"launch {entry['id']}"
    if side not in entry['sides']:
        return f"refused side-unavailable {entry['id']} {side}"
    return f"launch {entry['id']} side={side}"

def pin_route(state,app_id):
    """Pin intent record 'pin <id>' (sink queues
    svc86 pin|<id>, guest kind 14 creates the real
    pinned shortcut, next poll re-originates
    pin-add; host state never flips here). Guest
    profile truth: catalog app with guest side,
    guest awake, markers valid, not already
    pinned -- else refuse whole exact."""
    if app_id in MENU_MARKERS:
        return f"refused marker-app {app_id}"
    refusal=_pin_marker_refusal(state)
    if refusal: return refusal
    app=(app_id or '').lower()
    entry={a['id']:a for a in state.get('apps',[])}.get(app)
    if entry is None:
        return f"refused stale-app {app_id}"
    if app in {x['id'] for x in state.get('pins',[])}:
        return f"refused already-pinned {app}"
    if 'guest' not in entry['sides']:
        return f"refused side-unavailable {app} guest"
    if not state['guest_awake']:
        return f"refused guest-asleep {app} power-on-available"
    return f"pin {app}"

def unpin_route(state,app_id):
    """Unpin intent record 'unpin <id>' (sink queues
    svc86 unpin|<id>, guest kind 15 removes the
    real pinned shortcut, re-originates pin-remove).
    Catalog entry not required: a pin whose app
    left the catalog must still unpin clean."""
    if app_id in MENU_MARKERS:
        return f"refused marker-app {app_id}"
    refusal=_pin_marker_refusal(state)
    if refusal: return refusal
    app=(app_id or '').lower()
    if app not in {x['id'] for x in state.get('pins',[])}:
        return f"refused not-pinned {app_id}"
    if not state['guest_awake']:
        return f"refused guest-asleep {app} power-on-available"
    return f"unpin {app}"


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

TASK_ACTIONS=('restore','minimize','maximize','pin','unpin','close')
def task_menu(state,record_id):
    """Classic task-button right-click menu model
    (2026-12-24, Mikal confirmed classic right-click):
    Restore/Minimize/Maximize/Close -- no Move/Size
    entries (seat carries no move/size truth).
    Guest minimized/maximized truth decides Restore
    vs Minimize vs Maximize enabled (max field 14);
    a modal child disables Close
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
    # Pin/Unpin from the task button (2026-12-24):
    # app id is the window group, pinned truth is the
    # guest pin row; enabled iff the existing pin/
    # unpin route would succeed exact (catalog guest
    # side, awake, markers, already/not pinned) --
    # a linux window of a dual-side app pins the
    # guest profile row, never a kwin pin invented
    # host-side. Modal child does not block pinning.
    app=(w.get('group') or '').lower()
    pinned=app in {x['id'] for x in state.get('pins',[])}
    pin_action='unpin' if pinned else 'pin'
    pin_ok=not (unpin_route(state,app) if pinned
                else pin_route(state,app)).startswith(
                    'refused')
    return [
        {'action':'restore','label':'Restore',
         'enabled':linux or bool(w.get('minimized'))
                             or bool(w.get('maximized'))},
        {'action':'minimize','label':'Minimize',
         'enabled':linux or not w.get('minimized')},
        {'action':'maximize','label':'Maximize',
         'enabled':linux or (not w.get('minimized')
                             and not w.get('maximized'))},
        {'action':pin_action,
         'label':('Unpin from taskbar' if pinned
                  else 'Pin to taskbar'),
         'enabled':pin_ok},
        {'action':'close','label':'Close',
         'enabled':target==record_id}]

def task_menu_route(state,record_id,action):
    """Task-menu click record, sink-consumed shape
    'task <action> <id> route=...'. Fail closed exact:
    bad action, stale, owned/popup target, guest
    Restore when neither minimized nor maximized
    (not-restorable) / Minimize when already
    minimized, Maximize when already minimized/
    maximized, Close under a modal child (modal-open,
    dialog must close first), modal cycle. Guest
    Restore/Minimize/Maximize/Close are host-
    originated intents (svc86 task-restore/
    task-minimize/task-maximize/task-close in sink,
    guest kind 13 SW_RESTORE verified not-IsZoomed
    and not-IsIconic; click coupling kind 4 stays
    the task-button click path) -- never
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
    if action in ('pin','unpin'):
        # Task-button Pin/Unpin (2026-12-24): window
        # group is the app id, existing pin/unpin
        # route decides exact (refusals pass through
        # whole); record keeps the window binding so
        # the sink recomputes from the window, and
        # expands to the existing svc86 pin|/unpin|
        # intent (guest kind 14/15). Linux window
        # pins the guest row too -- never kwin.
        app=(w.get('group') or '').lower()
        r=(pin_route(state,app) if action=='pin'
           else unpin_route(state,app))
        if r.startswith('refused'): return r
        return (f"task {action} {record_id} "
                f"route=guest-{action} app={app}")
    if w['side']=='linux':
        return f"task {action} {record_id} route=kwin-{action}"
    target=modal_target(state,record_id)
    if target is None: return "refused modal-cycle"
    modal=f" modal={target}" if target!=record_id else ""
    if action=='restore':
        if not w.get('minimized') and not w.get('maximized'):
            return f"refused not-restorable {record_id}"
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
    if action=='maximize':
        if w.get('minimized'):
            return f"refused already-minimized {record_id}"
        if w.get('maximized'):
            return f"refused already-maximized {record_id}"
        return (f"task maximize {record_id} "
                f"route=guest-maximize{modal}")
    if target!=record_id:
        return f"refused modal-open modal={target}"
    return f"task close {record_id} route=guest-close"

_APP_GROUP=re.compile(r'^[a-z0-9][a-z0-9._-]*$')
def task_new_instance_route(state,record_id):
    """Task-button middle-click / Shift-click (classic
    Windows taskbar): open a new instance of the running
    app on the side that owns its window. App id is the
    win group exact -- guest group is sanitize_group(exe
    basename) and the guest launch registry id is the
    same sanitize shape over the .lnk target basename
    (shell_agent.h kind 11), linux group is the KWin
    resourceClass the svc88 catalog id convention uses.
    Guest route rides the existing svc86 launch intent
    (kind 11, guest registry is authority, unknown id
    refuses guest-side, no path invented here); linux
    route rides svc89 launch split explicit host in the
    sink (catalog decides, stale app refuses whole).
    Modal child does not block a new instance (Windows
    semantics); minimized/maximized truth irrelevant.
    Fail closed: stale, owned/popup (no task button),
    group outside catalog grammar / over the svc86 id
    cap refuses, never a truncated app id."""
    w={x['id']:x for x in state['windows']}.get(record_id)
    if not w: return f"refused stale-window {record_id}"
    if w.get('kind','top')!='top':
        return f"refused not-task-window {record_id}"
    app=(w.get('group') or '').lower()
    if len(app)>64 or not _APP_GROUP.match(app):
        return f"refused bad-app-group {w.get('group')}"
    side='host' if w['side']=='linux' else 'guest'
    return (f"task-new-instance {record_id} "
            f"route={side}-launch app={app}")

def task_click_kind(button,shift):
    """Taskbar button click classification (classic
    Windows taskbar, task + pinned buttons alike):
    middle-click (Shift or not) and Shift+left-click
    open a new instance; right-click opens the menu
    (Shift+right-click is the classic window menu,
    never a new instance); plain left-click is the
    button click. Widget-local classification only --
    the route it selects is recomputed against seat
    state in the sink, never trusted from the widget.
    Fail closed: unknown button or non-bool shift
    refuses bad-click-kind whole."""
    if not isinstance(shift,bool) \
            or button not in ('left','middle','right'):
        return f"refused bad-click-kind {button}"
    if button=='middle' or (button=='left' and shift):
        return 'new-instance'
    if button=='right':
        return 'menu'
    return 'click'

JUMP_SECTIONS=('pinned','recent','custom','task')
def jump_list(state,app_id):
    """Taskbar Jump List paint model (2026-12-24):
    guest-originated per-app destinations/tasks in
    classic section order Pinned, Recent, Custom, Tasks, then
    guest order exact. Guest profile truth: markers
    absent/bad paint nothing whole (like pinned row);
    guest asleep paints disabled, never a faked
    launch. Target stays out of the paint model --
    the click carries only the key, guest executes
    its own originated target (kind 16)."""
    if not pin_markers_ok(state):
        return []
    app=(app_id or '').lower()
    rank={s:i for i,s in enumerate(JUMP_SECTIONS)}
    return [{'action':'jump','app':j['app'],
             'section':j['section'],'order':j['order'],
             'label':j['label'],
             'enabled':bool(state['guest_awake'])}
            for j in sorted(
                (j for j in state.get('jumps',[])
                 if j['app']==app),
                key=lambda j:(rank[j['section']],
                              j['order']))]

def jump_route(state,app_id,section,order):
    """Jump List click record 'jump <app> <section>
    <order> route=guest-jump' (sink queues svc86
    jump|<app>|<section>|<order>, guest kind 16
    looks the key up in originated truth). Fail
    closed: marker app, missing/malformed markers,
    bad section/order, stale key, guest asleep --
    a claimed target is never carried or trusted."""
    if app_id in MENU_MARKERS:
        return f"refused marker-app {app_id}"
    refusal=_pin_marker_refusal(state)
    if refusal: return refusal
    app=(app_id or '').lower()
    if section not in JUMP_SECTIONS \
            or not isinstance(order,int) \
            or isinstance(order,bool) \
            or not 0<=order<16:
        return f"refused bad-jump {app} {section} {order}"
    if not any(j['app']==app and j['section']==section
               and j['order']==order
               for j in state.get('jumps',[])):
        return f"refused stale-jump {app} {section} {order}"
    if not state['guest_awake']:
        return (f"refused guest-asleep {app} "
                f"power-on-available")
    return f"jump {app} {section} {order} route=guest-jump"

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

def toast_buttons(state):
    """Toast stack paint model (2026-12-24): seat
    toast order (re-add keeps position), owner side
    + owner title/group for the paint, never a
    host-only notification list. Owner existence
    is parse_state truth; a state dict built by
    hand with a stale owner paints side/title
    from the record only, route refuses stale."""
    by={w['id']:w for w in state['windows']}
    out=[]
    for t in state.get('toasts',[]):
        w=by.get(t['owner'],{})
        out.append({'id':t['id'],'owner':t['owner'],
                    'title':t['title'],
                    'side':'linux' if t['owner'].startswith(
                        'linux:') else 'guest',
                    'owner_title':w.get('title','-'),
                    'owner_group':w.get('group','-')})
    return out

def toast_click_route(state,toast_id):
    """Toast click-through (2026-12-24): raise the
    owning top window on its side. Raise-only --
    unlike a task-button click, a focused owner
    never toggle-minimizes (Windows toast click
    activates, it does not minimize); a modal
    child takes the click, a minimized owner
    restores (restore chain exact as click_route).
    Stale toast / stale owner / modal cycle refuse
    whole, nothing raised, toast not dismissed."""
    t={x['id']:x for x in state.get('toasts',[])}.get(
        toast_id)
    if t is None:
        return f"refused stale-toast {toast_id}"
    owner=t['owner']
    by={w['id']:w for w in state['windows']}
    if owner not in by:
        return f"refused stale-window {owner}"
    if owner.startswith('linux:'):
        return (f"toast-click|{toast_id} owner={owner} "
                f"route=kwin-raise")
    target=modal_target(state,owner)
    if target is None: return "refused modal-cycle"
    restore=restore_chain(state,target)
    suffix=f" restore=[{','.join(restore)}]" if restore else ""
    if target!=owner:
        return (f"toast-click|{toast_id} owner={owner} "
                f"route=guest-focus-modal "
                f"modal={target}{suffix}")
    return (f"toast-click|{toast_id} owner={owner} "
            f"route=guest-focus{suffix}")

def toast_dismiss_route(state,toast_id):
    """Toast close (2026-12-24): dismiss without
    raising. Stale toast refuses whole."""
    if toast_id not in {x['id'] for x in
                        state.get('toasts',[])}:
        return f"refused stale-toast {toast_id}"
    return f"toast-dismiss|{toast_id} route=seat-toast"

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
             'icon':paint_icon(state,t.get('icon','-')),
             'px':t.get('px','-'),
             'icon_px':paint_px(t.get('px','-')),
             'tooltip':t.get('tooltip','-')}
            for t in state['tray']
            if t['id'] not in TRAY_MARKERS
            and not t.get('hidden')]

def tray_overflow(state):
    """Overflow (^) popup paint model (2026-12-24): the
    hidden icons tray_buttons excludes, seat tray order,
    markers excluded even if a marker record carries
    hidden:1. Same {id,title,icon,tooltip} shape as
    main row; empty list = no ^ button paints."""
    return [{'id':t['id'],'title':t['title'],
             'icon_ref':t.get('icon','-'),
             'icon':paint_icon(state,t.get('icon','-')),
             'px':t.get('px','-'),
             'icon_px':paint_px(t.get('px','-')),
             'tooltip':t.get('tooltip','-')}
            for t in state['tray']
            if t['id'] not in TRAY_MARKERS
            and t.get('hidden')]

def tray_tooltip(state,tray_id):
    """Hover tooltip truth for one tray icon
    (2026-12-24): real szTip text or '-' when none
    known (QML shows no ToolTip then, never the label
    dressed as hover truth). Markers incl. tray:start
    and stale/removed icons refuse whole exact as the
    click verbs, so a gone icon shows nothing."""
    if tray_id in ('tray:identity','tray:profile',
                   'tray:start'):
        return f"refused marker-tray {tray_id}"
    t={x['id']:x for x in state['tray']}.get(tray_id)
    if t is None:
        return f"refused stale-tray {tray_id}"
    return t.get('tooltip','-')

def task_tooltip(state,record_id):
    """Hover tooltip truth for one task button
    (2026-12-24): real full-title text or '-' when
    none known (QML shows no ToolTip then, never the
    label/exe dressed as hover truth). Markers and
    stale/removed windows refuse whole exact as the
    click verbs, non-top has no button and refuses,
    so a gone window shows nothing."""
    if record_id in ('tray:identity','tray:profile',
                     'tray:start'):
        return f"refused marker-tray {record_id}"
    w={x['id']:x for x in state['windows']}.get(record_id)
    if w is None:
        return f"refused stale-window {record_id}"
    if w.get('kind','top')!='top':
        return f"refused not-task-window {record_id}"
    return w.get('tooltip') or '-'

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

def clock_route(state,expanded=False):
    """Tray clock click (2026-12-24): classic date/time
    flyout is host shell truth -- host clock paints the
    label, host Olive calendar popup opens/closes,
    guest awake/asleep changes nothing and no guest
    intent is queued (never a second guest calendar,
    guest clock never read). Expanded is widget-local
    popup truth like Start expanded; sink record shape
    exact, shell_bridge refuses any other shape whole."""
    return ('clock-click route=host-calendar open=%d'
            % (1 if expanded else 0))

def clock_button(state,expanded=False):
    """Clock button model: pressed = calendar popup
    open (oliveDark/white in QML, same pressed paint
    as Start/task buttons), guest_awake is seat truth
    carried for paint agreement, route is
    clock_route(state, expanded)."""
    return {'label':'clock','pressed':bool(expanded),
            'guest_awake':bool(state['guest_awake']),
            'route':clock_route(state,expanded)}

CLOCK_ACTIONS=('adjust-date-time','taskbar-settings')
def clock_menu(state):
    """Classic clock/taskbar right-click menu model
    (2026-12-24): Adjust date/time + Taskbar settings
    only -- both host shell truth (host clock paints
    the label, Olive taskbar is the host bar), so both
    stay enabled guest awake or asleep; no invented
    entries (no Lock/Toolbars/Task Manager: seat
    carries no such host truth yet)."""
    return [
        {'action':'adjust-date-time',
         'label':'Adjust date/time...','enabled':True},
        {'action':'taskbar-settings',
         'label':'Taskbar settings','enabled':True}]

def clock_context_route(state,expanded=False):
    """Clock right-click record: host taskbar menu
    open/close toggle, widget-local popup truth like
    calendar open; sink shape exact, no guest intent."""
    return ('clock-context route=host-taskbar-menu '
            'open=%d' % (1 if expanded else 0))

def clock_menu_route(state,action):
    """Clock-menu entry click record, sink-consumed
    shape 'clock-menu <action> route=host-...'.
    Marker actions are session truth, not menu
    entries: marker-clock refusal whole. Unknown
    action refuses bad-clock-action. Host routes
    only, never a guest settings intent."""
    if action in MENU_MARKERS:
        return f"refused marker-clock {action}"
    if action not in CLOCK_ACTIONS:
        return f"refused bad-clock-action {action}"
    route=('host-datetime' if action=='adjust-date-time'
           else 'host-taskbar-settings')
    return f"clock-menu {action} route={route}"

def host_settings_argv(token):
    """Host settings surface behind a host token
    (2026-12-24): would-run argv only, sink never
    launches (same pattern as svc89 launch split).
    host-datetime -> KDE System Settings Date & Time
    module kcm_clock (verified kcmshell6 module list:
    'kcm_clock - Date and Time'; systemsettings
    <module> opens it in the settings window).
    host-taskbar-settings surface is the tasks
    applet's own Plasma configure dialog (2026-12-24:
    org.rustytree.tasks contents/config/main.xml +
    config.qml + ui/configGeneral.qml, SimpleKCM;
    tasks QML triggers the internal configure action
    on the menu click). No CLI opens another
    applet's dialog, so the sink line is the exact
    surface descriptor, never a guessed argv.
    Marker/unknown token refuses bad-host-settings-
    token whole. Never a guest settings intent."""
    if token=='host-datetime':
        return ['systemsettings','kcm_clock']
    if token=='host-taskbar-settings':
        return ('surface plasmoid-configure '
                'org.rustytree.tasks')
    return f'refused bad-host-settings-token {token}'

TASKBAR_ACTIONS=('show-desktop','taskbar-settings')
def show_desktop_targets(state):
    """Show-the-desktop minimize targets in task-button
    order: top windows only (owned/popup ride their
    owner), guest already-minimized excluded by guest
    truth, linux included (records carry no minimized
    field, KWin minimize script idempotent -- same
    honest limit as task_menu). Guest target whose
    minimize route refuses (modal cycle) refuses the
    whole list exact, never a partial desktop."""
    out=[]
    for w in state['windows']:
        if w.get('kind','top')!='top': continue
        if w['side']!='linux' and w.get('minimized'):
            continue
        if w['side']!='linux':
            r=task_menu_route(state,w['id'],'minimize')
            if r.startswith('refused'): return r
        out.append(w['id'])
    return out

def taskbar_menu(state):
    """Classic taskbar empty-area right-click menu
    model (2026-12-24): backed entries only -- Show
    the desktop (enabled only with a real minimize
    target) + Taskbar settings (host truth, always).
    No Cascade/Tile/Task Manager: no seat truth backs
    them yet, absent rather than dead/fake."""
    t=show_desktop_targets(state)
    return [
        {'action':'show-desktop',
         'label':'Show the desktop',
         'enabled':isinstance(t,list) and bool(t)},
        {'action':'taskbar-settings',
         'label':'Taskbar settings','enabled':True}]

def taskbar_context_route(state,expanded=False):
    """Empty-area right-click record: host taskbar menu
    open/close toggle, widget-local popup truth like
    clock menu; sink shape exact, no guest intent."""
    return ('taskbar-context route=host-taskbar-menu '
            'open=%d' % (1 if expanded else 0))

def taskbar_menu_route(state,action):
    """Taskbar-menu entry click record, sink-consumed
    shape 'taskbar-menu <action> route=...'.
    show-desktop carries the recomputed target list
    exact (stale widget claim mismatches in sink and
    refuses whole); guest targets ride existing svc86
    task-minimize, linux the KWin minimize script.
    taskbar-settings is the host token only. Marker
    refuses marker-taskbar, unknown (incl. unbacked
    cascade/tile/task-manager) bad-taskbar-action."""
    if action in MENU_MARKERS:
        return f"refused marker-taskbar {action}"
    if action not in TASKBAR_ACTIONS:
        return f"refused bad-taskbar-action {action}"
    if action=='taskbar-settings':
        return ('taskbar-menu taskbar-settings '
                'route=host-taskbar-settings')
    t=show_desktop_targets(state)
    if isinstance(t,str): return t
    if not t: return "refused no-windows-to-minimize"
    return ('taskbar-menu show-desktop '
            'route=seat-show-desktop targets=[%s]'
            % ','.join(t))

_MONTHS=['January','February','March','April','May',
         'June','July','August','September','October',
         'November','December']
def calendar_model(year,month,today=None):
    """Sunday-first 6-week month grid for the calendar
    popup (2026-12-24): 42 cells, adjacent-month days
    in_month=False (QML dims them, classic flyout),
    today=True only on the exact today date. Pure
    host-date math, no seat/guest truth read. Bad
    year/month/today refuses whole
    'refused bad-calendar-date', never a clamped or
    zero-filled grid."""
    import datetime
    def _int(v):
        return isinstance(v,int) and not isinstance(v,bool)
    if not (_int(year) and _int(month)
            and 1900<=year<=2100 and 1<=month<=12):
        return 'refused bad-calendar-date'
    tdate=None
    if today is not None:
        if not (isinstance(today,(tuple,list))
                and len(today)==3
                and all(_int(v) for v in today)):
            return 'refused bad-calendar-date'
        try:
            tdate=datetime.date(*today)
        except ValueError:
            return 'refused bad-calendar-date'
        if not 1900<=tdate.year<=2100:
            return 'refused bad-calendar-date'
    first=datetime.date(year,month,1)
    # weekday(): Mon=0..Sun=6; Sunday-first offset.
    start=first-datetime.timedelta(
        days=(first.weekday()+1)%7)
    cells=[]
    for i in range(42):
        d=start+datetime.timedelta(days=i)
        cells.append({'day':d.day,
                      'in_month':d.month==month,
                      'today':d==tdate})
    return {'year':year,'month':month,
            'month_name':_MONTHS[month-1],
            'weekdays':['Su','Mo','Tu','We','Th','Fr','Sa'],
            'cells':cells}

if __name__=='__main__':
    args=sys.argv[1:]
    state=parse_state(open(args[args.index('--state')+1]).read())
    if '--click' in args: print(click_route(state,args[args.index('--click')+1]))
    elif '--start-button' in args:
        b=start_button(state,'expanded' in args)
        print(f"start-button|{b['label']}|{1 if b['pressed'] else 0}|"
              f"{'awake' if b['guest_awake'] else 'asleep'}|{b['route']}")
    elif '--start' in args: print(start_route(state))
    elif '--clock' in args:
        b=clock_button(state,'expanded' in args)
        print(f"clock-button|{b['label']}|{1 if b['pressed'] else 0}|"
              f"{'awake' if b['guest_awake'] else 'asleep'}|{b['route']}")
    elif '--clock-context' in args:
        print(clock_context_route(state,
              'expanded' in args))
    elif '--clock-menu' in args:
        i=args.index('--clock-menu')
        if len(args)>i+1:
            print(clock_menu_route(state,args[i+1]))
        else:
            for e in clock_menu(state):
                print(f"clock-menu|{e['action']}|"
                      f"{e['label']}|"
                      f"{1 if e['enabled'] else 0}")
    elif '--taskbar-context' in args:
        print(taskbar_context_route(state,
              'expanded' in args))
    elif '--taskbar-menu' in args:
        i=args.index('--taskbar-menu')
        if len(args)>i+1:
            print(taskbar_menu_route(state,args[i+1]))
        else:
            for e in taskbar_menu(state):
                print(f"taskbar-menu|{e['action']}|"
                      f"{e['label']}|"
                      f"{1 if e['enabled'] else 0}")
    elif '--calendar' in args:
        i=args.index('--calendar')
        nums=[int(v) for v in args[i+1:i+6]]
        m=calendar_model(nums[0],nums[1],
                         tuple(nums[2:5]) if len(nums)==5
                         else None)
        if isinstance(m,str): print(m)
        else:
            print(f"calendar|{m['year']}|{m['month']}|"
                  f"{m['month_name']}")
            for c in m['cells']:
                print(f"cell|{c['day']}|"
                      f"{1 if c['in_month'] else 0}|"
                      f"{1 if c['today'] else 0}")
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
    elif '--task-new-instance' in args:
        print(task_new_instance_route(
            state,args[args.index('--task-new-instance')+1]))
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
    elif '--pinned' in args:
        for e in pinned_buttons(state):
            print(f"pinned|{e['id']}|{e['label']}|{e['icon']}|"
                  f"{e['order']}|"
                  f"{1 if e['running'] else 0}|"
                  f"{1 if e['pressed'] else 0}")
    elif '--toasts' in args:
        for t in toast_buttons(state):
            print(f"toast|{t['id']}|{t['owner']}|"
                  f"{t['title']}|{t['side']}")
    elif '--toast-click' in args:
        print(toast_click_route(
            state,args[args.index('--toast-click')+1]))
    elif '--toast-dismiss' in args:
        print(toast_dismiss_route(
            state,args[args.index('--toast-dismiss')+1]))
    elif '--jump-list' in args:
        for e in jump_list(
                state,args[args.index('--jump-list')+1]):
            print(f"jump|{e['app']}|{e['section']}|"
                  f"{e['order']}|{e['label']}|"
                  f"{1 if e['enabled'] else 0}")
    elif '--jump' in args:
        i=args.index('--jump')
        print(jump_route(state,args[i+1],args[i+2],
                         int(args[i+3])
                         if args[i+3].isdigit() else -1))
    elif '--pin' in args:
        print(pin_route(state,args[args.index('--pin')+1]))
    elif '--unpin' in args:
        print(unpin_route(state,args[args.index('--unpin')+1]))
    elif '--launch' in args:
        i=args.index('--launch')
        print(menu_click_route(state,args[i+1],
              args[i+2] if len(args)>i+2 else None))
    print('established=false',file=sys.stderr)
