#!/usr/bin/env python3
"""Plasma widget shell core (membrane, established=false).

Relevance: end goal Mikal 2026-12-23 ~20:17 PST -- no KDE task
manager; existing bar becomes widgets; Start button paged into a
KDE/Plasma widget. Thin plasmoids page seat state in: merged
svc86/weston-nest records from a state file, click emits routing
record to owning side. No PC/VM run; guest run only exact yes.
State file shape (one record per line, svc86 grammar):
  win|<linux:id|hwnd:id>|<group>|<title>|<focused 0/1>|<surface>
      [|<owner>|<owned|popup>]  (non-top: no taskbar button)
  tray-add|<id>|<title>   tray-remove|<id>
  guest|awake|asleep      established=false
"""
import os, sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'app-catalog'))
import catalog as _catalog
MAX_WINS=128

def parse_state(text):
    wins,tray,apps,guest_awake,established=[],{},[],False,False
    seen=set()
    for line in text.splitlines():
        line=line.strip()
        if not line: continue
        if line=='established=false': continue
        if line=='established=true': established=True; continue
        p=line.split('|')
        if p[0]=='win':
            if len(p) not in (6,8) or p[4] not in ('0','1'): raise ValueError('bad-win '+line)
            owner,kind=('-','top') if len(p)==6 else (p[6],p[7])
            if kind not in ('top','owned','popup') or \
               (kind=='top') != (owner=='-') or owner==p[1] or \
               not owner or len(owner)>64:
                raise ValueError('bad-win-owner '+line)
            if p[1] in seen: raise ValueError('duplicate-window '+p[1])
            if not (p[1].startswith('linux:') or p[1].startswith('hwnd:')):
                raise ValueError('unknown-window-side '+p[1])
            seen.add(p[1])
            wins.append({'id':p[1],'group':p[2],'title':p[3],
                         'focused':p[4]=='1','surface':p[5],
                         'owner':owner,'kind':kind,
                         'side':'linux' if p[1].startswith('linux:') else 'guest'})
        elif p[0]=='app':
            a=_catalog.parse_line(line)
            if a['id'] in {x['id'] for x in apps}:
                raise ValueError('duplicate-app '+a['id'])
            apps.append(a)
        elif p[0]=='tray-add':
            if len(p)!=3: raise ValueError('bad-tray '+line)
            tray[p[1]]=p[2]
        elif p[0]=='tray-remove':
            tray.pop(p[1] if len(p)>1 else '',None)
        elif p[0]=='guest':
            guest_awake=(len(p)>1 and p[1]=='awake')
        else:
            raise ValueError('unknown-record '+line)
    if len(wins)>MAX_WINS: raise ValueError('too-many-windows')
    if sum(w['focused'] for w in wins)>1: raise ValueError('two-focused')
    return {'windows':wins,'apps':apps,'tray':[{'id':k,'title':v} for k,v in tray.items()],
            'guest_awake':guest_awake,'established':established}

def task_buttons(state):
    """Task widget model: merged buttons, pressed = focused.
    Owned/popup windows get no button (they paint under
    their owner); a focused dialog/menu presses its
    owner's button, Windows taskbar shape."""
    focused_owner={w['owner'] for w in state['windows']
                   if w['focused'] and w.get('kind','top')!='top'}
    return [{'id':w['id'],'label':w['title'],'group':w['group'],
             'pressed':w['focused'] or w['id'] in focused_owner,
             'side':w['side']} for w in state['windows']
            if w.get('kind','top')=='top']

def click_route(state,record_id):
    """Mirror weston_nest.click_route exactly."""
    known={w['id'] for w in state['windows']}
    if record_id not in known: return f"refused stale-window {record_id}"
    if record_id.startswith('linux:'): return f"click {record_id} route=kwin-raise"
    return f"click {record_id} route=guest-focus"

def start_route(state):
    """Mirror weston_nest.start_route: bar/widget owns both calls."""
    if state['guest_awake']:
        return 'start route=host-menu+guest-intent tray-click|tray:start'
    return 'start route=host-menu guest-asleep power-on-available'

def tray_click(state,tray_id):
    if tray_id not in {t['id'] for t in state['tray']}:
        return f"refused stale-tray {tray_id}"
    return f"tray-click|{tray_id} route=guest-focus"

if __name__=='__main__':
    args=sys.argv[1:]
    state=parse_state(open(args[args.index('--state')+1]).read())
    if '--click' in args: print(click_route(state,args[args.index('--click')+1]))
    elif '--start' in args: print(start_route(state))
    elif '--buttons' in args:
        for b in task_buttons(state):
            print(f"button|{b['id']}|{b['label']}|{1 if b['pressed'] else 0}|{b['side']}")
    print('established=false',file=sys.stderr)
