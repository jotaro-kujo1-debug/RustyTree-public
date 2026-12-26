#!/usr/bin/env python3
import os, sys, tempfile
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import shell_bridge as b
P=F=0
def ck(name,cond):
    global P,F
    if cond: P+=1
    else: F+=1; print('FAIL',name)
KW=[{'internalId':'{a1}','caption':'Dolphin','resourceClass':'dolphin','active':True},
    {'internalId':'{b2}','caption':'Brave','resourceClass':'brave','active':False},
    {'internalId':'{c3}','caption':'Panel','resourceClass':'plasmashell','dock':True}]
G=['win|hwnd:100|explorer|Home - File Explorer|0|rail:1','tray-add|tray:net|Network']
t=b.build_state(G,KW,True)
ck('merged linux+guest', 'linux:-a1-' in t and 'hwnd:100' in t)
ck('dock skipped', 'plasmashell' not in t)
ck('awake+established', 'guest|awake' in t and 'established=false' in t)
try: b.build_state(G+G[:1],KW,True); ck('dup refused',False)
except ValueError: ck('dup refused',True)
try: b.build_state(['win|hwnd:1|a|A|1|none'],KW,True); ck('two-focused refused',False)
except ValueError: ck('two-focused refused',True)
try: b.build_state(['bogus|x'],KW,True); ck('unknown refused',False)
except ValueError: ck('unknown refused',True)
with tempfile.TemporaryDirectory() as d:
    p=os.path.join(d,'sub','shell-state.txt')
    b.write_state(p,G,KW,False)
    ck('atomic write', open(p).read().count('guest|asleep')==1)
    ck('no tmp left', os.listdir(os.path.dirname(p))==['shell-state.txt'])
    old=open(p).read()
    try: b.write_state(p,G+G[:1],KW,True)
    except ValueError: pass
    ck('refusal keeps old', open(p).read()==old)
ck('linux focused click toggles kwin minimize',
   b.sink(t,'click linux:-a1- route=kwin-raise')[0]==
   'task minimize linux:-a1- route=kwin-minimize toggle=1'
   and any('w.minimized = true' in l
           for l in b.sink(t,'click linux:-a1- route=kwin-raise')))
ck('linux unfocused click kwin raise script',
   any('activeWindow' in l for l in
       b.sink(t,'click linux:-b2- route=kwin-raise')))
ck('guest click svc86', b.sink(t,'click hwnd:100 route=guest-focus')[-1]=='svc86-click|hwnd:100')
# Toggle: focused guest top click (plain click claim or
# widget task-minimize record) -> svc86 task-minimize.
ttog=b.build_state(['win|hwnd:100|explorer|Home|1|rail:1'],[],True)
ck('guest focused click toggles svc86 task-minimize',
   b.sink(ttog,'click hwnd:100 route=guest-focus')==
   ['task minimize hwnd:100 route=guest-minimize toggle=1',
    'session|unbound binding=unbound established=false',
    'svc86 task-minimize|hwnd:100']
   and b.sink(ttog,'task minimize hwnd:100 route=guest-minimize toggle=1')[-1]
   =='svc86 task-minimize|hwnd:100')
ck('stale refused', b.sink(t,'click hwnd:999 route=guest-focus')[0].startswith('refused stale'))
ck('route not trusted', 'kwin-minimize toggle=1' in b.sink(t,'click linux:-a1- route=guest-focus')[0])
ck('start awake', 'svc86 tray-click|tray:start' in b.sink(t,'start route=host-menu+guest-intent tray-click|tray:start'))
ta=b.build_state(G,KW,False)
ck('start asleep power-on', 'power-on-available' in b.sink(ta,'start route=host-menu guest-asleep power-on-available'))
ck('tray click', b.sink(t,'tray-click|tray:net')[-1]=='svc86 tray-click|tray:net')
ck('stale tray refused', b.sink(t,'tray-click|tray:nope')[0].startswith('refused stale-tray'))
ck('unknown click refused', b.sink(t,'rm -rf')[0].startswith('refused unknown-click'))
CAT=['app|notepad|Notepad|notepad|-|host+guest|guest|profile:mikal|save:notepad|1',
     'app|steam|Steam|steam|-|guest|guest|profile:mikal|save:steam|1']
tc=b.build_state(G,KW,True,catalog_records=CAT)
ck('launch svc89 warm guest', b.sink(tc,'launch notepad')[0].startswith('svc89 launch|notepad|guest|warm-guest|'))
ck('launch right-click local', '|host|instant-local|' in b.sink(tc,'launch notepad side=local')[0])
tca=b.build_state(G,KW,False,catalog_records=CAT)
ck('launch auto asleep instant host', 'auto-host-guest-asleep' in b.sink(tca,'launch notepad')[0])
ck('launch guest-only asleep refused', b.sink(tca,'launch steam')[0].startswith('refused guest-asleep'))
ck('launch session mismatch refused', b.sink(tc,'launch steam',session={'session_id':1,'profile_ref':'profile:other'})[0].startswith('refused'))
# svc86 session markers into sink: guest agent identity truth rides
# state as tray markers; bound actions require them, broken or
# armed-mismatched markers refuse whole, absent = honest unbound.
SID='S-1-5-21-100-200-300-1001'
GM=G+['tray-add|tray:identity|sid=%s session=1' % SID,
      'tray-add|tray:profile|C:\\Users\\mikal',
      'tray-add|tray:start|Start']
tm=b.build_state(GM,KW,True,catalog_records=CAT)
ML='session|sid=%s|session=1|profile=C:\\Users\\mikal|start=1 binding=unbound established=false' % SID
ck('markers parsed', b.session_markers(b.plasma_shell.parse_state(tm))[0]=={'sid':SID,'session':1,'profile':'C:\\Users\\mikal','start':True,'established':False})
ck('guest click carries markers', b.sink(tm,'click hwnd:100 route=guest-focus')[1]==ML)
ck('linux click carries markers', ML in b.sink(tm,'click linux:-a1- route=kwin-raise'))
ck('start carries markers', ML in b.sink(tm,'start route=x'))
ck('tray click carries markers', ML in b.sink(tm,'tray-click|tray:net'))
ck('tray marker click refused whole', b.sink(tm,'tray-click|tray:identity')==['refused marker-tray tray:identity'])
ck('absent markers unbound not fake', b.sink(t,'click hwnd:100 route=guest-focus')[1]=='session|unbound binding=unbound established=false')
ck('launch carries markers', b.sink(tm,'launch steam',session={'session_id':1,'profile_ref':'profile:mikal'})[1]==ML)
ck('launch session bound intent', '|1|auto-preferred established=false' in b.sink(tm,'launch steam',session={'session_id':1,'profile_ref':'profile:mikal'})[0])
ck('profile-sync svc90 watch', b.sink(tm,'profile-sync steam',session={'session_id':1,'profile_ref':'profile:mikal'})[0]=='svc90 watch|steam|profile:mikal|save:steam|1 established=false')
ck('profile-sync carries markers', b.sink(tm,'profile-sync steam',session={'session_id':1,'profile_ref':'profile:mikal'})[1]==ML)
ck('profile-sync session mismatch refused', b.sink(tm,'profile-sync steam',session={'session_id':1,'profile_ref':'profile:other'})[0].startswith('refused session-mismatch'))
ck('profile-sync stale refused', b.sink(tc,'profile-sync nope')[0].startswith('refused stale-app'))
ck('armed vs marker session mismatch refused', b.sink(tm,'click hwnd:100 route=guest-focus',session={'session_id':2,'profile_ref':'profile:mikal'})==['refused session-mismatch armed=2 marker=1'])
ck('armed but markers absent refused', b.sink(t,'click hwnd:100 route=guest-focus',session={'session_id':1,'profile_ref':'profile:mikal'})==['refused missing-identity-marker'])
for name,recs,want in [
  ('malformed identity', ['tray-add|tray:identity|sid=nope session=1','tray-add|tray:profile|C:\\Users\\mikal'], 'refused malformed-identity-marker'),
  ('session zero', ['tray-add|tray:identity|sid=%s session=0' % SID,'tray-add|tray:profile|C:\\Users\\mikal'], 'refused malformed-identity-marker'),
  ('missing profile', ['tray-add|tray:identity|sid=%s session=1' % SID], 'refused missing-profile-marker'),
  ('profile without identity', ['tray-add|tray:profile|C:\\Users\\mikal'], 'refused missing-identity-marker')]:
    tb=b.build_state(G+recs,KW,True)
    ck(name+' refused whole', b.sink(tb,'click hwnd:100 route=guest-focus')==[want])
# seat transport: writer snapshot in + sink intent out over svc86
# wire (frame svc u32LE+len u32LE, reply status i32LE+24B header+
# render), mirror of vmci-seat. FakeSock records sent frames and
# replays canned replies; lying/torn replies refuse whole.
import socket, struct, threading
def shell_reply(accepted,wins,tray,text,established=0,service=86,status=0):
    hdr=struct.pack('<6I',1,accepted,wins,tray,established,len(text))
    body=struct.pack('<i',status)+hdr+text.encode()
    return struct.pack('<II',service,len(body))+body
def render(head,detail,wins,tray):
    return ('%s\n%s\nshell wins=%d tray=%d refused=0 gen=3\n'
            'shell established=false (membrane records only; guest '
            'shell agent may originate records, no established '
            'guest session, no PC/VM)\n' % (head,detail,wins,tray))
SNAP_DETAIL=('taskbar groups=explorer:[hwnd:100] '
  'tray=[tray:identity,tray:net,tray:profile,tray:start] wins=1\n'
  'win hwnd:100 group=explorer title=Home - File Explorer focused=0 surface=1\n'
  'tray tray:identity tip=sid=%s session=1\n'
  'tray tray:net tip=Network\n'
  'tray tray:profile tip=C:\\Users\\mikal\n'
  'tray tray:start tip=Start\n'
  'focus-pending count=0 ids=[]' % SID)
SNAP=render('shell verb=snapshot',SNAP_DETAIL,1,4)
ck('snapshot tray hidden record exact',
   'tray-add|tray:net|Network|hidden:1' in b.snapshot_records(
       SNAP.replace('tray tray:net tip=Network',
                    'tray tray:net tip=Network hidden=1'))
   and 'tray-add|tray:net|Network' in b.snapshot_records(SNAP))
# Guest toast origination (2026-12-24): seat snapshot
# toasts segment + title lines become toast-add records
# exact; segment/line mismatch or dangling owner
# refuses whole snapshot.
SNAP_TOAST=SNAP.replace(
  'focus-pending count=0 ids=[]',
  'pinned []\n'
  'toasts [toast:save@hwnd:100]\n'
  'toast toast:save owner=hwnd:100 title=Saved\n'
  'focus-pending count=0 ids=[]')
ck('snapshot toast record exact',
   'toast-add|toast:save|hwnd:100|Saved'
   in b.snapshot_records(SNAP_TOAST))
def _snap_refused(txt):
    try:
        b.snapshot_records(txt); return False
    except ValueError:
        return True
ck('snapshot toast mismatch refused',
   _snap_refused(SNAP_TOAST.replace(
       'title=Saved','title=Saved').replace(
       'toasts [toast:save@hwnd:100]',
       'toasts [toast:dl@hwnd:100]'))
   and _snap_refused(SNAP_TOAST.replace(
       'toast:save@hwnd:100','toast:save@hwnd:999')
       .replace('owner=hwnd:100','owner=hwnd:999')))
# Jump List (2026-12-24): snapshot jumps segment +
# pipe lines become jump-add records exact, mismatch
# refuses whole; sink recomputes key-only click and
# queues svc86 jump| intent, forged target refuses.
SNAP_JUMP=SNAP_TOAST.replace(
  'focus-pending count=0 ids=[]',
  'jumps [wordpad:recent:0,wordpad:task:0]\n'
  'jump wordpad|recent|0|notes.rtf|C:\\Users\\mikal\\notes.rtf\n'
  'jump wordpad|task|0|New document|/new\n'
  'focus-pending count=0 ids=[]')
ck('snapshot jump records exact',
   'jump-add|wordpad|recent|0|notes.rtf|'
   'C:\\Users\\mikal\\notes.rtf'
   in b.snapshot_records(SNAP_JUMP)
   and 'jump-add|wordpad|task|0|New document|/new'
   in b.snapshot_records(SNAP_JUMP))
ck('snapshot jump mismatch refused',
   _snap_refused(SNAP_JUMP.replace(
       'jumps [wordpad:recent:0,wordpad:task:0]',
       'jumps [wordpad:recent:0]'))
   and _snap_refused(SNAP_JUMP.replace(
       'jump wordpad|task|0|New document|/new',
       'jump wordpad|task|1|New document|/new')))
# Guest catalog origination (2026-12-25 weave): seat
# snapshot apps segment + app| lines become svc88
# catalog lines exact, mismatch/host-claim refuses
# whole; merged with host catalog the same id paints
# host+guest (sides union presenter-side).
SNAP_APP=SNAP.replace(
  'focus-pending count=0 ids=[]',
  'apps [notepad,steam]\n'
  'app|notepad|Notepad|notepad|-|guest|guest|'
  'profile:mikal|save:notepad|1\n'
  'app|steam|Steam|steam|-|guest|guest|'
  'profile:mikal|save:steam|1\n'
  'focus-pending count=0 ids=[]')
ck('snapshot catalog exact',
   b.snapshot_catalog(SNAP_APP)==[
     'app|notepad|Notepad|notepad|-|guest|guest|'
     'profile:mikal|save:notepad|1',
     'app|steam|Steam|steam|-|guest|guest|'
     'profile:mikal|save:steam|1']
   and b.snapshot_catalog(SNAP)==[])
ck('snapshot catalog mismatch refused',
   _snap_refused(SNAP_APP.replace(
       'apps [notepad,steam]','apps [steam,notepad]'))
   and _snap_refused(SNAP_APP.replace(
       'app|steam|Steam|steam|-|guest|guest|',
       'app|steam|Steam|steam|-|host|host|')))
_appstate=b.build_state(
  b.snapshot_records(SNAP_APP),[],True,
  catalog_records=['app|notepad|Notepad|notepad|-|'
                   'host|host|profile:mikal|'
                   'save:notepad|1']
                  + b.snapshot_catalog(SNAP_APP))
# Assoc origination (2026-12-25 weave): seat snapshot
# assocs segment + assoc| lines become rt-publish assoc
# lines exact, mismatch/enabled-unknown-app refuses
# whole; merged into build_state assoc_records the
# guest assoc paints beside the catalog.
SNAP_ASSOC=SNAP_APP.replace(
  'focus-pending count=0 ids=[]',
  'assocs [notepad:txt,ghost:xyz]\n'
  'assoc|notepad|txt|10|1|text/plain\n'
  'assoc|ghost|xyz|-5|0|application/x-ghost\n'
  'focus-pending count=0 ids=[]')
ck('snapshot assocs exact',
   b.snapshot_assocs(SNAP_ASSOC)==[
     'assoc|notepad|txt|10|1|text/plain',
     'assoc|ghost|xyz|-5|0|application/x-ghost']
   and b.snapshot_assocs(SNAP)==[]
   and b.snapshot_assocs(SNAP_APP)==[])
ck('snapshot assoc mismatch refused',
   _snap_refused(SNAP_ASSOC.replace(
       'assocs [notepad:txt,ghost:xyz]',
       'assocs [ghost:xyz,notepad:txt]'))
   and _snap_refused(SNAP_ASSOC.replace(
       'assoc|ghost|xyz|-5|0|',
       'assoc|ghost|xyz|-5|1|'))
   and _snap_refused(SNAP_ASSOC.replace(
       'assoc|notepad|txt|10|1|',
       'assoc|notepad|txt|010|1|')))
_astate=b.build_state(
  b.snapshot_records(SNAP_ASSOC),[],True,
  catalog_records=b.snapshot_catalog(SNAP_ASSOC),
  assoc_records=b.snapshot_assocs(SNAP_ASSOC))
ck('seat assoc paints merged state',
   'assoc|notepad|txt|10|1|text/plain' in _astate
   and 'assoc|ghost|xyz|-5|0|application/x-ghost'
       in _astate)
ck('seat catalog paints merged host+guest',
   'app|notepad|Notepad|notepad|-|host+guest|host|'
   'profile:mikal|save:notepad|1' in _appstate
   and 'app|steam|Steam|steam|-|guest|guest|' in _appstate)
_jstate=b.build_state(
  ['tray-add|tray:identity|sid=%s session=1' % SID,
   'tray-add|tray:profile|C:\\Users\\mikal',
   'win|hwnd:100|wordpad|notes - WordPad|1|rail:1',
   'jump-add|wordpad|recent|0|notes.rtf|'
   'C:\\Users\\mikal\\notes.rtf'],[],True)
ck('jump sink svc86 intent exact',
   b.sink(_jstate,
          'jump wordpad recent 0 route=guest-jump')[-1]
   == 'svc86 jump|wordpad|recent|0'
   and b.sink(_jstate,
              'jump wordpad recent 9 route=guest-jump')[0]
   == 'refused stale-jump wordpad recent 9'
   and b.sink(_jstate,
              'jump wordpad recent 0 route=guest-jump '
              'target=C:\\evil')[0].startswith(
              'refused bad-jump-record'))
ck('snapshot icon records exact',
   b.snapshot_records(SNAP.replace('surface=1','surface=1 icon=win-explorer'))[0]
   .endswith('|-|top|0|-|0|0|win-explorer'))
ck('snapshot tray icon record exact',
   'tray-add|tray:net|Network|icon:win-explorer'
   in b.snapshot_records(SNAP.replace(
       'tray tray:net tip=Network',
       'tray tray:net tip=Network icon=win-explorer'))
   and 'tray-add|tray:net|Network|hidden:1|icon:win-explorer'
   in b.snapshot_records(SNAP.replace(
       'tray tray:net tip=Network',
       'tray tray:net tip=Network hidden=1 icon=win-explorer')))
try:
    b.snapshot_records(SNAP.replace(
        'tray tray:start tip=Start',
        'tray tray:start tip=Start icon=win-explorer'))
    ck('snapshot tray marker icon refused', False)
except ValueError:
    ck('snapshot tray marker icon refused', True)
ck('tray record icon roundtrip',
   b._tray_record({'id': 'tray:net', 'title': 'Network',
                   'hidden': True, 'icon': 'win-explorer'})
   == 'tray-add|tray:net|Network|hidden:1|icon:win-explorer'
   and b._tray_record({'id': 'tray:start', 'title': 'Start',
                       'hidden': False, 'icon': '-'})
   == 'tray-add|tray:start|Start')
# Tray tooltip (2026-12-24): snapshot tooltip= last with
# spaces exact, record carries |tooltip: trailing,
# marker tooltip snapshot refuses whole.
ck('snapshot tray tooltip record exact',
   'tray-add|tray:net|Network|icon:win-explorer'
   '|tooltip:Network connected 40%'
   in b.snapshot_records(SNAP.replace(
       'tray tray:net tip=Network',
       'tray tray:net tip=Network icon=win-explorer'
       ' tooltip=Network connected 40%'))
   and 'tray-add|tray:net|Network|hidden:1'
   '|tooltip:Net tip'
   in b.snapshot_records(SNAP.replace(
       'tray tray:net tip=Network',
       'tray tray:net tip=Network hidden=1'
       ' tooltip=Net tip')))
try:
    b.snapshot_records(SNAP.replace(
        'tray tray:start tip=Start',
        'tray tray:start tip=Start tooltip=Start'))
    ck('snapshot tray marker tooltip refused', False)
except ValueError:
    ck('snapshot tray marker tooltip refused', True)
ck('tray record tooltip roundtrip',
   b._tray_record({'id': 'tray:net', 'title': 'Network',
                   'hidden': True, 'icon': 'win-explorer',
                   'tooltip': 'Network connected'})
   == 'tray-add|tray:net|Network|hidden:1'
      '|icon:win-explorer|tooltip:Network connected'
   and b._tray_record({'id': 'tray:net', 'title': 'Network',
                       'hidden': False, 'icon': '-',
                       'tooltip': '-'})
   == 'tray-add|tray:net|Network')
# Tray px pixels (2026-12-24): snapshot px= before
# tooltip= exact, record carries |px: before
# |tooltip:, marker/malformed px snapshot refuses.
_px = '16:' + '00112233' * 256
ck('snapshot tray px record exact',
   'tray-add|tray:net|Network|icon:win-explorer'
   '|px:' + _px + '|tooltip:Network connected 40%'
   in b.snapshot_records(SNAP.replace(
       'tray tray:net tip=Network',
       'tray tray:net tip=Network icon=win-explorer'
       ' px=' + _px + ' tooltip=Network connected 40%'))
   and 'tray-add|tray:net|Network|hidden:1|px:' + _px
   in b.snapshot_records(SNAP.replace(
       'tray tray:net tip=Network',
       'tray tray:net tip=Network hidden=1 px=' + _px)))
_bad_snap_px = 0
for _snap in (SNAP.replace(
        'tray tray:start tip=Start',
        'tray tray:start tip=Start px=' + _px),
        SNAP.replace('tray tray:net tip=Network',
                     'tray tray:net tip=Network px=16:zz'),
        SNAP.replace('tray tray:net tip=Network',
                     'tray tray:net tip=Network px=-')):
    try:
        b.snapshot_records(_snap)
    except ValueError:
        _bad_snap_px += 1
ck('snapshot tray px marker/malformed refused',
   _bad_snap_px == 3)
ck('tray record px roundtrip',
   b._tray_record({'id': 'tray:net', 'title': 'Network',
                   'hidden': True, 'icon': 'win-explorer',
                   'px': _px,
                   'tooltip': 'Network connected'})
   == 'tray-add|tray:net|Network|hidden:1'
      '|icon:win-explorer|px:' + _px
      + '|tooltip:Network connected'
   and b._tray_record({'id': 'tray:net', 'title': 'Network',
                       'hidden': False, 'icon': '-',
                       'px': '-', 'tooltip': '-'})
   == 'tray-add|tray:net|Network')
# Window attention/flashing (2026-12-24): snapshot
# flash=1 after max= -> state record field 15
# |flash:1 exact (max:0 carried when not maximized);
# focused/owned flash snapshot refuses whole.
ck('snapshot win flash record exact',
   b.snapshot_records(SNAP.replace(
       'focused=0 surface=1', 'focused=0 surface=1 flash=1'))[0]
   .endswith('|-|top|0|-|0|0|-|max:0|flash:1')
   and b.snapshot_records(SNAP.replace(
       'focused=0 surface=1',
       'focused=0 surface=1 max=1 flash=1'))[0]
   .endswith('|-|top|0|-|0|0|-|max:1|flash:1'))
_bad_snap_flash = 0
for _snap in (SNAP.replace('focused=0 surface=1',
                           'focused=1 surface=1 flash=1'),
              SNAP.replace('focused=0 surface=1',
                           'focused=0 surface=1 owner=hwnd:99'
                           ' kind=owned flash=1')):
    try:
        b.snapshot_records(_snap)
    except ValueError:
        _bad_snap_flash += 1
ck('snapshot win flash contradiction refused',
   _bad_snap_flash == 2)
# Guest fullscreen truth (2026-12-25 weave): snapshot
# fs=1 after flash= -> state record field 16 |fs:1
# exact (flash:0 carried when not flashing);
# owned/minimized/malformed fs snapshot refuses whole.
ck('snapshot win fs record exact',
   b.snapshot_records(SNAP.replace(
       'focused=0 surface=1', 'focused=0 surface=1 fs=1'))[0]
   .endswith('|-|top|0|-|0|0|-|max:0|flash:0|fs:1')
   and b.snapshot_records(SNAP.replace(
       'focused=0 surface=1',
       'focused=0 surface=1 flash=1 fs=1'))[0]
   .endswith('|-|top|0|-|0|0|-|max:0|flash:1|fs:1'))
_bad_snap_fs = 0
for _snap in (SNAP.replace('focused=0 surface=1',
                           'focused=0 surface=1 owner=hwnd:99'
                           ' kind=owned fs=1'),
              SNAP.replace('focused=0 surface=1',
                           'focused=0 surface=1 min=1 fs=1'),
              SNAP.replace('focused=0 surface=1',
                           'focused=0 surface=1 fs=2')):
    try:
        b.snapshot_records(_snap)
    except ValueError:
        _bad_snap_fs += 1
ck('snapshot win fs contradiction refused',
   _bad_snap_fs == 3)
# Task-button tooltip (2026-12-24): snapshot
# tooltip=<full title> last -> state record trailing
# |tooltip:<text> exact; owned/malformed tooltip
# snapshot refuses whole.
ck('snapshot win tooltip record exact',
   b.snapshot_records(SNAP.replace(
       'focused=0 surface=1',
       'focused=0 surface=1 tooltip=Untitled - Notepad'))[0]
   .endswith('|tooltip:Untitled - Notepad')
   and b.snapshot_records(SNAP.replace(
       'focused=0 surface=1',
       'focused=0 surface=1 flash=1 tooltip=ping'))[0]
   .endswith('|flash:1|tooltip:ping'))
_bad_snap_wtt = 0
for _snap in (SNAP.replace('focused=0 surface=1',
                           'focused=0 surface=1 owner=hwnd:99'
                           ' kind=owned tooltip=X'),
              SNAP.replace('focused=0 surface=1',
                           'focused=0 surface=1 tooltip=-'),
              SNAP.replace('focused=0 surface=1',
                           'focused=0 surface=1 tooltip= x')):
    try:
        b.snapshot_records(_snap)
    except ValueError:
        _bad_snap_wtt += 1
ck('snapshot win tooltip contradiction refused',
   _bad_snap_wtt == 3)
class FakeSock:
    def __init__(self,replies): self.replies=list(replies); self.sent=[]; self.buf=b''
    def sendall(self,data): self.sent.append(data)
    def recv(self,n):
        if not self.buf:
            if not self.replies: return b''
            self.buf=self.replies.pop(0)
        out,self.buf=self.buf[:n],self.buf[n:]
        return out
    def sent_records(self):
        recs=[]
        for f in self.sent:
            svc,ln=struct.unpack('<II',f[:8])
            assert svc==86 and ln==len(f)-8
            assert struct.unpack('<I',f[8:12])[0]==1
            recs.append(f[12:].decode())
        return recs
ck('encode bad record none', b.encode_shell_request('') is None
   and b.encode_shell_request('x'*5000) is None
   and b.encode_shell_request('win|\x01') is None)
ck('parse lying established none',
   b.parse_shell_result(struct.pack('<6I',1,1,0,0,1,len(SNAP))+SNAP.encode()) is None)
ck('parse counts lie none',
   b.parse_shell_result(struct.pack('<6I',1,1,9,4,0,len(SNAP))+SNAP.encode()) is None)
# Popup/owned snapshot lines carry owner/kind through
# exact; self-owner refuses whole (2026-12-24).
SNAP_POP=SNAP.replace('shell wins=1','shell wins=3').replace(
 'tray tray:identity',
 'win hwnd:101 group=explorer title=Save As focused=1 surface=2 owner=hwnd:100 kind=owned\n'
 'win hwnd:102 group=explorer title=File menu focused=0 surface=3 owner=hwnd:100 kind=popup\n'
 'tray tray:identity')
ck('snapshot owner kind records exact',
   b.snapshot_records(SNAP_POP)[:3]==[
   'win|hwnd:100|explorer|Home - File Explorer|0|1',
   'win|hwnd:101|explorer|Save As|1|2|hwnd:100|owned',
   'win|hwnd:102|explorer|File menu|0|3|hwnd:100|popup'])
try:
    b.snapshot_records(SNAP_POP.replace(
        'owner=hwnd:100 kind=owned','owner=hwnd:101 kind=owned'))
    ck('snapshot self-owner refused',False)
except ValueError: ck('snapshot self-owner refused',True)
# Modal/geometry snapshot suffixes carry through exact;
# modal on popup / torn geom refuse whole; sink owner
# click targets the modal (2026-12-24).
SNAP_MOD=SNAP.replace('shell wins=1','shell wins=3').replace(
 'win hwnd:100 group=explorer title=Home - File Explorer focused=0 surface=1',
 'win hwnd:100 group=explorer title=Home - File Explorer focused=0 surface=1 geom=100,50,800,600').replace(
 'tray tray:identity',
 'win hwnd:101 group=explorer title=Save As focused=1 surface=2 owner=hwnd:100 kind=owned modal=1 geom=300,200,400,300\n'
 'win hwnd:102 group=explorer title=File menu focused=0 surface=3 owner=hwnd:100 kind=popup geom=120,80,220,300\n'
 'tray tray:identity')
ck('snapshot modal geom records exact',
   b.snapshot_records(SNAP_MOD)[:3]==[
   'win|hwnd:100|explorer|Home - File Explorer|0|1|-|top|0|100,50,800,600',
   'win|hwnd:101|explorer|Save As|1|2|hwnd:100|owned|1|300,200,400,300',
   'win|hwnd:102|explorer|File menu|0|3|hwnd:100|popup|0|120,80,220,300'])
for name,bad in [
    ('snapshot popup modal',
     SNAP_MOD.replace('kind=popup geom','kind=popup modal=1 geom')),
    ('snapshot torn geom',
     SNAP_MOD.replace('geom=120,80,220,300','geom=120,80,0,300')),
    ('snapshot geom leading zero',
     SNAP_MOD.replace('geom=120,80,220,300','geom=0120,80,220,300'))]:
    try: b.snapshot_records(bad); ck(name+' refused',False)
    except ValueError: ck(name+' refused',True)
tmod=b.build_state(b.snapshot_records(SNAP_MOD),[],True)
out=b.sink(tmod,'click hwnd:100 route=guest-focus')
ck('sink modal redirect targets modal',
   out[0]=='click hwnd:100 route=guest-focus-modal modal=hwnd:101'
   and out[-1]=='svc86-click|hwnd:101')
# Grab/dismiss + minimize snapshot suffixes carry
# through exact; lying hidden / grab on owned refuse
# whole; sink dismiss + click restore (2026-12-24).
SNAP_GM=SNAP_MOD.replace('geom=100,50,800,600',
    'geom=100,50,800,600 min=1').replace(
    'kind=owned modal=1 geom=300,200,400,300',
    'kind=owned modal=1 geom=300,200,400,300 hidden=1').replace(
    'kind=popup geom=120,80,220,300',
    'kind=popup geom=120,80,220,300 grab=1 hidden=1')
ck('snapshot grab min hidden records exact',
   b.snapshot_records(SNAP_GM)[:3]==[
   'win|hwnd:100|explorer|Home - File Explorer|0|1|-|top|0|100,50,800,600|0|1',
   'win|hwnd:101|explorer|Save As|1|2|hwnd:100|owned|1|300,200,400,300',
   'win|hwnd:102|explorer|File menu|0|3|hwnd:100|popup|0|120,80,220,300|1|0'])
for name,bad in [
    ('snapshot lying hidden',
     SNAP_GM.replace(' min=1','')),
    ('snapshot grab on owned',
     SNAP_GM.replace('kind=owned modal=1',
                     'kind=owned modal=1 grab=1'))]:
    try: b.snapshot_records(bad); ck(name+' refused',False)
    except ValueError: ck(name+' refused',True)
tgm=b.build_state(b.snapshot_records(SNAP_GM),[],True)
out=b.sink(tgm,'dismiss hwnd:102')
ck('sink dismiss routes guest',
   out[0]=='dismiss hwnd:102 route=guest-dismiss grab=1'
   and out[-1]=='svc86 dismiss|hwnd:102')
out=b.sink(tgm,'click hwnd:100 route=guest-focus')
ck('sink click min modal restore',
   out[0]=='click hwnd:100 route=guest-focus-modal '
          'modal=hwnd:101 restore=[hwnd:100]'
   and out[-1]=='svc86-click|hwnd:101')
ck('snapshot records exact', b.snapshot_records(SNAP)==[
   'win|hwnd:100|explorer|Home - File Explorer|0|1',
   'tray-add|tray:identity|sid=%s session=1' % SID,
   'tray-add|tray:net|Network','tray-add|tray:profile|C:\\Users\\mikal',
   'tray-add|tray:start|Start'])
for name,bad in [('snapshot dup win',SNAP.replace('tray tray:net','win hwnd:100 group=x title=y focused=0 surface=2\ntray tray:net')),
                 ('snapshot zero surface',SNAP.replace('surface=1','surface=0')),
                 ('snapshot non-hwnd',SNAP.replace('hwnd:100','linux:100')),
                 ('snapshot unknown line',SNAP.replace('focus-pending','bogus line\nfocus-pending')),
                 ('snapshot count mismatch',SNAP.replace('shell wins=1','shell wins=2'))]:
    try: b.snapshot_records(bad); ck(name+' refused',False)
    except ValueError: ck(name+' refused',True)
with tempfile.TemporaryDirectory() as d:
    p=os.path.join(d,'shell-state.txt')
    fs=FakeSock([shell_reply(1,1,4,SNAP)])
    txt=b.write_state_from_seat(p,fs,KW,True,session={'session_id':1})
    ck('seat writer sent snapshot', fs.sent_records()==['snapshot'])
    ck('seat writer markers in state', ML.split(' established')[0] not in txt
       and ('tray-add|tray:identity|sid=%s session=1' % SID) in txt
       and 'win|hwnd:100|explorer|Home - File Explorer|0|1' in txt
       and 'established=false' in txt and 'established=true' not in txt)
    old=open(p).read()
    # armed mismatch: refuse whole, old file untouched
    fs=FakeSock([shell_reply(1,1,4,SNAP)])
    try: b.write_state_from_seat(p,fs,KW,True,session={'session_id':2}); ck('seat writer armed mismatch refused',False)
    except ValueError as e: ck('seat writer armed mismatch refused',str(e).startswith('refused session-mismatch'))
    ck('seat writer refusal keeps old', open(p).read()==old)
    # broken markers in snapshot refuse publish whole
    bad=SNAP.replace('sid=%s session=1' % SID,'sid=nope session=1')
    fs=FakeSock([shell_reply(1,1,4,bad)])
    try: b.write_state_from_seat(p,fs,KW,True); ck('seat writer broken markers refused',False)
    except ValueError as e: ck('seat writer broken markers refused',str(e)=='refused malformed-identity-marker')
    ck('broken markers keep old', open(p).read()==old)
    # seat refusal answer + lying reply + status + eof fail closed
    ref=render('shell refusal: stale-window hwnd:9','shell unchanged',1,4)
    for name,reply,want in [
        ('seat snapshot refusal',shell_reply(0,1,4,ref),'refused seat-snapshot stale-window hwnd:9'),
        ('seat lying established',shell_reply(1,1,4,SNAP,established=1),'refused seat-malformed-reply'),
        ('seat service mismatch',shell_reply(1,1,4,SNAP,service=85),'refused seat-service-mismatch want=86 got=85'),
        ('seat status invalid',shell_reply(1,1,4,SNAP,status=-1073741811),'refused seat-status=0xc000000d')]:
        fs=FakeSock([reply])
        try: b.write_state_from_seat(p,fs,KW,True); ck(name+' refused',False)
        except ValueError as e: ck(name+' refused',str(e)==want)
    fs=FakeSock([])
    try: b.write_state_from_seat(p,fs,KW,True); ck('seat eof refused',False)
    except ValueError as e: ck('seat eof refused',str(e)=='refused seat-eof')
    ck('all seat refusals keep old', open(p).read()==old)
# sink output to seat: armed record fetched from seat first
# (svc86 snapshot binding line; SNAP is legacy no-line, so
# these legs ride labelled legacy-unbound/env-fallback),
# then guest click/start/tray sent, linux/none not. Refusals
# send no click (snapshot fetch only).
CLICK_OK=render('shell verb=click','click hwnd:100 route=guest-focus group=explorer rail_surface=1 focus-pending=1',1,4)
fs=FakeSock([shell_reply(1,1,4,SNAP),shell_reply(1,1,4,CLICK_OK)])
out=b.sink_to_seat(tm,'click hwnd:100 route=guest-focus',fs,session={'session_id':1})
ck('sink seat click sent', fs.sent_records()==['snapshot','env|host|1|1|click|hwnd:100'])
ck('sink seat click accepted line', out[-1]=='seat|svc86|accepted=1|wins=1|tray=4 env=host:1:1 established=false' and ML in out
   and 'binding-source|legacy-unbound established=false' in out)
START_OK=render('shell verb=tray-click','tray-click tray:start route=guest-tray pending=1',1,4)
fs=FakeSock([shell_reply(1,1,4,SNAP),shell_reply(1,1,4,START_OK)])
out=b.sink_to_seat(tm,'start route=x',fs)
ck('sink seat start sent', fs.sent_records()==['snapshot','env|host|1|1|tray-click|tray:start'] and out[-1].startswith('seat|svc86|accepted=1'))
fs=FakeSock([shell_reply(1,1,4,SNAP)])
out=b.sink_to_seat(tm,'click linux:-a1- route=kwin-raise',fs)
ck('sink linux click kwin unbound refused', fs.sent_records()==['snapshot'] and out[0]=='refused kwin-unbound')
fs=FakeSock([shell_reply(1,1,4,SNAP)])
out=b.sink_to_seat(tm,'click hwnd:999 route=guest-focus',fs)
ck('sink stale no click sent', fs.sent_records()==['snapshot'] and out[0].startswith('refused stale'))
fs=FakeSock([shell_reply(1,1,4,SNAP)])
out=b.sink_to_seat(tm,'click hwnd:100 route=guest-focus',fs,session={'session_id':2})
ck('sink armed mismatch no click sent', fs.sent_records()==['snapshot'] and out[0].startswith('refused session-mismatch'))
ref=render('shell refusal: stale-window hwnd:100','shell unchanged',1,4)
fs=FakeSock([shell_reply(1,1,4,SNAP),shell_reply(0,1,4,ref)])
out=b.sink_to_seat(tm,'click hwnd:100 route=guest-focus',fs)
ck('sink seat refusal no success claim', out==['refused seat-stale-window hwnd:100',ML])
fs=FakeSock([shell_reply(1,1,4,SNAP)])
out=b.sink_to_seat(tm,'click hwnd:100 route=guest-focus',fs)
ck('sink seat click eof refusal only', out==['refused seat-eof',ML])
fs=FakeSock([])
out=b.sink_to_seat(tm,'click hwnd:100 route=guest-focus',fs)
ck('sink seat snapshot eof refusal only', out==['refused seat-eof']
   and fs.sent_records()==['snapshot'])
# real loopback TCP: connect_seat + snapshot roundtrip
srv=socket.socket(); srv.bind(('127.0.0.1',0)); srv.listen(1)
addr='127.0.0.1:%d' % srv.getsockname()[1]
def serve_once():
    conn,_=srv.accept()
    data=b''
    while len(data)<8 or len(data)<8+struct.unpack('<II',data[:8])[1]:
        chunk=conn.recv(4096)
        if not chunk: break
        data+=chunk
    conn.sendall(shell_reply(1,1,4,SNAP)); conn.close(); srv.close()
th=threading.Thread(target=serve_once); th.start()
with b.connect_seat(addr) as sock:
    res=b.seat_shell(sock,'snapshot')
th.join(timeout=5)
ck('loopback seat snapshot', res['accepted'] and res['wins']==1 and res['established'] is False)
try: b.connect_seat('127.0.0.1:1',timeout=0.5); ck('seat unreachable refused',False)
except ValueError as e: ck('seat unreachable refused',str(e).startswith('refused seat-unreachable'))
try: b.connect_seat('nope'); ck('seat bad addr refused',False)
except ValueError as e: ck('seat bad addr refused',str(e).startswith('refused seat-bad-addr'))
# svc90 watcher tick: bounded poll around the seat writer,
# publish only on change, capture events validated, refusal
# keeps old state and stops the loop whole.
CAP='svc90 sync|steam|profile:mikal|save:steam|1|0|1|0 established=false'
SNAP2=SNAP.replace('title=Home - File Explorer','title=Downloads')
with tempfile.TemporaryDirectory() as d:
    p=os.path.join(d,'shell-state.txt')
    fs=FakeSock([shell_reply(1,1,4,SNAP),shell_reply(1,1,4,SNAP),
                 shell_reply(1,1,4,SNAP2)])
    sleeps=[]
    ticks=b.watch_loop(p,fs,KW,True,session={'session_id':1},
                       ticks=3,interval=0.25,
                       sleep=lambda s: sleeps.append(s))
    ck('watch unchanged tick no republish',
       [t['changed'] for t in ticks]==[True,False,True]
       and 'Downloads' in open(p).read())
    ck('watch ticks snapshot each time',
       fs.sent_records()==['snapshot']*3)
    ck('watch sleep between only', sleeps==[0.25,0.25])
    ck('watch tick line exact', ticks[1]['line']==(
       'svc90 watch-tick|tick=2|changed=0|capture=0|'+ML)
       and ticks[1]['established'] is False)
    # inode stable on unchanged tick = no atomic republish happened
    ino=os.stat(p).st_ino
    fs=FakeSock([shell_reply(1,1,4,SNAP2)])
    t1=b.watch_tick(p,fs,KW,True,session={'session_id':1})
    ck('watch unchanged keeps inode', t1['changed'] is False
       and os.stat(p).st_ino==ino)
    # capture event: validated, counted once across loop re-reads
    fs=FakeSock([shell_reply(1,1,4,SNAP2),shell_reply(1,1,4,SNAP2)])
    ticks=b.watch_loop(p,fs,KW,True,catalog_records=CAT,
                       session={'session_id':1},ticks=2,
                       capture_events=lambda: [CAP])
    ck('watch capture counted once',
       [t['capture'] for t in ticks]==[1,0]
       and 'capture=1' in ticks[0]['line'])
    old=open(p).read()
    # bad capture: zero seat traffic, old kept
    for name,cap,kw,want in [
        ('capture established claim',
         CAP.replace('established=false','established=true'),
         {},'refused established-claim'),
        ('capture catalog mismatch',
         CAP.replace('save:steam','save:other'),
         {'catalog_records':CAT},'refused capture-mismatch steam'),
        ('capture armed mismatch',
         CAP.replace('|1|0|1|0','|2|0|1|0'),
         {'session':{'session_id':1}},
         'refused session-mismatch armed=1 capture=2'),
        ('capture unbound under armed',
         CAP.replace('|1|0|1|0','|unbound|0|1|0'),
         {'session':{'session_id':1}},
         'refused session-mismatch armed=1 capture=unbound')]:
        fs=FakeSock([shell_reply(1,1,4,SNAP2)])
        try: b.watch_tick(p,fs,KW,True,capture_events=[cap],**kw)
        except ValueError as e:
            ck(name+' refused no traffic', str(e)==want
               and fs.sent==[] and open(p).read()==old)
        else: ck(name+' refused no traffic',False)
    # capture session vs snapshot markers mismatch refuses publish
    fs=FakeSock([shell_reply(1,1,4,SNAP)])
    try: b.watch_tick(p,fs,KW,True,
                      capture_events=[CAP.replace('|1|0|1|0','|2|0|1|0')])
    except ValueError as e:
        ck('capture vs marker mismatch keeps old',
           str(e)=='refused session-mismatch capture=2 marker=1'
           and open(p).read()==old)
    else: ck('capture vs marker mismatch keeps old',False)
    # armed mismatch mid-loop stops whole, last good kept
    fs=FakeSock([shell_reply(1,1,4,SNAP2),shell_reply(1,1,4,SNAP),
                 shell_reply(1,1,4,SNAP)])
    try: b.watch_loop(p,fs,KW,True,session={'session_id':2},ticks=3)
    except ValueError as e:
        ck('watch armed mismatch stops loop',
           str(e).startswith('refused session-mismatch')
           and fs.sent_records()==['snapshot']
           and open(p).read()==old)
    else: ck('watch armed mismatch stops loop',False)
    # broken markers tick keeps old
    bad=SNAP.replace('sid=%s session=1' % SID,'sid=nope session=1')
    fs=FakeSock([shell_reply(1,1,4,bad)])
    try: b.watch_tick(p,fs,KW,True)
    except ValueError as e:
        ck('watch broken markers keeps old',
           str(e)=='refused malformed-identity-marker'
           and open(p).read()==old)
    else: ck('watch broken markers keeps old',False)
    # honest unbound: snapshot without markers, no armed session
    snap_unbound=render('shell verb=snapshot',
        'win hwnd:100 group=explorer title=Home focused=0 surface=1\n'
        'tray tray:net tip=Network',1,1)
    p2=os.path.join(d,'unbound.txt')
    fs=FakeSock([shell_reply(1,1,1,snap_unbound)])
    t1=b.watch_tick(p2,fs,KW,True)
    ck('watch absent markers honest unbound',
       t1['markers'] is None and t1['line'].endswith(
           'session|unbound binding=unbound established=false')
       and 'established=true' not in open(p2).read())
    # bound capture against unbound snapshot refuses, nothing written
    p3=os.path.join(d,'never.txt')
    fs=FakeSock([shell_reply(1,1,1,snap_unbound)])
    try: b.watch_tick(p3,fs,KW,True,capture_events=[CAP])
    except ValueError as e:
        ck('bound capture unbound snapshot refused',
           str(e)=='refused missing-identity-marker'
           and not os.path.exists(p3))
    else: ck('bound capture unbound snapshot refused',False)
for name,kw in [('ticks zero',{'ticks':0}),
                ('ticks negative',{'ticks':-1}),
                ('ticks bool',{'ticks':True}),
                ('interval negative',{'ticks':1,'interval':-1}),
                ('interval huge',{'ticks':1,'interval':99999})]:
    try: b.watch_loop('x',FakeSock([]),KW,True,**kw)
    except ValueError as e:
        ck('watch '+name+' refused',
           str(e).startswith('refused bad-'))
    else: ck('watch '+name+' refused',False)

# one-user session binding gate: armed tuple (sid, session,
# profile) vs svc86 markers, weston_nest.session_binding glued
# as-is. Bound labels binding=bound, no armed record labels
# binding=unbound, partial/missing/mismatch refuses whole --
# sink routes nothing, writer/watcher keep old state exact.
ARMED=(SID,1,'C:\\Users\\mikal')
MLB=ML.replace('binding=unbound','binding=bound')
out=b.sink(tm,'click hwnd:100 route=guest-focus',armed=ARMED)
ck('binding bound sink label+intent', out[1]==MLB and out[-1]=='svc86-click|hwnd:100')
ck('binding bound start label', MLB in b.sink(tm,'start route=x',armed=ARMED))
for name,armed,state,want in [
  ('sid mismatch',('S-1-5-21-100-200-300-1002',1,'C:\\Users\\mikal'),tm,'refused sid-mismatch'),
  ('session mismatch',(SID,2,'C:\\Users\\mikal'),tm,'refused session-mismatch'),
  ('profile mismatch',(SID,1,'C:\\Users\\other'),tm,'refused profile-mismatch'),
  ('missing identity',ARMED,t,'refused missing-identity-marker'),
  ('missing profile',ARMED,b.build_state(G+['tray-add|tray:identity|sid=%s session=1' % SID],KW,True),'refused missing-profile-marker'),
  ('partial armed 2-tuple',(SID,1),tm,'refused armed-record-incomplete'),
  ('partial armed 1-tuple',(SID,),tm,'refused armed-record-incomplete'),
  ('partial armed empty sid',('',1,'C:\\Users\\mikal'),tm,'refused armed-record-incomplete'),
  ('partial armed session zero',(SID,0,'C:\\Users\\mikal'),tm,'refused armed-record-incomplete'),
  ('partial armed session bool',(SID,True,'C:\\Users\\mikal'),tm,'refused armed-record-incomplete'),
  ('partial armed empty profile',(SID,1,''),tm,'refused armed-record-incomplete')]:
    ck('binding '+name+' refused whole',
       b.sink(state,'click hwnd:100 route=guest-focus',armed=armed)==[want])
with tempfile.TemporaryDirectory() as d:
    p=os.path.join(d,'shell-state.txt')
    b.write_state(p,GM,KW,True,armed=ARMED)
    old=open(p).read()
    ck('binding bound writer publishes', 'tray:identity' in old
       and 'established=false' in old)
    for name,armed,want in [
      ('sid mismatch',('S-1-5-21-100-200-300-1002',1,'C:\\Users\\mikal'),'refused sid-mismatch'),
      ('profile mismatch',(SID,1,'C:\\Users\\other'),'refused profile-mismatch'),
      ('partial armed',(SID,1),'refused armed-record-incomplete'),
      ('missing identity',ARMED,'refused missing-identity-marker')]:
        recs=G if name=='missing identity' else GM
        try: b.write_state(p,recs,KW,True,armed=armed); ck('binding writer '+name,False)
        except ValueError as e:
            ck('binding writer '+name+' keeps old',
               str(e)==want and open(p).read()==old)
    # seat writer + watcher under armed tuple
    fs=FakeSock([shell_reply(1,1,4,SNAP)])
    b.write_state_from_seat(p,fs,KW,True,armed=ARMED)
    old=open(p).read()
    ck('binding bound seat writer publishes', 'tray:profile' in old)
    for name,armed,want in [
      ('sid mismatch',('S-1-5-21-100-200-300-1002',1,'C:\\Users\\mikal'),'refused sid-mismatch'),
      ('session mismatch',(SID,2,'C:\\Users\\mikal'),'refused session-mismatch'),
      ('partial armed',(SID,1),'refused armed-record-incomplete')]:
        fs=FakeSock([shell_reply(1,1,4,SNAP)])
        try: b.write_state_from_seat(p,fs,KW,True,armed=armed); ck('binding seat writer '+name,False)
        except ValueError as e:
            ck('binding seat writer '+name+' keeps old',
               str(e)==want and open(p).read()==old)
    fs=FakeSock([shell_reply(1,1,4,SNAP)])
    t1=b.watch_tick(p,fs,KW,True,armed=ARMED)
    ck('binding bound watch tick label', t1['binding']=='bound'
       and t1['line'].endswith(MLB) and t1['established'] is False)
    fs=FakeSock([shell_reply(1,1,4,SNAP)])
    try: b.watch_tick(p,fs,KW,True,armed=(SID,1,'C:\\Users\\other')); ck('binding watch mismatch',False)
    except ValueError as e:
        ck('binding watch profile mismatch keeps old',
           str(e)=='refused profile-mismatch' and open(p).read()==old)
    # seat-side armed-record fetch: snapshot binding line is
    # authority; no env binds from seat, env drift refuses,
    # unarmed+env drift, incomplete refuses, malformed line
    # refuses whole; old state kept exact on every refusal.
    def snap_bind(line):
        return render('shell verb=snapshot',
                      SNAP_DETAIL+'\n'+line,1,4)
    armed_line=('shell binding state=armed sid=%s session=1 '
                'profile=C:\\Users\\mikal established=false' % SID)
    ck('snapshot binding armed parse',
       b.snapshot_binding(snap_bind(armed_line))
       ==('armed',SID,1,'C:\\Users\\mikal')
       and b.snapshot_binding(SNAP) is None
       and b.snapshot_binding(snap_bind(
           'shell binding state=unarmed established=false'))
           ==('unarmed',))
    ck('snapshot binding records unchanged',
       b.snapshot_records(snap_bind(armed_line))
       ==b.snapshot_records(SNAP))
    fs=FakeSock([shell_reply(1,1,4,snap_bind(armed_line))])
    bout=[]
    b.write_state_from_seat(p,fs,KW,True,binding_out=bout)
    old=open(p).read()
    ck('binding seat-fetched bound no env',
       bout==['bound'] and 'tray:profile' in old)
    fs=FakeSock([shell_reply(1,1,4,snap_bind(armed_line))])
    t=b.watch_tick(p,fs,KW,True)
    ck('binding seat-fetched watch bound', t['binding']=='bound')
    for name,line,armed,want in [
      ('env drift',armed_line,
       ('S-1-5-21-100-200-300-1002',1,'C:\\Users\\mikal'),
       'refused armed-record-drift'),
      ('unarmed env drift',
       'shell binding state=unarmed established=false',ARMED,
       'refused armed-record-drift'),
      ('incomplete',
       'shell binding state=armed-record-incomplete session=1 '
       'established=false',None,
       'refused armed-record-incomplete'),
      ('malformed line','shell binding state=armed sid=nope '
       'session=1 profile=x established=false',None,
       'refused seat-bad-snapshot'),
      ('lying established',
       'shell binding state=unarmed established=true',None,
       'refused seat-bad-snapshot')]:
        fs=FakeSock([shell_reply(1,1,4,snap_bind(line))])
        try: b.write_state_from_seat(p,fs,KW,True,armed=armed)
        except ValueError as e:
            ck('binding seat fetch '+name+' keeps old',
               str(e)==want and open(p).read()==old)
        else: ck('binding seat fetch '+name+' keeps old',False)
    # CLI env copy shape (RT_ARMED_* like dwm-top): bound rc0,
    # mismatch/partial rc2 no intent lines
    import subprocess
    sp=os.path.join(d,'state.txt'); open(sp,'w').write(tm)
    env=dict(os.environ,RT_ARMED_SID=SID,RT_ARMED_SESSION='1',
             RT_ARMED_PROFILE='C:\\Users\\mikal')
    r=subprocess.run([sys.executable,'shell_bridge.py','--state',sp,
                      '--click','click hwnd:100 route=guest-focus'],
                     capture_output=True,text=True,env=env,
                     cwd=os.path.dirname(os.path.abspath(__file__)))
    ck('binding cli env bound', r.returncode==0 and MLB in r.stdout
       and 'svc86-click|hwnd:100' in r.stdout)
    env['RT_ARMED_SID']='S-1-5-21-100-200-300-1002'
    r=subprocess.run([sys.executable,'shell_bridge.py','--state',sp,
                      '--click','click hwnd:100 route=guest-focus'],
                     capture_output=True,text=True,env=env,
                     cwd=os.path.dirname(os.path.abspath(__file__)))
    ck('binding cli env sid mismatch rc2', r.returncode==2
       and r.stdout.strip()=='refused sid-mismatch')
    env=dict(os.environ,RT_ARMED_SID=SID)
    r=subprocess.run([sys.executable,'shell_bridge.py','--state',sp,
                      '--click','click hwnd:100 route=guest-focus'],
                     capture_output=True,text=True,env=env,
                     cwd=os.path.dirname(os.path.abspath(__file__)))
    ck('binding cli env partial rc2', r.returncode==2
       and r.stdout.strip()=='refused armed-record-incomplete')
fs=FakeSock([shell_reply(1,1,4,SNAP)])
out=b.sink_to_seat(tm,'click hwnd:100 route=guest-focus',fs,
                   armed=(SID,1,'C:\\Users\\other'))
ck('binding sink seat mismatch no click sent',
   fs.sent_records()==['snapshot']
   and out==['refused profile-mismatch'])
fs=FakeSock([shell_reply(1,1,4,SNAP),shell_reply(1,1,4,CLICK_OK)])
out=b.sink_to_seat(tm,'click hwnd:100 route=guest-focus',fs,armed=ARMED)
ck('binding sink seat bound sent',
   fs.sent_records()==['snapshot','env|host|1|1|click|hwnd:100']
   and MLB in out and out[-1].startswith('seat|svc86|accepted=1')
   and 'binding-source|env-fallback established=false' in out)
# svc87 frame/input consumer under seat-fetched binding:
# svc86 snapshot resolves armed tuple from seat truth first,
# markers match exact, then svc87 snapshot/input; drift /
# unarmed / incomplete / marker mismatch refuse whole with
# zero svc87 traffic; bound-line drift and torn surface
# records refuse whole. Membrane metadata only, pixels stay
# seat-side, established=false always.
def frame_reply(accepted,verb,count,text,established=0,
                service=87,status=0):
    hdr=struct.pack('<6I',1,accepted,verb,established,count,
                    len(text))
    body=struct.pack('<i',status)+hdr+text.encode()
    return struct.pack('<II',service,len(body))+body
def frame_render(head,detail,surfaces=1,queued=0):
    return ('%s\n%s\nframe-input surfaces=%d queued-input=%d '
            'refused=0 gen=5\nframe-input established=false '
            '(membrane pattern/container payload only; no '
            'real Windows window, no real IVSHMEM/GPU, no '
            'Wayland/KWin surface, no PC/VM)\n'
            % (head,detail,surfaces,queued))
ARMED_LINE=('shell binding state=armed sid=%s session=1 '
            'profile=C:\\Users\\mikal established=false' % SID)
SNAP_ARMED=render('shell verb=snapshot',
                  SNAP_DETAIL+'\n'+ARMED_LINE,1,4)
SURF=('surface hwnd=7001 rail_surface=7001 seq=3 '
      'geometry=10,20 64x48 format=1 nonzero-pixels=3072 '
      'checksum=deadbeef frames=3 duplicates=1')
FRAME_SNAP=frame_render(
    'frame-input verb=snapshot',
    'snapshot bound sid=%s session=1 '
    'profile=C:\\Users\\mikal established=false\n%s'
    % (SID,SURF))
def sent_svcs(fs):
    return [struct.unpack('<II',f[:8])[0] for f in fs.sent]
def sent_frame_payload(fs):
    f=fs.sent[-1]; svc,ln=struct.unpack('<II',f[:8])
    assert svc==87 and ln==len(f)-8
    return f[8:]
ck('frame encode poll bad none',
   b.encode_frame_poll_request('nope',1,4) is None
   and b.encode_frame_poll_request(SID,0,4) is None
   and b.encode_frame_poll_request(SID,1,1) is None
   and b.encode_frame_input_request(SID,1,1,7001,4,0,0,0,1)
       is None
   and b.encode_frame_input_request(SID,1,0,7001,4,0,0,65,1)
       is None)
ck('frame parse lying established none',
   b.parse_frame_input_result(
       struct.pack('<6I',1,1,4,1,1,len(FRAME_SNAP))
       +FRAME_SNAP.encode()) is None)
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             frame_reply(1,4,1,FRAME_SNAP)])
out=b.frame_surfaces_from_seat(fs)
ck('frame surfaces seat-fetched bound exact',
   out['binding']=='bound' and out['binding_source']=='seat'
   and out['armed']==ARMED and out['established'] is False
   and out['surfaces']==[{'hwnd':7001,'rail_surface':7001,
       'seq':3,'x':10,'y':20,'w':64,'h':48,'format':1,
       'nonzero_pixels':3072,'checksum':'deadbeef',
       'frames':3,'duplicates':1}]
   and out['lines'][-1]==('frame-surfaces count=1 '
       'queued-input=0 binding=bound source=seat '
       'established=false')
   and 'frame|hwnd:7001|rail=7001|seq=3' in out['lines'][0])
ck('frame surfaces wire svc86 then svc87 sid/session',
   sent_svcs(fs)==[86,87]
   and struct.unpack('<4I',sent_frame_payload(fs)[:16])
       ==(1,4,1,len(SID))
   and sent_frame_payload(fs)[16:]==SID.encode())
# legacy snapshot (no binding line) + env copy = labelled
# fallback; no env = unarmed refuse, zero svc87 traffic
fs=FakeSock([shell_reply(1,1,4,SNAP),
             frame_reply(1,4,1,FRAME_SNAP)])
out=b.frame_surfaces_from_seat(fs,armed=ARMED)
ck('frame surfaces env fallback labelled',
   out['binding_source']=='env-fallback'
   and 'source=env-fallback' in out['lines'][-1])
for name,snap,armed,want in [
  ('env drift',SNAP_ARMED,
   ('S-1-5-21-100-200-300-1002',1,'C:\\Users\\mikal'),
   'refused armed-record-drift'),
  ('unarmed seat',
   render('shell verb=snapshot',SNAP_DETAIL+'\n'
          'shell binding state=unarmed established=false',1,4),
   None,'refused unarmed-session'),
  ('unarmed env drift',
   render('shell verb=snapshot',SNAP_DETAIL+'\n'
          'shell binding state=unarmed established=false',1,4),
   ARMED,'refused armed-record-drift'),
  ('incomplete',
   render('shell verb=snapshot',SNAP_DETAIL+'\n'
          'shell binding state=armed-record-incomplete '
          'session=1 established=false',1,4),
   None,'refused armed-record-incomplete'),
  ('legacy no env',SNAP,None,'refused unarmed-session'),
  ('marker sid mismatch',
   SNAP_ARMED.replace('sid=%s session=1' % SID,
                      'sid=S-1-5-21-100-200-300-1002 session=1',1),
   None,'refused sid-mismatch')]:
    fs=FakeSock([shell_reply(1,1,4,snap)])
    try: b.frame_surfaces_from_seat(fs,armed=armed)
    except ValueError as e:
        ck('frame '+name+' refused no svc87',
           str(e)==want and sent_svcs(fs)==[86])
    else: ck('frame '+name+' refused no svc87',False)
# svc87 reply faults refuse whole: bound-line drift, torn
# surface, duplicate hwnd, count lie, seat refusal exact
for name,reply,want in [
  ('bound drift',frame_reply(1,4,1,FRAME_SNAP.replace(
      'profile=C:\\Users\\mikal','profile=C:\\Users\\other')),
   'refused armed-record-drift'),
  ('torn surface',frame_reply(1,4,1,FRAME_SNAP.replace(
      'nonzero-pixels=3072','nonzero-pixels=99999')),
   'refused seat-bad-frame-snapshot'),
  ('dup surface',frame_reply(1,4,2,FRAME_SNAP.replace(
      SURF,SURF+'\n'+SURF).replace('surfaces=1','surfaces=2')),
   'refused seat-bad-frame-snapshot'),
  ('count lie',frame_reply(1,4,7,FRAME_SNAP),
   'refused seat-bad-frame-snapshot'),
  ('seat refusal',frame_reply(0,4,0,frame_render(
      'frame-input refusal: unarmed-session',
      'frame-input unchanged',surfaces=0)),
   'refused seat-frame-unarmed-session'),
  ('lying established',frame_reply(1,4,1,FRAME_SNAP,
                                   established=1),
   'refused seat-malformed-reply')]:
    fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),reply])
    try: b.frame_surfaces_from_seat(fs)
    except ValueError as e:
        ck('frame reply '+name+' refused whole',str(e)==want)
    else: ck('frame reply '+name+' refused whole',False)
# input route: bound queue exact, unfocused refusal exact,
# bad event zero traffic
INPUT_OK=frame_render('frame-input verb=input',
    'input hwnd=7001 seq=9 kind=4 x=0 y=0 code=65 flags=1 '
    'queued=1',queued=1)
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             frame_reply(1,2,1,INPUT_OK)])
out=b.route_frame_input_to_seat(fs,7001,9,4,0,0,65,1)
ck('frame input bound queued exact',
   out['queued']==1 and out['established'] is False
   and out['lines']==['frame-input|hwnd:7001|seq=9|kind=4|'
       'queued=1 binding=bound source=seat established=false']
   and sent_svcs(fs)==[86,87]
   and struct.unpack('<4I',sent_frame_payload(fs)[:16])
       ==(1,2,1,len(SID)))
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             frame_reply(0,2,0,frame_render(
                 'frame-input refusal: unfocused-input-target',
                 'frame-input unchanged',queued=0))])
try: b.route_frame_input_to_seat(fs,7001,9,4,0,0,65,1)
except ValueError as e:
    ck('frame input unfocused refused exact',
       str(e)=='refused seat-frame-unfocused-input-target')
else: ck('frame input unfocused refused exact',False)
fs=FakeSock([])
try: b.route_frame_input_to_seat(fs,7001,9,4,0,0,0,1)
except ValueError as e:
    ck('frame input bad event zero traffic',
       str(e)=='refused bad-input-event' and fs.sent==[])
else: ck('frame input bad event zero traffic',False)
# svc87 pull-pixels consumer: deposited bytes exact under
# seat-fetched binding; drift/torn/unknown refuse whole,
# zero svc87 traffic on binding refusal, no fake pixels.
PX=bytes((i*7+3)%256 or 1 for i in range(64*48*4))
PX_SUM='%08x' % b.frame_checksum(PX)
SURF_PX=SURF.replace('checksum=deadbeef','checksum='+PX_SUM)
FRAME_SNAP_PX=FRAME_SNAP.replace(SURF,SURF_PX)
PULL_DETAIL=('pull bound sid=%s session=1 '
  'profile=C:\\Users\\mikal established=false\n'
  'pixels hwnd=7001 rail_surface=7001 seq=3 '
  'geometry=10,20 64x48 format=1 nonzero-pixels=3072 '
  'checksum=%s pixel-bytes=12288' % (SID,PX_SUM))
def pull_reply(accepted,count,text,tail=b''):
    hdr=struct.pack('<6I',1,accepted,5,0,count,len(text))
    body=struct.pack('<i',0)+hdr+text.encode()+tail
    return struct.pack('<II',87,len(body))+body
PULL_OK=frame_render('frame-input verb=pull-pixels',
                     PULL_DETAIL)
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             frame_reply(1,4,1,FRAME_SNAP_PX),
             pull_reply(1,1,PULL_OK,PX)])
out=b.frame_pixels_from_seat(fs,7001)
ck('frame pixels seat-fetched bound exact bytes',
   out['binding']=='bound' and out['binding_source']=='seat'
   and out['established'] is False and out['pixels']==PX
   and out['surface']['checksum']==PX_SUM
   and 'pixel-bytes=12288' in out['lines'][0]
   and sent_svcs(fs)==[86,87,87])
ck('frame pixels pull wire verb5 seq/checksum exact',
   struct.unpack('<4I',sent_frame_payload(fs)[:16])
       ==(1,5,1,len(SID))
   and struct.unpack('<QQII',
       sent_frame_payload(fs)[16+len(SID):])
       ==(7001,3,int(PX_SUM,16),0))
ck('frame pull encode bad none',
   b.encode_frame_pull_request('nope',1,7001,3,1) is None
   and b.encode_frame_pull_request(SID,1,0,3,1) is None
   and b.encode_frame_pull_request(SID,1,7001,0,1) is None)
# binding refusal: zero svc87 traffic
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED)])
try: b.frame_pixels_from_seat(
        fs,7001,armed=('S-1-5-21-100-200-300-1002',1,
                       'C:\\Users\\mikal'))
except ValueError as e:
    ck('frame pixels env drift refused no svc87',
       str(e)=='refused armed-record-drift'
       and sent_svcs(fs)==[86])
else: ck('frame pixels env drift refused no svc87',False)
# reply faults refuse whole: torn tail, short tail,
# oversize tail, bound drift, record drift, seat refusal,
# unknown surface (snapshot only, no pull sent)
for name,replies,want in [
  ('torn tail',[shell_reply(1,1,4,SNAP_ARMED),
     frame_reply(1,4,1,FRAME_SNAP_PX),
     pull_reply(1,1,PULL_OK,PX[:-1]+bytes([PX[-1]^255]))],
   'refused seat-bad-frame-pixels'),
  ('short tail',[shell_reply(1,1,4,SNAP_ARMED),
     frame_reply(1,4,1,FRAME_SNAP_PX),
     pull_reply(1,1,PULL_OK,PX[:100])],
   'refused seat-bad-frame-pixels'),
  ('oversize tail',[shell_reply(1,1,4,SNAP_ARMED),
     frame_reply(1,4,1,FRAME_SNAP_PX),
     pull_reply(1,1,PULL_OK,PX+b'\0')],
   'refused seat-bad-frame-pixels'),
  ('bound drift',[shell_reply(1,1,4,SNAP_ARMED),
     frame_reply(1,4,1,FRAME_SNAP_PX),
     pull_reply(1,1,PULL_OK.replace(
         'profile=C:\\Users\\mikal',
         'profile=C:\\Users\\other'),PX)],
   'refused armed-record-drift'),
  ('record drift',[shell_reply(1,1,4,SNAP_ARMED),
     frame_reply(1,4,1,FRAME_SNAP_PX),
     pull_reply(1,1,PULL_OK.replace(
         'geometry=10,20','geometry=11,20'),PX)],
   'refused pixel-drift'),
  ('seat pixel-drift',[shell_reply(1,1,4,SNAP_ARMED),
     frame_reply(1,4,1,FRAME_SNAP_PX),
     pull_reply(0,0,frame_render(
         'frame-input refusal: pixel-drift',
         'frame-input unchanged'))],
   'refused seat-frame-pixel-drift')]:
    fs=FakeSock(replies)
    try: b.frame_pixels_from_seat(fs,7001)
    except ValueError as e:
        ck('frame pixels '+name+' refused whole',
           str(e)==want)
    else: ck('frame pixels '+name+' refused whole',False)
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             frame_reply(1,4,1,FRAME_SNAP_PX)])
try: b.frame_pixels_from_seat(fs,9999)
except ValueError as e:
    ck('frame pixels unknown surface no pull sent',
       str(e)=='refused unknown-surface'
       and sent_svcs(fs)==[86,87])
else: ck('frame pixels unknown surface no pull sent',False)
# pixel file: header exact + raw bytes, atomic replace
with tempfile.TemporaryDirectory() as d:
    fp=os.path.join(d,'frame.pixels')
    hdr=b.write_frame_pixel_file(fp,out)
    raw=open(fp,'rb').read()
    ck('frame pixel file header+bytes exact',
       raw==hdr.encode()+b'\n'+PX
       and hdr.startswith('rt-frame-pixels hwnd=7001 ')
       and hdr.endswith('binding=bound source=seat '
                        'established=false'))
# native chunk pull (2026-12-25 weave): 256x192 surface
# past inline cap assembles verb 10 slices exact under
# seat-fetched binding; mid-assembly refusal / offset
# drift refuse whole, partial pixels never returned.
NPX=bytes((i*13+7)%256 or 1 for i in range(256*192*4))
NPX_SUM='%08x' % b.frame_checksum(NPX)
NSURF=('surface hwnd=7001 rail_surface=7001 seq=3 '
       'geometry=10,20 256x192 format=1 '
       'nonzero-pixels=49152 checksum=%s frames=3 '
       'duplicates=1' % NPX_SUM)
NFRAME_SNAP=FRAME_SNAP.replace(SURF,NSURF)
def chunk_reply(offset,tail,detail_off=None):
    detail=('pull bound sid=%s session=1 '
      'profile=C:\\Users\\mikal established=false\n'
      'pixels hwnd=7001 rail_surface=7001 seq=3 '
      'geometry=10,20 256x192 format=1 '
      'nonzero-pixels=49152 checksum=%s pixel-bytes=%d\n'
      'chunk hwnd=7001 seq=3 offset=%d chunk-bytes=%d'
      % (SID,NPX_SUM,len(NPX),
         offset if detail_off is None else detail_off,
         len(tail)))
    text=frame_render('frame-input verb=pull-chunk',detail)
    hdr=struct.pack('<6I',1,1,10,0,1,len(text))
    body=struct.pack('<i',0)+hdr+text.encode()+tail
    return struct.pack('<II',87,len(body))+body
def chunk_replies():
    return [chunk_reply(o,NPX[o:o+61440])
            for o in range(0,len(NPX),61440)]
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             frame_reply(1,4,1,NFRAME_SNAP)]+chunk_replies())
out=b.frame_pixels_from_seat(fs,7001)
ck('native frame chunk pull assembled exact bytes',
   out['pixels']==NPX and out['established'] is False
   and 'pixel-bytes=196608' in out['lines'][0]
   and sent_svcs(fs)==[86,87,87,87,87,87])
ck('native chunk wire verb10 offset/len exact',
   struct.unpack('<4I',sent_frame_payload(fs)[:16])
       ==(1,10,1,len(SID))
   and struct.unpack('<QQIIQII',
       sent_frame_payload(fs)[16+len(SID):])
       ==(7001,3,int(NPX_SUM,16),0,184320,12288,0))
ck('native chunk encode bad none',
   b.encode_frame_pull_chunk_request(SID,1,7001,3,1,0,0)
       is None
   and b.encode_frame_pull_chunk_request(
       SID,1,7001,3,1,0,61441) is None
   and b.encode_frame_pull_chunk_request(
       SID,1,7001,3,1,-1,10) is None)
# second chunk seat refusal: whole pull refuses
reps=chunk_replies()
ref_text=frame_render('frame-input refusal: pixel-drift',
                      'frame-input unchanged')
hdr=struct.pack('<6I',1,0,10,0,0,len(ref_text))
body=struct.pack('<i',0)+hdr+ref_text.encode()
reps[1]=struct.pack('<II',87,len(body))+body
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             frame_reply(1,4,1,NFRAME_SNAP)]+reps[:2])
try: b.frame_pixels_from_seat(fs,7001)
except ValueError as e:
    ck('native chunk mid refusal whole no partial',
       str(e)=='refused seat-frame-pixel-drift')
else: ck('native chunk mid refusal whole no partial',False)
# offset drift in chunk record refuses whole
reps=chunk_replies()
reps[0]=chunk_reply(0,NPX[:61440],detail_off=4)
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             frame_reply(1,4,1,NFRAME_SNAP)]+reps[:1])
try: b.frame_pixels_from_seat(fs,7001)
except ValueError as e:
    ck('native chunk offset drift refused whole',
       str(e)=='refused pixel-drift')
else: ck('native chunk offset drift refused whole',False)
# bounded live presenter loop (2026-12-24): snapshot per
# tick under seat-fetched binding, pull+repaint only on
# seq change, unchanged pulls no pixels, drift/stale keep
# old file exact, dwm_top scripted pointer record routes
# once into svc87 queue under same gate, mismatch/drift
# queue nothing. Membrane, established=false always.
PX4=bytes((i*11+5)%256 or 1 for i in range(64*48*4))
PX4_SUM='%08x' % b.frame_checksum(PX4)
SURF4=SURF.replace('seq=3','seq=4').replace(
    'checksum=deadbeef','checksum='+PX4_SUM)
FRAME_SNAP4=FRAME_SNAP.replace(SURF,SURF4)
PULL4_OK=frame_render('frame-input verb=pull-pixels',
    PULL_DETAIL.replace('seq=3','seq=4').replace(
        PX_SUM,PX4_SUM))
PTR_INPUT_OK=frame_render('frame-input verb=input',
    'input hwnd=7001 seq=9 kind=2 x=5 y=6 code=0 flags=1 '
    'queued=1',queued=1)
with tempfile.TemporaryDirectory() as d:
    fp=os.path.join(d,'frame.pixels')
    pf=os.path.join(d,'pointer.txt')
    open(pf,'w').write('frame-pointer hwnd=7001 seq=9 '
        'kind=2 x=5 y=6 code=0 flags=1 established=false\n')
    fs=FakeSock([
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,FRAME_SNAP_PX),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,FRAME_SNAP_PX),
        pull_reply(1,1,PULL_OK,PX),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,2,1,PTR_INPUT_OK),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,FRAME_SNAP_PX),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,FRAME_SNAP4),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,FRAME_SNAP4),
        pull_reply(1,1,PULL4_OK,PX4)])
    out=b.presenter_loop(fs,7001,fp,ticks=3,
                         pointer_file=pf)
    raw=open(fp,'rb').read()
    ck('presenter loop paint unchanged repaint pointer exact',
       out['painted']==2 and out['unchanged']==1
       and out['refused']==0 and out['seq']==4
       and out['input_queued']==1
       and out['input_refused']==0
       and out['established'] is False
       and b'seq=4' in raw.split(b'\n')[0]
       and raw.split(b'\n',1)[1]==PX4
       and 'painted=2|unchanged=1|refused=0|'
           'input-queued=1|input-refused=0' in out['lines'][-1])
    # drift: env armed mismatch refuses tick whole, old
    # file kept exact, pointer record queues nothing
    # (svc86 snapshots only, zero svc87 traffic)
    open(pf,'w').write('frame-pointer hwnd=7001 seq=10 '
        'kind=2 x=5 y=6 code=0 flags=1 established=false\n')
    fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
                 shell_reply(1,1,4,SNAP_ARMED)])
    out=b.presenter_loop(fs,7001,fp,ticks=1,pointer_file=pf,
        armed=('S-1-5-21-100-200-300-1002',1,
               'C:\\Users\\mikal'))
    ck('presenter drift refused old kept pointer unqueued',
       out['painted']==0 and out['refused']==1
       and out['input_queued']==0
       and out['input_refused']==1
       and 'armed-record-drift' in out['lines'][0]
       and sent_svcs(fs)==[86,86]
       and open(fp,'rb').read()==raw)
    # stale seq + bad pointer records refuse, file kept
    SURF2=SURF.replace('seq=3','seq=2').replace(
        'checksum=deadbeef','checksum='+PX_SUM)
    FRAME_SNAP2=FRAME_SNAP.replace(SURF,SURF2)
    open(pf,'w').write(
        'frame-pointer hwnd=9999 seq=11 kind=2 x=5 y=6 '
        'code=0 flags=1 established=false\n'
        'garbage established=true\n')
    fs=FakeSock([
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,FRAME_SNAP_PX),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,FRAME_SNAP_PX),
        pull_reply(1,1,PULL_OK,PX),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,FRAME_SNAP2)])
    out=b.presenter_loop(fs,7001,fp,ticks=2,pointer_file=pf)
    ck('presenter stale refused bad pointer unqueued',
       out['painted']==1 and out['refused']==1
       and out['seq']==3 and out['input_queued']==0
       and out['input_refused']==2
       and 'stale-seq' in out['lines'][1]
       and open(fp,'rb').read().split(b'\n',1)[1]==PX)
    # cursor shape: snapshot cursor line parses exact,
    # presenter header carries it, shape-only change
    # rewrites header without pixel pull, routed
    # mouse-leave resets default exact; bad shape/name
    # refuse whole, encode unknown shape None
    CUR_TXT=('cursor hwnd=7001 seq=1 shape=2 name=text')
    SNAP_CUR=FRAME_SNAP_PX.replace(
        SURF.replace('checksum=deadbeef',
                     'checksum='+PX_SUM),
        SURF.replace('checksum=deadbeef',
                     'checksum='+PX_SUM)+'\n'+CUR_TXT)
    SNAP_CUR_WAIT=SNAP_CUR.replace(
        CUR_TXT,'cursor hwnd=7001 seq=2 shape=3 name=wait')
    LEAVE_OK=frame_render('frame-input verb=input',
        'input hwnd=7001 seq=12 kind=5 x=5 y=6 code=0 '
        'flags=0 queued=1',queued=1)
    open(pf,'w').write('')
    fs=FakeSock([
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,SNAP_CUR),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,SNAP_CUR),
        pull_reply(1,1,PULL_OK,PX),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,SNAP_CUR_WAIT),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,2,1,LEAVE_OK)])
    def _leave_after_tick1(line):
        if 'tick=1' in line:
            open(pf,'w').write(
                'frame-pointer hwnd=7001 seq=12 kind=5 '
                'x=5 y=6 code=0 flags=0 '
                'established=false\n')
    out=b.presenter_loop(fs,7001,fp,ticks=2,
                         pointer_file=pf,
                         on_tick=_leave_after_tick1)
    hdr=open(fp,'rb').read().split(b'\n')[0]
    ck('presenter cursor text wait leave-reset exact',
       out['painted']==1 and out['unchanged']==1
       and out['input_queued']==1
       and out['cursor']=='default'
       and out['cursor_changes']==3
       and b'cursor=default' in hdr
       and 'cursor=default' in out['lines'][-1])
    fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
                 frame_reply(1,4,1,SNAP_CUR)])
    out=b.frame_surfaces_from_seat(fs)
    ck('frame surfaces cursor line exact',
       out['cursors']==[{'hwnd':7001,'seq':1,'shape':2,
                         'name':'text'}]
       and any(l.startswith('cursor|hwnd:7001|seq=1|'
                            'shape=2|name=text')
               for l in out['lines']))
    fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
                 frame_reply(1,4,1,SNAP_CUR.replace(
                     'name=text','name=banana'))])
    try: b.frame_surfaces_from_seat(fs)
    except ValueError as e:
        ck('frame cursor bad name refused whole',
           str(e)=='refused seat-bad-frame-snapshot')
    else: ck('frame cursor bad name refused whole',False)
    ck('cursor encode unknown shape none',
       b.encode_frame_cursor_request(SID,1,1,7001,99)
           is None
       and b.encode_frame_cursor_request(SID,1,1,7001,2)
           is not None)
    # key release-all kind=6 + keys-down snapshot line:
    # parse exact sorted/extended, bad count/unsorted
    # refuse whole, kind=6 routes, bad shape encodes
    # None, frame-key kind=6 record routes presenter
    SNAP_KEYS=SNAP_CUR.replace(CUR_TXT,
        'keys-down hwnd=7001 count=2 codes=38e,160')
    fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
                 frame_reply(1,4,1,SNAP_KEYS)])
    out=b.frame_surfaces_from_seat(fs)
    ck('frame surfaces keys-down line exact',
       out['keys_down']==[{'hwnd':7001,'count':2,
                           'codes':'38e,160'}]
       and any(l.startswith('keys-down|hwnd:7001|'
                            'count=2|codes=38e,160')
               for l in out['lines']))
    for bad_keys in ('keys-down hwnd=7001 count=3 '
                     'codes=38e,160',
                     'keys-down hwnd=7001 count=2 '
                     'codes=160,38e',
                     'keys-down hwnd=7001 count=1 '
                     'codes=999'):
        fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
                     frame_reply(1,4,1,SNAP_KEYS.replace(
                         'keys-down hwnd=7001 count=2 '
                         'codes=38e,160',bad_keys))])
        try: b.frame_surfaces_from_seat(fs)
        except ValueError as e:
            ck('frame keys-down bad refused whole',
               str(e)=='refused seat-bad-frame-snapshot')
        else: ck('frame keys-down bad refused whole',False)
    REL_OK=frame_render('frame-input verb=input',
        'input hwnd=7001 seq=31 kind=6 x=0 y=0 code=0 '
        'flags=0 queued=1',queued=1)
    fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
                 frame_reply(1,2,1,REL_OK)])
    out=b.route_frame_input_to_seat(fs,7001,31,6,0,0,0,0)
    ck('key release-all kind6 routes exact',
       out['queued']==1
       and 'kind=6' in out['lines'][0]
       and b.encode_frame_input_request(
           SID,1,32,7001,6,0,0,1,0) is None
       and b.encode_frame_input_request(
           SID,1,32,7001,6,0,0,0,0) is not None)
    # button release-all kind=7 + buttons-down snapshot
    # line: parse exact sorted, bad count/unsorted/
    # oversize code refuse whole, kind=7 routes, bad
    # shape encodes None
    SNAP_BTN=SNAP_CUR.replace(CUR_TXT,
        'buttons-down hwnd=7001 count=2 codes=0,4')
    fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
                 frame_reply(1,4,1,SNAP_BTN)])
    out=b.frame_surfaces_from_seat(fs)
    ck('frame surfaces buttons-down line exact',
       out['buttons_down']==[{'hwnd':7001,'count':2,
                              'codes':'0,4'}]
       and any(l.startswith('buttons-down|hwnd:7001|'
                            'count=2|codes=0,4')
               for l in out['lines']))
    for bad_btn in ('buttons-down hwnd=7001 count=3 '
                    'codes=0,4',
                    'buttons-down hwnd=7001 count=2 '
                    'codes=4,0',
                    'buttons-down hwnd=7001 count=1 '
                    'codes=5'):
        fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
                     frame_reply(1,4,1,SNAP_BTN.replace(
                         'buttons-down hwnd=7001 count=2 '
                         'codes=0,4',bad_btn))])
        try: b.frame_surfaces_from_seat(fs)
        except ValueError as e:
            ck('frame buttons-down bad refused whole',
               str(e)=='refused seat-bad-frame-snapshot')
        else: ck('frame buttons-down bad refused whole',
                 False)
    BREL_OK=frame_render('frame-input verb=input',
        'input hwnd=7001 seq=32 kind=7 x=0 y=0 code=0 '
        'flags=0 queued=1',queued=1)
    fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
                 frame_reply(1,2,1,BREL_OK)])
    out=b.route_frame_input_to_seat(fs,7001,32,7,0,0,0,0)
    ck('button release-all kind7 routes exact',
       out['queued']==1
       and 'kind=7' in out['lines'][0]
       and b.encode_frame_input_request(
           SID,1,33,7001,7,5,0,0,0) is None
       and b.encode_frame_input_request(
           SID,1,33,7001,7,0,0,0,0) is not None)
    # key repeat flag 16: down|repeat routes exact,
    # repeat+up / unknown bit encode None
    REP_OK=frame_render('frame-input verb=input',
        'input hwnd=7001 seq=33 kind=4 x=0 y=0 code=65 '
        'flags=17 queued=1',queued=1)
    fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
                 frame_reply(1,2,1,REP_OK)])
    out=b.route_frame_input_to_seat(fs,7001,33,4,0,0,65,17)
    ck('key repeat flags17 routes exact',
       out['queued']==1
       and 'kind=4' in out['lines'][0]
       and b.encode_frame_input_request(
           SID,1,34,7001,4,0,0,65,18) is None
       and b.encode_frame_input_request(
           SID,1,34,7001,4,0,0,65,17) is not None
       and b.encode_frame_input_request(
           SID,1,34,7001,4,0,0,65,33) is None)
    # char-text kind 8: scalar routes exact,
    # surrogate/control/flags encode None
    CHAR_OK=frame_render('frame-input verb=input',
        'input hwnd=7001 seq=35 kind=8 x=0 y=0 code=233 '
        'flags=0 queued=1',queued=1)
    fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
                 frame_reply(1,2,1,CHAR_OK)])
    out=b.route_frame_input_to_seat(fs,7001,35,8,0,0,233,0)
    ck('char-text kind8 routes exact',
       out['queued']==1
       and 'kind=8' in out['lines'][0]
       and b.encode_frame_input_request(
           SID,1,36,7001,8,0,0,0xd800,0) is None
       and b.encode_frame_input_request(
           SID,1,36,7001,8,0,0,9,0) is None
       and b.encode_frame_input_request(
           SID,1,36,7001,8,0,0,128512,0) is not None
       and b.encode_frame_input_request(
           SID,1,36,7001,8,0,0,233,1) is None)
    # focus-request kind 9: routes exact, bad
    # code/flags/hwnd0 encode None
    FOC_OK=frame_render('frame-input verb=input',
        'input hwnd=7002 seq=36 kind=9 x=0 y=0 code=0 '
        'flags=0 queued=1',queued=1)
    fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
                 frame_reply(1,2,1,FOC_OK)])
    out=b.route_frame_input_to_seat(fs,7002,36,9,0,0,0,0)
    ck('focus-request kind9 routes exact',
       out['queued']==1
       and 'kind=9' in out['lines'][0]
       and b.encode_frame_input_request(
           SID,1,37,7002,9,0,0,1,0) is None
       and b.encode_frame_input_request(
           SID,1,37,7002,9,0,0,0,1) is None
       and b.encode_frame_input_request(
           SID,1,37,0,9,0,0,0,0) is None
       and b._KEY_LINE.match(
           'frame-key hwnd=7002 seq=36 kind=9 x=0 y=0 '
           'code=0 flags=0 established=false'))
    # close-request kind 10: routes exact, bad
    # code/flags/hwnd0 encode None
    CLS_OK=frame_render('frame-input verb=input',
        'input hwnd=7002 seq=37 kind=10 x=0 y=0 code=0 '
        'flags=0 queued=1',queued=1)
    fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
                 frame_reply(1,2,1,CLS_OK)])
    out=b.route_frame_input_to_seat(fs,7002,37,10,0,0,0,0)
    ck('close-request kind10 routes exact',
       out['queued']==1
       and 'kind=10' in out['lines'][0]
       and b.encode_frame_input_request(
           SID,1,38,7002,10,0,0,1,0) is None
       and b.encode_frame_input_request(
           SID,1,38,7002,10,0,0,0,1) is None
       and b.encode_frame_input_request(
           SID,1,38,0,10,0,0,0,0) is None
       and b._KEY_LINE.match(
           'frame-key hwnd=7002 seq=37 kind=10 x=0 y=0 '
           'code=0 flags=0 established=false'))
    # resize-request kind 11: routes exact x=w y=h,
    # bad size/code/flags/hwnd0 encode None, key
    # record grammar carries size exact
    RSZ_OK=frame_render('frame-input verb=input',
        'input hwnd=7002 seq=38 kind=11 x=800 y=600 '
        'code=0 flags=0 queued=1',queued=1)
    fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
                 frame_reply(1,2,1,RSZ_OK)])
    out=b.route_frame_input_to_seat(fs,7002,38,11,800,600,0,0)
    ck('resize-request kind11 routes exact',
       out['queued']==1
       and 'kind=11' in out['lines'][0]
       and b.encode_frame_input_request(
           SID,1,39,7002,11,0,600,0,0) is None
       and b.encode_frame_input_request(
           SID,1,39,7002,11,8193,600,0,0) is None
       and b.encode_frame_input_request(
           SID,1,39,7002,11,800,600,1,0) is None
       and b.encode_frame_input_request(
           SID,1,39,0,11,800,600,0,0) is None
       and b._KEY_LINE.match(
           'frame-key hwnd=7002 seq=38 kind=11 x=800 '
           'y=600 code=0 flags=0 established=false'))
    # maximize/unmaximize-request kind 12/13:
    # routes exact, bad x/code/flags/hwnd0 encode
    # None, key record grammar exact
    MX_OK=frame_render('frame-input verb=input',
        'input hwnd=7002 seq=40 kind=12 x=0 y=0 '
        'code=0 flags=0 queued=1',queued=1)
    fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
                 frame_reply(1,2,1,MX_OK)])
    out=b.route_frame_input_to_seat(fs,7002,40,12,0,0,0,0)
    ck('maximize-request kind12 routes exact',
       out['queued']==1
       and 'kind=12' in out['lines'][0]
       and b.encode_frame_input_request(
           SID,1,41,7002,12,1,0,0,0) is None
       and b.encode_frame_input_request(
           SID,1,41,7002,13,0,0,1,0) is None
       and b.encode_frame_input_request(
           SID,1,41,7002,13,0,0,0,1) is None
       and b.encode_frame_input_request(
           SID,1,41,0,13,0,0,0,0) is None
       and b._KEY_LINE.match(
           'frame-key hwnd=7002 seq=42 kind=13 x=0 '
           'y=0 code=0 flags=0 established=false'))
    # fullscreen/unfullscreen kind 14/15 exact
    FS_OK=frame_render('frame-input verb=input',
        'input hwnd=7002 seq=43 kind=14 x=0 y=0 '
        'code=0 flags=0 queued=1',queued=1)
    fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
                 frame_reply(1,2,1,FS_OK)])
    out=b.route_frame_input_to_seat(fs,7002,43,14,0,0,0,0)
    ck('fullscreen-request kind14 routes exact',
       out['queued']==1
       and 'kind=14' in out['lines'][0]
       and b.encode_frame_input_request(
           SID,1,44,7002,14,0,1,0,0) is None
       and b.encode_frame_input_request(
           SID,1,44,7002,15,0,0,0,1) is None
       and b.encode_frame_input_request(
           SID,1,44,0,15,0,0,0,0) is None
       and b._KEY_LINE.match(
           'frame-key hwnd=7002 seq=45 kind=15 x=0 '
           'y=0 code=0 flags=0 established=false'))
    try: b.presenter_loop(fs,7001,fp,ticks=0)
    except ValueError as e:
        ck('presenter bad ticks refused', 'bad-ticks' in str(e))
    else: ck('presenter bad ticks refused',False)
    # keyboard hop: frame-key kind=4 records route into
    # svc87 queue under same binding; bad VK/flags/hwnd/
    # marker records queue nothing, count refused exact
    kf=os.path.join(d,'key.txt')
    KEY_OK=frame_render('frame-input verb=input',
        'input hwnd=7001 seq=21 kind=4 x=0 y=0 code=65 '
        'flags=1 queued=1',queued=1)
    open(kf,'w').write(
        'frame-key hwnd=7001 seq=21 kind=4 x=0 y=0 '
        'code=65 flags=1 established=false\n'
        'frame-key hwnd=7001 seq=22 kind=4 x=0 y=0 '
        'code=0 flags=1 established=false\n'
        'frame-key hwnd=7001 seq=23 kind=4 x=0 y=0 '
        'code=65 flags=3 established=false\n'
        'frame-key hwnd=9999 seq=24 kind=4 x=0 y=0 '
        'code=65 flags=2 established=false\n'
        'frame-key hwnd=7001 seq=25 kind=4 x=0 y=0 '
        'code=65 flags=2 established=true\n')
    fs=FakeSock([
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,FRAME_SNAP_PX),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,FRAME_SNAP_PX),
        pull_reply(1,1,PULL_OK,PX),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,2,1,KEY_OK)])
    out=b.presenter_loop(fs,7001,fp,ticks=1,key_file=kf)
    ck('presenter key queued bad-key unqueued exact',
       out['input_queued']==1
       and out['input_refused']==4
       and 'input-queued=1|input-refused=4' in out['lines'][0]
       and sent_svcs(fs)==[86,87,86,87,87,86,87])
    # key file missing refuses tick input, queues nothing
    fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
                 frame_reply(1,4,1,FRAME_SNAP_PX),
                 shell_reply(1,1,4,SNAP_ARMED),
                 frame_reply(1,4,1,FRAME_SNAP_PX),
                 pull_reply(1,1,PULL_OK,PX)])
    out=b.presenter_loop(fs,7001,fp,ticks=1,
                         key_file=kf+'.missing')
    ck('presenter key-file missing refused exact',
       out['input_queued']==0
       and out['input_refused']==1
       and 'key-file-missing' in out['lines'][0])
    # wheel hop: frame-wheel kind=3 signed delta routes
    # into svc87 queue under same binding (delta rides
    # wire as u32 bits); zero/oversize/hwnd/marker
    # records queue nothing, count refused exact
    wf=os.path.join(d,'wheel.txt')
    WHEEL_OK=frame_render('frame-input verb=input',
        'input hwnd=7001 seq=31 kind=3 x=32 y=24 '
        'code=4294967176 flags=0 queued=1',queued=1)
    open(wf,'w').write(
        'frame-wheel hwnd=7001 seq=31 kind=3 x=32 y=24 '
        'code=-120 flags=0 established=false\n'
        'frame-wheel hwnd=7001 seq=32 kind=3 x=32 y=24 '
        'code=0 flags=0 established=false\n'
        'frame-wheel hwnd=7001 seq=33 kind=3 x=32 y=24 '
        'code=12001 flags=0 established=false\n'
        'frame-wheel hwnd=9999 seq=34 kind=3 x=32 y=24 '
        'code=120 flags=0 established=false\n'
        'frame-wheel hwnd=7001 seq=35 kind=3 x=32 y=24 '
        'code=120 flags=0 established=true\n')
    fs=FakeSock([
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,FRAME_SNAP_PX),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,FRAME_SNAP_PX),
        pull_reply(1,1,PULL_OK,PX),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,2,1,WHEEL_OK)])
    out=b.presenter_loop(fs,7001,fp,ticks=1,wheel_file=wf)
    ck('presenter wheel queued bad-wheel unqueued exact',
       out['input_queued']==1
       and out['input_refused']==4
       and 'input-queued=1|input-refused=4' in out['lines'][0]
       and sent_svcs(fs)==[86,87,86,87,87,86,87])
    fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
                 frame_reply(1,4,1,FRAME_SNAP_PX),
                 shell_reply(1,1,4,SNAP_ARMED),
                 frame_reply(1,4,1,FRAME_SNAP_PX),
                 pull_reply(1,1,PULL_OK,PX)])
    out=b.presenter_loop(fs,7001,fp,ticks=1,
                         wheel_file=wf+'.missing')
    ck('presenter wheel-file missing refused exact',
       out['input_queued']==0
       and out['input_refused']==1
       and 'wheel-file-missing' in out['lines'][0])
    # horizontal wheel: flags=8 routes kind=3 delta
    # positive=right exact; flags=1 record refuses
    # bad-wheel-record, queues nothing
    open(wf,'w').write(
        'frame-wheel hwnd=7001 seq=36 kind=3 x=32 y=24 '
        'code=120 flags=8 established=false\n'
        'frame-wheel hwnd=7001 seq=37 kind=3 x=32 y=24 '
        'code=120 flags=1 established=false\n')
    HWHEEL_OK=frame_render('frame-input verb=input',
        'input hwnd=7001 seq=36 kind=3 x=32 y=24 '
        'code=120 flags=8 queued=1',queued=1)
    fs=FakeSock([
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,FRAME_SNAP_PX),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,FRAME_SNAP_PX),
        pull_reply(1,1,PULL_OK,PX),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,2,1,HWHEEL_OK)])
    out=b.presenter_loop(fs,7001,fp,ticks=1,wheel_file=wf)
    ck('presenter horizontal wheel flags=8 queued exact',
       out['input_queued']==1
       and out['input_refused']==1
       and 'input-queued=1|input-refused=1' in out['lines'][0])
    # XBUTTON2: pointer code=4 routes kind=2 exact;
    # code=5 record refuses, queues nothing
    open(pf,'w').write(
        'frame-pointer hwnd=7001 seq=38 kind=2 x=5 y=6 '
        'code=4 flags=2 established=false\n'
        'frame-pointer hwnd=7001 seq=39 kind=2 x=5 y=6 '
        'code=5 flags=1 established=false\n')
    XBTN_OK=frame_render('frame-input verb=input',
        'input hwnd=7001 seq=38 kind=2 x=5 y=6 '
        'code=4 flags=2 queued=1',queued=1)
    fs=FakeSock([
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,FRAME_SNAP_PX),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,FRAME_SNAP_PX),
        pull_reply(1,1,PULL_OK,PX),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,2,1,XBTN_OK)])
    out=b.presenter_loop(fs,7001,fp,ticks=1,pointer_file=pf)
    ck('presenter XBUTTON2 code=4 queued exact code5 refused',
       out['input_queued']==1
       and out['input_refused']==1
       and 'input-queued=1|input-refused=1' in out['lines'][0])
    # mouse-leave kind=5 routes exact; code=1 refuses
    open(pf,'w').write(
        'frame-pointer hwnd=7001 seq=40 kind=5 x=5 y=6 '
        'code=0 flags=0 established=false\n'
        'frame-pointer hwnd=7001 seq=41 kind=5 x=5 y=6 '
        'code=1 flags=0 established=false\n')
    LEAVE_OK=frame_render('frame-input verb=input',
        'input hwnd=7001 seq=40 kind=5 x=5 y=6 '
        'code=0 flags=0 queued=1',queued=1)
    fs=FakeSock([
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,FRAME_SNAP_PX),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,FRAME_SNAP_PX),
        pull_reply(1,1,PULL_OK,PX),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,2,1,LEAVE_OK)])
    out=b.presenter_loop(fs,7001,fp,ticks=1,pointer_file=pf)
    ck('presenter mouse-leave kind=5 queued exact code1 refused',
       out['input_queued']==1
       and out['input_refused']==1
       and 'input-queued=1|input-refused=1' in out['lines'][0])
    # hover move kind=1 routes exact; seat coalesced
    # reply counts queued, flags=1 refuses whole
    open(pf,'w').write(
        'frame-pointer hwnd=7001 seq=42 kind=1 x=7 y=8 '
        'code=0 flags=0 established=false\n'
        'frame-pointer hwnd=7001 seq=43 kind=1 x=7 y=8 '
        'code=0 flags=1 established=false\n')
    MOVE_OK=frame_render('frame-input verb=input',
        'input-coalesced hwnd=7001 seq=42 kind=1 x=7 y=8 '
        'queued=1',queued=1)
    fs=FakeSock([
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,FRAME_SNAP_PX),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,4,1,FRAME_SNAP_PX),
        pull_reply(1,1,PULL_OK,PX),
        shell_reply(1,1,4,SNAP_ARMED),
        frame_reply(1,2,1,MOVE_OK)])
    out=b.presenter_loop(fs,7001,fp,ticks=1,pointer_file=pf)
    ck('presenter hover move kind=1 coalesced queued flags1 refused',
       out['input_queued']==1
       and out['input_refused']==1
       and 'input-queued=1|input-refused=1' in out['lines'][0])
# sink-side seat fetch: click sink resolves armed tuple from
# svc86 snapshot binding line before gating (same
# snapshot_binding helper as writer/frame paths). Seat armed
# binds exact with no env, env copy must equal seat tuple or
# armed-record-drift whole (no click sent), seat unarmed+env
# drift, incomplete/malformed/torn/marker mismatch refuse
# whole, legacy snapshot = env copy labelled env-fallback.
# Membrane, established=false always.
UNARMED_LINE='shell binding state=unarmed established=false'
SNAP_UNARMED=render('shell verb=snapshot',
                    SNAP_DETAIL+'\n'+UNARMED_LINE,1,4)
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             shell_reply(1,1,4,CLICK_OK)])
out=b.sink_to_seat(tm,'click hwnd:100 route=guest-focus',fs)
ck('sink seat-fetched bound no env sent',
   fs.sent_records()==['snapshot','env|host|1|1|click|hwnd:100']
   and MLB in out
   and 'binding-source|seat established=false' in out
   and out[-1]=='seat|svc86|accepted=1|wins=1|tray=4 '
                 'env=host:1:1 established=false')
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             shell_reply(1,1,4,START_OK)])
out=b.sink_to_seat(tm,'tray-click|tray:start',fs,armed=ARMED)
ck('sink seat-fetched env equal tray sent',
   fs.sent_records()==['snapshot','env|host|1|1|tray-click|tray:start']
   and MLB in out
   and 'binding-source|seat established=false' in out)
# popup dismiss intent reaches the seat (was seat|none:
# sink emitted svc86 dismiss|id, forwarding loop dropped it)
DISMISS_OK=render('shell verb=dismiss',
    'dismiss hwnd:102 route=guest-dismiss grab=1 '
    'dismiss-pending=1',3,4)
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             shell_reply(1,3,4,DISMISS_OK)])
out=b.sink_to_seat(tgm,'dismiss hwnd:102',fs,armed=ARMED)
ck('sink seat dismiss sent',
   fs.sent_records()==['snapshot','env|host|1|1|dismiss|hwnd:102']
   and 'binding-source|seat established=false' in out
   and out[-1]=='seat|svc86|accepted=1|wins=3|tray=4 '
                 'env=host:1:1 established=false')
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             shell_reply(0,3,4,render(
                 'shell refusal: not-grabbed hwnd:102',
                 'shell unchanged',3,4))])
out=b.sink_to_seat(tgm,'dismiss hwnd:102',fs,armed=ARMED)
ck('sink seat dismiss refusal honest',
   fs.sent_records()==['snapshot','env|host|1|1|dismiss|hwnd:102']
   and out[0]=='refused seat-not-grabbed hwnd:102')
fs=FakeSock([shell_reply(1,1,4,SNAP_UNARMED),
             shell_reply(1,1,4,CLICK_OK)])
out=b.sink_to_seat(tm,'click hwnd:100 route=guest-focus',fs)
ck('sink seat unarmed honest unbound sent',
   fs.sent_records()==['snapshot','env|host|1|1|click|hwnd:100']
   and ML in out
   and 'binding-source|seat-unarmed established=false' in out)
for name,snap,armed,click,want in [
  ('env drift',SNAP_ARMED,
   ('S-1-5-21-100-200-300-1002',1,'C:\\Users\\mikal'),
   'click hwnd:100 route=guest-focus',
   'refused armed-record-drift'),
  ('env drift linux click',SNAP_ARMED,
   (SID,1,'C:\\Users\\other'),
   'click linux:-a1- route=kwin-raise',
   'refused armed-record-drift'),
  ('unarmed env drift',SNAP_UNARMED,ARMED,
   'click hwnd:100 route=guest-focus',
   'refused armed-record-drift'),
  ('incomplete',
   render('shell verb=snapshot',SNAP_DETAIL+'\n'
          'shell binding state=armed-record-incomplete '
          'session=1 established=false',1,4),None,
   'click hwnd:100 route=guest-focus',
   'refused armed-record-incomplete'),
  ('malformed binding line',
   render('shell verb=snapshot',SNAP_DETAIL+'\n'
          'shell binding state=armed sid=nope session=1 '
          'profile=x established=false',1,4),None,
   'click hwnd:100 route=guest-focus',
   'refused seat-bad-snapshot'),
  ('torn snapshot',SNAP_ARMED.replace('surface=1','surface=0'),
   None,'click hwnd:100 route=guest-focus',
   'refused seat-bad-snapshot'),
  ('snapshot marker sid mismatch',
   SNAP_ARMED.replace('tip=sid=%s' % SID,
                      'tip=sid=S-1-5-21-100-200-300-1002'),
   None,'click hwnd:100 route=guest-focus',
   'refused sid-mismatch'),
  ('snapshot marker missing',
   SNAP_ARMED.replace('tray tray:profile','tray tray:other'),
   None,'click hwnd:100 route=guest-focus',
   'refused missing-profile-marker')]:
    fs=FakeSock([shell_reply(1,1,4,snap),
                 shell_reply(1,1,4,CLICK_OK)])
    out=b.sink_to_seat(tm,click,fs,armed=armed)
    ck('sink seat fetch '+name+' refused no click',
       out==[want] and fs.sent_records()==['snapshot'])
# state markers mismatching the seat tuple refuse in sink()
# gate, no click sent (snapshot markers themselves match)
tm_other=b.build_state(
    G+['tray-add|tray:identity|sid=%s session=1' % SID,
       'tray-add|tray:profile|C:\\Users\\other',
       'tray-add|tray:start|Start'],KW,True)
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             shell_reply(1,1,4,CLICK_OK)])
out=b.sink_to_seat(tm_other,'click hwnd:100 route=guest-focus',fs)
ck('sink state marker vs seat tuple refused no click',
   out==['refused profile-mismatch']
   and fs.sent_records()==['snapshot'])
# snapshot refusal answer refuses whole, no click sent
fs=FakeSock([shell_reply(0,1,4,render(
    'shell refusal: stale-window hwnd:9','shell unchanged',1,4))])
out=b.sink_to_seat(tm,'click hwnd:100 route=guest-focus',fs)
ck('sink snapshot refusal no click',
   out==['refused seat-snapshot stale-window hwnd:9']
   and fs.sent_records()==['snapshot'])
# CLI --click-seat over real loopback: seat-armed binds with
# no env (rc0, binding-source|seat), env drift rc2 no click
# record reaches the stub (snapshot only on the wire).
import subprocess
def serve_replies(replies,got):
    srv=socket.socket(); srv.setsockopt(
        socket.SOL_SOCKET,socket.SO_REUSEADDR,1)
    srv.bind(('127.0.0.1',0)); srv.listen(1)
    addr='127.0.0.1:%d' % srv.getsockname()[1]
    def run():
        conn,_=srv.accept(); buf=b''
        for reply in replies:
            while len(buf)<8 or len(buf)<8+struct.unpack(
                    '<II',buf[:8])[1]:
                chunk=conn.recv(4096)
                if not chunk: break
                buf+=chunk
            ln=8+struct.unpack('<II',buf[:8])[1]
            got.append(buf[12:ln].decode()); buf=buf[ln:]
            conn.sendall(reply)
        conn.close(); srv.close()
    th=threading.Thread(target=run); th.start()
    return addr,th
with tempfile.TemporaryDirectory() as d:
    sp=os.path.join(d,'state.txt'); open(sp,'w').write(tm)
    got=[]
    addr,th=serve_replies([shell_reply(1,1,4,SNAP_ARMED),
                           shell_reply(1,1,4,CLICK_OK)],got)
    env={k:v for k,v in os.environ.items()
         if not k.startswith('RT_ARMED_')}
    r=subprocess.run([sys.executable,'shell_bridge.py',
                      '--state',sp,'--seat',addr,
                      '--click-seat',
                      'click hwnd:100 route=guest-focus'],
                     capture_output=True,text=True,env=env,
                     cwd=os.path.dirname(
                         os.path.abspath(__file__)))
    th.join(timeout=5)
    ck('sink cli seat-fetched bound rc0', r.returncode==0
       and MLB in r.stdout
       and 'binding-source|seat established=false' in r.stdout
       and got==['snapshot','env|host|1|1|click|hwnd:100'])
    got=[]
    addr,th=serve_replies([shell_reply(1,1,4,SNAP_ARMED)],got)
    env=dict(env,RT_ARMED_SID='S-1-5-21-100-200-300-1002',
             RT_ARMED_SESSION='1',
             RT_ARMED_PROFILE='C:\\Users\\mikal')
    r=subprocess.run([sys.executable,'shell_bridge.py',
                      '--state',sp,'--seat',addr,
                      '--click-seat',
                      'click hwnd:100 route=guest-focus'],
                     capture_output=True,text=True,env=env,
                     cwd=os.path.dirname(
                         os.path.abspath(__file__)))
    th.join(timeout=5)
    ck('sink cli env drift rc2 no click', r.returncode==2
       and r.stdout.strip()=='refused armed-record-drift'
       and got==['snapshot'])
# svc91 association/launch resolver over the seat: host asks,
# seat answer is the only assoc/side truth consumed. Local
# state below deliberately carries a conflicting txt->steam
# assoc; seat stub owns txt->notepad and must win. Nothing
# launches; established=false always.
APPS91=b.catalog.parse_records([
  'app|notepad|Notepad|notepad|-|guest|guest|profile:mikal|save:notepad|1',
  'app|paint|Paint|paint|-|host+guest|guest|profile:mikal|save:paint|1'])
ASSOCS91=[{'id':'notepad','ext':'txt','priority':10,
           'enabled':True,'mime':'text/plain'},
          {'id':'paint','ext':'png','priority':10,
           'enabled':True,'mime':'image/png'},
          {'id':'notepad','ext':'xyz','priority':10,
           'enabled':False,'mime':'text/plain'}]
STUB91=b.AssocResolveStub(ARMED,APPS91,ASSOCS91,True,
                          'profile:mikal')
def assoc_reply(stub,armed=ARMED,filename='note.txt',
                side='auto'):
    payload=b.encode_assoc_request(armed,filename,side)
    return stub.handle_frame(91,payload)
ck('assoc encode bad none',
   b.encode_assoc_request(None,'note.txt') is None
   and b.encode_assoc_request(ARMED,'note.txt','sideways') is None
   and b.encode_assoc_request(ARMED,'a|b.txt') is None
   and b.encode_assoc_request(ARMED,'') is None)
res=b.parse_assoc_result(
    STUB91.handle(b.encode_assoc_request(ARMED,'my note.txt')),
    ARMED,'my note.txt')
ck('assoc stub direct accepted bound',
   res['accepted'] and res['established'] is False
   and res['assoc_line']=='assoc|txt|notepad|text/plain '
       'established=false'
   and res['intent']['side']=='guest'
   and res['intent']['session_id']=='1')
t91=b.build_state(GM,KW,True,catalog_records=CAT,
                  assoc_records=['assoc|steam|txt|99|1|text/plain'])
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             assoc_reply(STUB91,filename='my note.txt')])
out=b.sink_to_seat(t91,'open-file my note.txt',fs)
ck('assoc seat answer wins over local list',
   out[0]=='assoc|txt|notepad|text/plain established=false'
   and out[1].startswith('svc89 launch|notepad|guest|warm-guest|')
   and out[2]==MLB and out[3]=='file|my note.txt'
   and out[-2]=='binding-source|seat established=false'
   and out[-1]=='seat|svc91|accepted=1 established=false'
   and sent_svcs(fs)==[86,91])
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             assoc_reply(STUB91,filename='thing.zzz')])
out=b.sink_to_seat(t91,'open-file thing.zzz',fs)
ck('assoc seat unknown refusal exact',
   out==['refused unknown-extension zzz',MLB]
   and sent_svcs(fs)==[86,91])
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             assoc_reply(STUB91,filename='old.xyz')])
ck('assoc seat disabled refusal exact',
   b.sink_to_seat(t91,'open-file old.xyz',fs)
   ==['refused disabled-extension xyz',MLB])
STUB91_ASLEEP=b.AssocResolveStub(ARMED,APPS91,ASSOCS91,False,
                                 'profile:mikal')
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             assoc_reply(STUB91_ASLEEP)])
ck('assoc guest-only asleep seat refusal',
   b.sink_to_seat(t91,'open-file note.txt',fs)[0]
   .startswith('refused guest-asleep'))
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             assoc_reply(STUB91_ASLEEP,filename='shot.png')])
out=b.sink_to_seat(t91,'open-file shot.png',fs)
ck('assoc demand asleep seat instant host file argv',
   '|paint|host|instant-local|' in out[1]
   and 'auto-host-guest-asleep' in out[1]
   and '--file' in out[4] and 'shot.png' in out[4])
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             assoc_reply(STUB91,side='local')])
ck('assoc explicit local guest-only seat refusal',
   b.sink_to_seat(t91,'open-file note.txt side=local',fs)[0]
   .startswith('refused side-unavailable'))
fs=FakeSock([shell_reply(1,1,4,SNAP_UNARMED)])
out=b.sink_to_seat(t91,'open-file note.txt',fs)
ck('assoc unarmed seat refuses zero svc91',
   out==['refused unarmed-session'] and sent_svcs(fs)==[86])
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED)])
out=b.sink_to_seat(t91,'open-file note.txt',fs,
                   armed=(SID,1,'C:\\Users\\other'))
ck('assoc env drift refuses zero svc91',
   out==['refused armed-record-drift'] and sent_svcs(fs)==[86])
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED)])
out=b.sink_to_seat(tm_other,'open-file note.txt',fs)
ck('assoc state marker mismatch zero svc91',
   out==['refused profile-mismatch'] and sent_svcs(fs)==[86])
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED)])
out=b.sink_to_seat(t91,'open-file note.txt',fs,
                   session={'session_id':2})
ck('assoc session mismatch zero svc91',
   out[0].startswith('refused session-mismatch')
   and sent_svcs(fs)==[86])
# lying/torn svc91 replies refuse whole, no decision consumed
good91=assoc_reply(STUB91)
body91=good91[8:]
lying91=struct.pack('<II',91,len(body91))+body91[:4] \
    +struct.pack('<6I',1,1,1,0,1,
                 struct.unpack('<6I',body91[4:28])[5]) \
    +body91[28:]
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),lying91])
ck('assoc lying established refused',
   b.sink_to_seat(t91,'open-file note.txt',fs)
   ==['refused seat-malformed-reply',MLB])
torn91=good91.replace(b'profile=C:\\Users\\mikal',
                      b'profile=C:\\Users\\other')
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),torn91])
ck('assoc torn bound line refused',
   b.sink_to_seat(t91,'open-file note.txt',fs)
   ==['refused seat-malformed-reply',MLB])
# stub-side gates direct: drift + unarmed answer refusals
res=b.parse_assoc_result(
    STUB91.handle(b.encode_assoc_request(
        (SID,1,'C:\\Users\\other'),'note.txt')),
    (SID,1,'C:\\Users\\other'),'note.txt')
ck('assoc stub drift refusal',
   res['accepted'] is False
   and res['reason']=='armed-record-drift')
STUB91_UNARMED=b.AssocResolveStub(None,APPS91,ASSOCS91,True,
                                  'profile:mikal')
res=b.parse_assoc_result(
    STUB91_UNARMED.handle(
        b.encode_assoc_request(ARMED,'note.txt')),
    ARMED,'note.txt')
ck('assoc stub unarmed refusal',
   res['accepted'] is False
   and res['reason']=='unarmed-session')
# real loopback: svc86 snapshot + svc91 stub answerer e2e
srv=socket.socket(); srv.setsockopt(
    socket.SOL_SOCKET,socket.SO_REUSEADDR,1)
srv.bind(('127.0.0.1',0)); srv.listen(1)
addr='127.0.0.1:%d' % srv.getsockname()[1]
def serve91():
    conn,_=srv.accept(); buf=b''
    for _ in range(2):
        while len(buf)<8 or len(buf)<8+struct.unpack(
                '<II',buf[:8])[1]:
            chunk=conn.recv(4096)
            if not chunk: break
            buf+=chunk
        svc,ln=struct.unpack('<II',buf[:8])
        frame,buf=buf[:8+ln],buf[8+ln:]
        if svc==86:
            conn.sendall(shell_reply(1,1,4,SNAP_ARMED))
        else:
            conn.sendall(STUB91.handle_frame(svc,frame[8:]))
    conn.close(); srv.close()
th=threading.Thread(target=serve91); th.start()
with b.connect_seat(addr) as sock:
    out=b.sink_to_seat(t91,'open-file note.txt',sock)
th.join(timeout=5)
ck('assoc loopback seat e2e',
   out[0]=='assoc|txt|notepad|text/plain established=false'
   and out[-1]=='seat|svc91|accepted=1 established=false')
# svc92 rt-slice placement over the seat: host asks, seat
# answer is the only placement truth consumed. Local state
# below deliberately carries notepad as host-only; seat stub
# owns notepad guest-only + paint managed + calc host-only
# and must win. Nothing launches/copies; established=false.
APPS92=b.catalog.parse_records([
  'app|notepad|Notepad|notepad|-|guest|guest|profile:mikal|save:notepad|1',
  'app|paint|Paint|paint|-|host+guest|guest|profile:mikal|save:paint|1',
  'app|calc|Calc|calc|-|host|host|profile:mikal|save:calc|1',
  'app|orphan|Orphan|orphan|-|guest|guest|profile:mikal|save:orphan|1'])
SLICES92={'notepad':'slice:notepad@catalog','paint':'slice:paint@catalog',
          'calc':'slice:calc@catalog'}
STUB92=b.SlicePlaceStub(ARMED,APPS92,SLICES92,True,'profile:mikal')
def place_reply(stub,armed=ARMED,app_id='notepad',side='auto'):
    return stub.handle_frame(92,b.encode_place_request(armed,app_id,side))
ck('place encode bad none',
   b.encode_place_request(None,'notepad') is None
   and b.encode_place_request(ARMED,'notepad','sideways') is None
   and b.encode_place_request(ARMED,'a|b') is None
   and b.encode_place_request(ARMED,'') is None)
res=b.parse_place_result(
    STUB92.handle(b.encode_place_request(ARMED,'notepad')),
    ARMED,'notepad')
ck('place stub direct guest-warm bound',
   res['accepted'] and res['established'] is False
   and res['placement']=='guest-warm'
   and res['root']=='profile:mikal/save:notepad'
   and res['slice_source']=='slice:notepad@catalog'
   and 'link=junction:notepad->profile:mikal/save:notepad'
       in res['placement_line'])
t92=b.build_state(GM,KW,True,catalog_records=[
  'app|notepad|Notepad|notepad|-|host|host|profile:other|save:other|1'])
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),place_reply(STUB92)])
out=b.sink_to_seat(t92,'place notepad',fs)
ck('place seat answer wins over local list',
   out[0].startswith('svc89 launch|notepad|guest|warm-guest|')
   and out[1].startswith('svc92 place|notepad|guest-warm|guest|')
   and out[2]==MLB
   and out[-2]=='binding-source|seat established=false'
   and out[-1]=='seat|svc92|accepted=1 established=false'
   and sent_svcs(fs)==[86,92])
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             place_reply(STUB92,app_id='calc')])
out=b.sink_to_seat(t92,'place calc',fs)
ck('place host-local symlink one root',
   '|calc|host|instant-local|' in out[0]
   and out[1].startswith('svc92 place|calc|host-local|host|')
   and 'link=symlink:calc->profile:mikal/save:calc' in out[1])
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             place_reply(STUB92,app_id='paint',side='local')])
out=b.sink_to_seat(t92,'place paint side=local',fs)
ck('place managed explicit host',
   '|paint|host|instant-local|' in out[0]
   and out[1].startswith('svc92 place|paint|managed|host|'))
STUB92_ASLEEP=b.SlicePlaceStub(ARMED,APPS92,SLICES92,False,
                               'profile:mikal')
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             place_reply(STUB92_ASLEEP,app_id='paint')])
out=b.sink_to_seat(t92,'place paint',fs)
ck('place managed asleep instant host still managed',
   'auto-host-guest-asleep' in out[0]
   and out[1].startswith('svc92 place|paint|managed|host|'))
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             place_reply(STUB92_ASLEEP)])
ck('place guest-only asleep seat refusal',
   b.sink_to_seat(t92,'place notepad',fs)[0]
   .startswith('refused guest-asleep'))
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             place_reply(STUB92,app_id='orphan')])
ck('place no slice source seat refusal',
   b.sink_to_seat(t92,'place orphan',fs)
   ==['refused no-slice-source orphan',MLB])
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             place_reply(STUB92,app_id='nope')])
ck('place unknown app seat refusal',
   b.sink_to_seat(t92,'place nope',fs)[0]
   .startswith('refused stale-app'))
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             place_reply(STUB92,side='local')])
ck('place explicit local guest-only seat refusal',
   b.sink_to_seat(t92,'place notepad side=local',fs)[0]
   .startswith('refused side-unavailable'))
fs=FakeSock([shell_reply(1,1,4,SNAP_UNARMED)])
out=b.sink_to_seat(t92,'place notepad',fs)
ck('place unarmed seat refuses zero svc92',
   out==['refused unarmed-session'] and sent_svcs(fs)==[86])
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED)])
out=b.sink_to_seat(t92,'place notepad',fs,
                   armed=(SID,1,'C:\\Users\\other'))
ck('place env drift refuses zero svc92',
   out==['refused armed-record-drift'] and sent_svcs(fs)==[86])
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED)])
out=b.sink_to_seat(tm_other,'place notepad',fs)
ck('place state marker mismatch zero svc92',
   out==['refused profile-mismatch'] and sent_svcs(fs)==[86])
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED)])
out=b.sink_to_seat(t92,'place notepad',fs,session={'session_id':2})
ck('place session mismatch zero svc92',
   out[0].startswith('refused session-mismatch')
   and sent_svcs(fs)==[86])
ck('place local sink no local placement',
   b.sink(t92,'place notepad')[0]
   .startswith('refused unknown-click'))
# lying/torn svc92 replies refuse whole, no placement consumed
good92=place_reply(STUB92)
body92=good92[8:]
lying92=struct.pack('<II',92,len(body92))+body92[:4] \
    +struct.pack('<6I',1,1,1,0,1,
                 struct.unpack('<6I',body92[4:28])[5]) \
    +body92[28:]
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),lying92])
ck('place lying established refused',
   b.sink_to_seat(t92,'place notepad',fs)
   ==['refused seat-malformed-reply',MLB])
torn92=good92.replace(b'root=profile:mikal/save:notepad',
                      b'root=profile:other/save:notepad')
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),torn92])
ck('place torn root refused',
   b.sink_to_seat(t92,'place notepad',fs)
   ==['refused seat-malformed-reply',MLB])
torn92=good92.replace(b'|guest-warm|guest|',b'|host-local|guest|')
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),torn92])
ck('place placement side lie refused',
   b.sink_to_seat(t92,'place notepad',fs)
   ==['refused seat-malformed-reply',MLB])
# stub-side gates direct: drift + unarmed answer refusals
res=b.parse_place_result(
    STUB92.handle(b.encode_place_request(
        (SID,1,'C:\\Users\\other'),'notepad')),
    (SID,1,'C:\\Users\\other'),'notepad')
ck('place stub drift refusal',
   res['accepted'] is False
   and res['reason']=='armed-record-drift')
STUB92_UNARMED=b.SlicePlaceStub(None,APPS92,SLICES92,True,
                                'profile:mikal')
res=b.parse_place_result(
    STUB92_UNARMED.handle(b.encode_place_request(ARMED,'notepad')),
    ARMED,'notepad')
ck('place stub unarmed refusal',
   res['accepted'] is False
   and res['reason']=='unarmed-session')
# real loopback: svc86 snapshot + svc92 stub answerer e2e
srv=socket.socket(); srv.setsockopt(
    socket.SOL_SOCKET,socket.SO_REUSEADDR,1)
srv.bind(('127.0.0.1',0)); srv.listen(1)
addr='127.0.0.1:%d' % srv.getsockname()[1]
def serve92():
    conn,_=srv.accept(); buf=b''
    for _ in range(2):
        while len(buf)<8 or len(buf)<8+struct.unpack(
                '<II',buf[:8])[1]:
            chunk=conn.recv(4096)
            if not chunk: break
            buf+=chunk
        svc,ln=struct.unpack('<II',buf[:8])
        frame,buf=buf[:8+ln],buf[8+ln:]
        if svc==86:
            conn.sendall(shell_reply(1,1,4,SNAP_ARMED))
        else:
            conn.sendall(STUB92.handle_frame(svc,frame[8:]))
    conn.close(); srv.close()
th=threading.Thread(target=serve92); th.start()
with b.connect_seat(addr) as sock:
    out=b.sink_to_seat(t92,'place notepad',sock)
th.join(timeout=5)
ck('place loopback seat e2e',
   out[1].startswith('svc92 place|notepad|guest-warm|guest|')
   and out[-1]=='seat|svc92|accepted=1 established=false')
# Classic task-button menu sink (2026-12-24): route
# recomputed from state, linux kwin scripts, guest
# Restore rides svc86 click to modal target, guest
# Minimize/Close emit svc86 task-* intent lines and
# sink_to_seat forwards them under the bound session
# gate exact as click (armed mismatch sends nothing).
GT=['win|hwnd:500|notepad|notes|0|500|-|top|0|-|0|0|-',
    'win|hwnd:501|notepad|Save As|0|501|hwnd:500|owned|1|-|0|0|-',
    'win|hwnd:503|wordpad|doc|0|503|-|top|0|-|0|1|-',
    'win|hwnd:600|notepad|old|0|600|-|top|0|-|0|1|-',
    'win|hwnd:601|notepad|Save|0|601|hwnd:600|owned|1|-|0|0|-',
    'win|hwnd:504|wordpad|max|0|504|-|top|0|-|0|0|-|max:1',
    'tray-add|tray:identity|sid=%s session=1' % SID,
    'tray-add|tray:profile|C:\\Users\\mikal',
    'tray-add|tray:start|Start']
tt=b.build_state(GT,KW,True)
ck('task sink guest minimize intent',
   b.sink(tt,'task minimize hwnd:500 route=guest-minimize modal=hwnd:501')
   == ['task minimize hwnd:500 route=guest-minimize modal=hwnd:501',
       ML, 'svc86 task-minimize|hwnd:500'])
ck('task sink guest close intent',
   b.sink(tt,'task close hwnd:503 route=guest-close')[-1]
   == 'svc86 task-close|hwnd:503')
ck('task sink restore minimized intent modal',
   b.sink(tt,'task restore hwnd:600 route=guest-restore modal=hwnd:601 restore=[hwnd:600]')
   == ['task restore hwnd:600 route=guest-restore modal=hwnd:601 restore=[hwnd:600]',
       ML, 'svc86 task-restore|hwnd:600'])
ck('task sink restore maximized intent',
   b.sink(tt,'task restore hwnd:504 route=guest-restore')
   == ['task restore hwnd:504 route=guest-restore',
       ML, 'svc86 task-restore|hwnd:504'])
ck('task sink route not trusted',
   b.sink(tt,'task close hwnd:500 route=guest-close')
   == ['refused modal-open modal=hwnd:501']
   and b.sink(tt,'task minimize hwnd:503 route=guest-minimize')
   == ['refused already-minimized hwnd:503']
   and b.sink(tt,'task restore hwnd:500 route=guest-restore')
   == ['refused not-restorable hwnd:500']
   and b.sink(tt,'task restore hwnd:999 route=guest-restore')
   == ['refused stale-window hwnd:999']
   and b.sink(tt,'task restore tray:identity route=guest-restore')
   == ['refused stale-window tray:identity']
   and b.sink(tt,'task frobnicate hwnd:504 route=x')
   == ['refused bad-task-action frobnicate']
   and b.sink(tt,'task close hwnd:501 route=guest-close')
   == ['refused not-task-window hwnd:501']
   and b.sink(tt,'task close hwnd:999 route=guest-close')
   == ['refused stale-window hwnd:999']
   and b.sink(tt,'task maximize hwnd:503 route=x')
   == ['refused already-minimized hwnd:503']
   and b.sink(tt,'task maximize hwnd:504 route=x')
   == ['refused already-maximized hwnd:504'])
ck('task sink guest maximize intent',
   b.sink(tt,'task maximize hwnd:500 route=guest-maximize modal=hwnd:501')
   == ['task maximize hwnd:500 route=guest-maximize modal=hwnd:501',
       ML, 'svc86 task-maximize|hwnd:500'])
ck('task sink linux kwin scripts',
   b.sink(tt,'task minimize linux:-a1- route=kwin-minimize')[2]
       == 'kwin-minimize-script'
   and 'w.minimized = true'
       in b.sink(tt,'task minimize linux:-a1- route=kwin-minimize')[3]
   and 'closeWindow()'
       in b.sink(tt,'task close linux:-a1- route=kwin-close')[3]
   and 'workspace.activeWindow = w'
       in b.sink(tt,'task restore linux:-a1- route=kwin-restore')[3]
   and 'setMaximize(true, true)'
       in b.sink(tt,'task maximize linux:-a1- route=kwin-maximize')[3])
TASK_MIN_OK=render('shell verb=task-minimize',
  'task-minimize hwnd:500 route=guest-minimize minimize-pending=1',5,3)
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             shell_reply(1,5,3,TASK_MIN_OK)])
out=b.sink_to_seat(tt,'task minimize hwnd:500 route=guest-minimize modal=hwnd:501',fs)
ck('task seat minimize sent bound',
   fs.sent_records()==['snapshot','env|host|1|1|task-minimize|hwnd:500']
   and 'binding-source|seat established=false' in out
   and out[-1].startswith('seat|svc86|accepted=1'))
TASK_CLOSE_OK=render('shell verb=task-close',
  'task-close hwnd:503 route=guest-close close-pending=1',5,3)
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             shell_reply(1,5,3,TASK_CLOSE_OK)])
out=b.sink_to_seat(tt,'task close hwnd:503 route=guest-close',fs,armed=ARMED)
ck('task seat close sent bound',
   fs.sent_records()==['snapshot','env|host|1|1|task-close|hwnd:503']
   and out[-1].startswith('seat|svc86|accepted=1'))
TASK_MAX_OK=render('shell verb=task-maximize',
  'task-maximize hwnd:500 route=guest-maximize maximize-pending=1',6,3)
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             shell_reply(1,6,3,TASK_MAX_OK)])
out=b.sink_to_seat(tt,'task maximize hwnd:500 route=guest-maximize modal=hwnd:501',fs)
ck('task seat maximize sent bound',
   fs.sent_records()==['snapshot','env|host|1|1|task-maximize|hwnd:500']
   and out[-1].startswith('seat|svc86|accepted=1'))
TASK_RES_OK=render('shell verb=task-restore',
  'task-restore hwnd:504 route=guest-restore task-restore-pending=1',6,3)
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             shell_reply(1,6,3,TASK_RES_OK)])
out=b.sink_to_seat(tt,'task restore hwnd:504 route=guest-restore',fs)
ck('task seat restore sent bound',
   fs.sent_records()==['snapshot','env|host|1|1|task-restore|hwnd:504']
   and 'binding-source|seat established=false' in out
   and out[-1].startswith('seat|svc86|accepted=1'))
ck('snapshot max record field14',
   b.snapshot_records(render('shell verb=snapshot',
     'taskbar groups=wordpad:[hwnd:504] tray=[] wins=1\n'
     'win hwnd:504 group=wordpad title=max focused=1 surface=504 max=1\n'
     'focus-pending count=0 ids=[]',1,0))
   == ['win|hwnd:504|wordpad|max|1|504|-|top|0|-|0|0|-|max:1'])
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED)])
out=b.sink_to_seat(tt,'task close hwnd:503 route=guest-close',fs,
                   armed=('S-1-5-21-100-200-300-1002',1,'C:\\Users\\mikal'))
ck('task seat armed drift sends nothing',
   out==['refused armed-record-drift']
   and fs.sent_records()==['snapshot'])
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED)])
out=b.sink_to_seat(tt,'task close hwnd:500 route=guest-close',fs)
ck('task seat modal-open sends nothing',
   out==['refused modal-open modal=hwnd:501']
   and fs.sent_records()==['snapshot'])
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED)])
out=b.sink_to_seat(tt,'task close linux:-a1- route=kwin-close',fs)
ck('task seat linux close kwin unbound refused',
   fs.sent_records()==['snapshot']
   and out[0]=='refused kwin-unbound')
# Tray right-click context (2026-12-24): sink routes +
# forwards svc86 tray-context under bound gate; marker/
# start/stale refuse whole, nothing sent.
ck('tray context sink', b.sink(tm,'tray-context|tray:net')[-1]=='svc86 tray-context|tray:net')
ck('tray context marker refused', b.sink(tm,'tray-context|tray:identity')==['refused marker-tray tray:identity'])
ck('tray context start refused', b.sink(tm,'tray-context|tray:start')==['refused marker-tray tray:start'])
ck('tray context stale refused', b.sink(tm,'tray-context|tray:nope')[0].startswith('refused stale-tray'))
CTX_OK=render('shell verb=tray-context',
  'tray-context tray:net route=guest-tray pending=1',5,4)
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             shell_reply(1,5,4,CTX_OK)])
out=b.sink_to_seat(tm,'tray-context|tray:net',fs,armed=ARMED)
ck('tray context seat sent bound',
   fs.sent_records()==['snapshot','env|host|1|1|tray-context|tray:net']
   and out[-1].startswith('seat|svc86|accepted=1'))
# Tray double-click (2026-12-24): sink routes +
# forwards svc86 tray-dblclick under bound gate;
# marker/start/stale refuse whole, nothing sent.
ck('tray dblclick sink', b.sink(tm,'tray-dblclick|tray:net')[-1]=='svc86 tray-dblclick|tray:net')
ck('tray dblclick marker refused', b.sink(tm,'tray-dblclick|tray:identity')==['refused marker-tray tray:identity'])
ck('tray dblclick start refused', b.sink(tm,'tray-dblclick|tray:start')==['refused marker-tray tray:start'])
ck('tray dblclick stale refused', b.sink(tm,'tray-dblclick|tray:nope')[0].startswith('refused stale-tray'))
DBL_OK=render('shell verb=tray-dblclick',
  'tray-dblclick tray:net route=guest-tray pending=1',5,4)
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             shell_reply(1,5,4,DBL_OK)])
out=b.sink_to_seat(tm,'tray-dblclick|tray:net',fs,armed=ARMED)
ck('tray dblclick seat sent bound',
   fs.sent_records()==['snapshot','env|host|1|1|tray-dblclick|tray:net']
   and out[-1].startswith('seat|svc86|accepted=1'))
# Tray middle-click (2026-12-24): sink routes +
# forwards svc86 tray-middleclick under bound gate;
# marker/start/stale refuse whole, nothing sent.
ck('tray middleclick sink', b.sink(tm,'tray-middleclick|tray:net')[-1]=='svc86 tray-middleclick|tray:net')
ck('tray middleclick marker refused', b.sink(tm,'tray-middleclick|tray:identity')==['refused marker-tray tray:identity'])
ck('tray middleclick start refused', b.sink(tm,'tray-middleclick|tray:start')==['refused marker-tray tray:start'])
ck('tray middleclick stale refused', b.sink(tm,'tray-middleclick|tray:nope')[0].startswith('refused stale-tray'))
MID_OK=render('shell verb=tray-middleclick',
  'tray-middleclick tray:net route=guest-tray pending=1',5,4)
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             shell_reply(1,5,4,MID_OK)])
out=b.sink_to_seat(tm,'tray-middleclick|tray:net',fs,armed=ARMED)
ck('tray middleclick seat sent bound',
   fs.sent_records()==['snapshot','env|host|1|1|tray-middleclick|tray:net']
   and out[-1].startswith('seat|svc86|accepted=1'))
# Start right-click choose-side (2026-12-24): guest
# choice emits svc86 launch intent + sink_to_seat
# forwards launch|<id>|guest under bound gate; host
# choice stays host (seat|none); marker/bad-side/
# extra-token refuse whole, nothing sent on drift.
ck('launch guest svc86 intent line',
   b.sink(tm,'launch notepad side=guest')[-1]
       == 'svc86 launch|notepad|guest'
   and b.sink(tm,'launch steam')[-1]
       == 'svc86 launch|steam|guest')
ck('launch host no svc86 line',
   not any(x.startswith('svc86 launch|')
           for x in b.sink(tm,'launch notepad side=host')))
ck('launch marker/bad refusals',
   b.sink(tm,'launch tray:identity')
       == ['refused marker-app tray:identity']
   and b.sink(tm,'launch notepad side=bogus')[0]
       == 'refused bad-side bogus'
   and b.sink(tm,'launch notepad side=guest extra')[0]
       .startswith('refused bad-launch-record')
   and b.sink(tm,'launch notepad side=guest side=host')[0]
       .startswith('refused bad-launch-record'))
LAUNCH_OK=render('shell verb=launch',
  'launch notepad side=guest route=guest-launch pending=1',1,4)
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             shell_reply(1,1,4,LAUNCH_OK)])
out=b.sink_to_seat(tm,'launch notepad side=guest',fs,armed=ARMED)
ck('launch guest seat sent bound',
   fs.sent_records()==['snapshot','env|host|1|1|launch|notepad|guest']
   and 'binding-source|seat established=false' in out
   and out[-1].startswith('seat|svc86|accepted=1'))
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED)])
out=b.sink_to_seat(tm,'launch notepad side=host',fs,armed=ARMED)
ck('launch host seat none',
   fs.sent_records()==['snapshot']
   and out[-1]=='seat|none established=false')
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED)])
out=b.sink_to_seat(tm,'launch notepad side=guest',fs,
                   armed=('S-1-5-21-100-200-300-1002',1,'C:\\Users\\mikal'))
ck('launch armed drift sends nothing',
   out==['refused armed-record-drift']
   and fs.sent_records()==['snapshot'])
# Task-button middle-click / Shift-click new instance
# (2026-12-24): guest emits existing svc86 launch
# intent (kind 11, guest registry authority), linux
# rides svc89 explicit host, route recomputed (widget
# app claim never trusted), stale/owned/stale-app
# refuse whole, seat forwarding bound exact.
ck('task new instance guest svc86 launch',
   b.sink(tm,'task-new-instance hwnd:100 route=guest-launch app=explorer')
   == ['task-new-instance hwnd:100 route=guest-launch app=explorer',
       ML, 'svc86 launch|explorer|guest']
   and b.sink(tm,'task-new-instance hwnd:100 route=host-launch app=steam')[-1]
       == 'svc86 launch|explorer|guest')
ck('task new instance refusals',
   b.sink(tm,'task-new-instance hwnd:999 route=guest-launch app=x')
       == ['refused stale-window hwnd:999']
   and b.sink(tt,'task-new-instance hwnd:501 route=guest-launch app=notepad')
       == ['refused not-task-window hwnd:501']
   and b.sink(tm,'task-new-instance linux:-a1- route=host-launch app=dolphin')
       == ['refused stale-app dolphin'])
tni=b.build_state(GM,KW,True,catalog_records=CAT+[
    'app|dolphin|Dolphin|dolphin|-|host|host|profile:mikal|save:dolphin|1'])
ck('task new instance linux host launch',
   b.sink(tni,'task-new-instance linux:-a1- route=host-launch app=dolphin')[0]
       == 'task-new-instance linux:-a1- route=host-launch app=dolphin'
   and b.sink(tni,'task-new-instance linux:-a1- route=host-launch app=dolphin')[2]
       .startswith('svc89 launch|dolphin|host|instant-local|')
   and not any(x.startswith('svc86 launch|')
               for x in b.sink(tni,'task-new-instance linux:-a1- route=host-launch app=dolphin')))
NI_OK=render('shell verb=launch',
  'launch explorer side=guest route=guest-launch pending=1',1,4)
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             shell_reply(1,1,4,NI_OK)])
out=b.sink_to_seat(tm,'task-new-instance hwnd:100 route=guest-launch app=explorer',fs,armed=ARMED)
ck('task new instance seat sent bound',
   fs.sent_records()==['snapshot','env|host|1|1|launch|explorer|guest']
   and 'binding-source|seat established=false' in out
   and out[-1].startswith('seat|svc86|accepted=1'))
# Clock/calendar click (2026-12-24): host-calendar
# toggle exact awake/asleep, no svc86 guest intent,
# bad record shapes refuse whole, seat path sends
# snapshot only and says seat|none exact.
tclk=b.build_state(G,KW,True)
tcla=b.build_state(G,KW,False)
ck('clock click open host-calendar',
   b.sink(tclk,'clock-click route=host-calendar open=1')
   == ['clock-click route=host-calendar open=1',
       'session|unbound binding=unbound established=false',
       'host-calendar'])
ck('clock click close asleep host-calendar',
   b.sink(tcla,'clock-click route=host-calendar open=0')[-1]
   == 'host-calendar'
   and not any(x.startswith('svc86')
               for x in b.sink(
                   tcla,'clock-click route=host-calendar open=0')))
ck('clock bad records refused',
   all(b.sink(tclk,r)[0].startswith(
           'refused bad-clock-record')
       for r in ('clock-click',
                 'clock-click route=host-calendar open=2',
                 'clock-click route=guest-calendar open=1',
                 'clock-click route=host-calendar open=1 x',
                 'clock-click|tray:start',
                 'clock-click open=1 route=host-calendar')))
fs=FakeSock([shell_reply(1,1,4,SNAP)])
out=b.sink_to_seat(tm,'clock-click route=host-calendar open=1',fs)
ck('clock seat none snapshot only',
   fs.sent_records()==['snapshot']
   and out[-1]=='seat|none established=false'
   and 'host-calendar' in out)
# Clock right-click (2026-12-24): host taskbar menu
# toggle + Adjust date/time / Taskbar settings host
# routes exact awake/asleep, no svc86 guest intent,
# bad/marker/mismatched records refuse whole, seat
# path sends snapshot only seat|none.
ck('clock context open host-taskbar-menu',
   b.sink(tclk,'clock-context route=host-taskbar-menu open=1')
   == ['clock-context route=host-taskbar-menu open=1',
       'session|unbound binding=unbound established=false',
       'host-taskbar-menu'])
ck('clock context close asleep host',
   b.sink(tcla,'clock-context route=host-taskbar-menu open=0')[-1]
   == 'host-taskbar-menu'
   and not any(x.startswith('svc86') for x in b.sink(
       tcla,'clock-context route=host-taskbar-menu open=0')))
ck('clock menu adjust host-datetime argv',
   b.sink(tclk,'clock-menu adjust-date-time route=host-datetime')
   == ['clock-menu adjust-date-time route=host-datetime',
       'session|unbound binding=unbound established=false',
       'host-datetime',
       'argv ["systemsettings", "kcm_clock"]']
   and not any(x.startswith('svc86') for x in b.sink(
       tclk,'clock-menu adjust-date-time route=host-datetime')))
ck('clock menu taskbar asleep host surface',
   b.sink(tcla,'clock-menu taskbar-settings route=host-taskbar-settings')[-2:]
   == ['host-taskbar-settings',
       'surface plasmoid-configure '
       'org.rustytree.tasks']
   and not any(x.startswith('argv') for x in b.sink(
       tcla,'clock-menu taskbar-settings '
            'route=host-taskbar-settings'))
   and not any(x.startswith('svc86') for x in b.sink(
       tcla,'clock-menu taskbar-settings route=host-taskbar-settings')))
ck('clock context/menu bad records refused',
   all(b.sink(tclk,r)[0].startswith(
           'refused bad-clock-record')
       for r in ('clock-context',
                 'clock-context route=host-taskbar-menu open=2',
                 'clock-context route=guest-taskbar-menu open=1',
                 'clock-context route=host-taskbar-menu open=1 x',
                 'clock-context|tray:start',
                 'clock-menu adjust-date-time',
                 'clock-menu adjust-date-time route=guest-datetime',
                 'clock-menu adjust-date-time route=host-taskbar-settings',
                 'clock-menu taskbar-settings route=host-taskbar-settings x')))
ck('clock menu marker/bad action refused',
   b.sink(tclk,'clock-menu tray:start route=host-datetime')[0]
       == 'refused marker-clock tray:start'
   and b.sink(tclk,'clock-menu lock-taskbar route=host-datetime')[0]
       == 'refused bad-clock-action lock-taskbar')
fs=FakeSock([shell_reply(1,1,4,SNAP)])
out=b.sink_to_seat(tm,'clock-menu adjust-date-time route=host-datetime',fs)
ck('clock menu seat none argv host side',
   fs.sent_records()==['snapshot']
   and out[-1]=='seat|none established=false'
   and 'host-datetime' in out
   and 'argv ["systemsettings", "kcm_clock"]' in out)
# Taskbar empty-area right-click (2026-12-24):
# toggle host menu, Show the desktop expands to
# existing verbs exact (guest svc86 task-minimize,
# linux KWin minimize script), Taskbar settings host
# token no guest intent, malformed/stale-target/
# marker/unbacked records refuse whole, seat path
# forwards guest minimizes in order / seat|none for
# host-only.
ck('taskbar context open host-taskbar-menu',
   b.sink(tclk,'taskbar-context route=host-taskbar-menu open=1')
   == ['taskbar-context route=host-taskbar-menu open=1',
       'session|unbound binding=unbound established=false',
       'host-taskbar-menu'])
ck('taskbar settings host surface no guest intent',
   b.sink(tcla,'taskbar-menu taskbar-settings route=host-taskbar-settings')
   == ['taskbar-menu taskbar-settings route=host-taskbar-settings',
       'session|unbound binding=unbound established=false',
       'host-taskbar-settings',
       'surface plasmoid-configure '
       'org.rustytree.tasks'])
tbar=b.build_state(
  ['win|hwnd:100|explorer|Home|0|rail:1',
   'win|hwnd:101|notepad|min|0|101|-|top|0|-|0|1'],KW,True)
out=b.sink(tbar,'taskbar-menu show-desktop route=seat-show-desktop '
           'targets=[hwnd:100,linux:-a1-,linux:-b2-]')
ck('taskbar show-desktop expands existing verbs',
   out[0]=='taskbar-menu show-desktop route=seat-show-desktop '
           'targets=[hwnd:100,linux:-a1-,linux:-b2-]'
   and 'svc86 task-minimize|hwnd:100' in out
   and 'svc86 task-minimize|hwnd:101' not in out
   and out.count('kwin-minimize-script')==2
   and sum('w.minimized = true' in x for x in out)==2)
ck('taskbar bad/stale/marker/unbacked refused',
   all(b.sink(tbar,r)[0].startswith(
           'refused bad-taskbar-record')
       for r in ('taskbar-context',
                 'taskbar-context route=host-taskbar-menu open=2',
                 'taskbar-context route=guest-taskbar-menu open=1',
                 'taskbar-context|tray:start',
                 'taskbar-menu show-desktop route=seat-show-desktop '
                 'targets=[hwnd:999]',
                 'taskbar-menu show-desktop route=host-show-desktop '
                 'targets=[hwnd:100,linux:-a1-,linux:-b2-]',
                 'taskbar-menu taskbar-settings '
                 'route=host-taskbar-settings x'))
   and b.sink(tbar,'taskbar-menu tray:start '
              'route=host-taskbar-settings')[0]
       == 'refused marker-taskbar tray:start'
   and all(b.sink(tbar,'taskbar-menu '+a+' route=x')[0]
           == 'refused bad-taskbar-action '+a
           for a in ('cascade-windows','tile-windows',
                     'task-manager')))
ck('taskbar show-desktop none refused',
   b.sink(b.build_state([],[],False),
          'taskbar-menu show-desktop route=seat-show-desktop '
          'targets=[]')[0]
   == 'refused no-windows-to-minimize')
fs=FakeSock([shell_reply(1,1,4,SNAP),shell_reply(1,1,4,SNAP)])
_sd_ran=[]
out=b.sink_to_seat(tm,'taskbar-menu show-desktop '
                   'route=seat-show-desktop '
                   'targets=[hwnd:100,linux:-a1-,linux:-b2-]',fs,
                   kwin=_sd_ran.append)
ck('taskbar show-desktop seat forwards guest minimize',
   fs.sent_records()==['snapshot','env|host|1|1|task-minimize|hwnd:100']
   and len(_sd_ran)==2
   and out[-1].startswith('seat|svc86|accepted=1'))
fs=FakeSock([shell_reply(1,1,4,SNAP)])
out=b.sink_to_seat(tm,'taskbar-menu taskbar-settings '
                   'route=host-taskbar-settings',fs)
ck('taskbar settings seat none surface host side',
   fs.sent_records()==['snapshot']
   and out[-1]=='seat|none established=false'
   and 'host-taskbar-settings' in out
   and 'surface plasmoid-configure '
       'org.rustytree.tasks' in out
   and not any(x.startswith('argv') for x in out))

# seat envelope epoch/LSN (2026-12-24 minimal interop):
# sink allocates host lsn from seat snapshot truth,
# replay refuses at seat, malformed envelope lines
# refuse snapshot whole.
ENV_DETAIL=(SNAP_DETAIL+'\n'+ARMED_LINE
  +'\nshell envelope host epoch=7 lsn=41 established=false'
  +'\nshell envelope guest epoch=3 lsn=9 established=false')
SNAP_ENV=render('shell verb=snapshot',ENV_DETAIL,1,4)
ck('envelope snapshot parse exact',
   b.snapshot_envelope(SNAP_ENV)=={'host':(7,41),'guest':(3,9)}
   and b.snapshot_records(SNAP_ENV)==b.snapshot_records(SNAP))
ck('envelope absent legacy empty',
   b.snapshot_envelope(SNAP)=={})
for name,bad in [
  ('envelope dup origin',SNAP_ENV.replace(
     'shell envelope guest','shell envelope host')),
  ('envelope guest before host',render(
     'shell verb=snapshot',SNAP_DETAIL+'\n'+ARMED_LINE
     +'\nshell envelope guest epoch=3 lsn=9 established=false'
     +'\nshell envelope host epoch=7 lsn=41 established=false',1,4)),
  ('envelope leading zero',SNAP_ENV.replace('epoch=7','epoch=07')),
  ('envelope zero lsn',SNAP_ENV.replace('lsn=41','lsn=0')),
  ('envelope established lie',SNAP_ENV.replace(
     'lsn=41 established=false','lsn=41 established=true'))]:
    try: b.snapshot_records(bad); ck(name+' refused',False)
    except ValueError: ck(name+' refused',True)
ck('envelope record grammar',
   b.envelope_record('host',7,42,'click|hwnd:100')
     =='env|host|7|42|click|hwnd:100'
   and b.envelope_record('host',0,1,'click|x') is None
   and b.envelope_record('host',1,1,'snapshot') is None
   and b.envelope_record('host',1,1,'env|host|1|1|click|x') is None
   and b.envelope_record('bogus',1,1,'click|x') is None)
fs=FakeSock([shell_reply(1,1,4,SNAP_ENV),
             shell_reply(1,1,4,CLICK_OK)])
out=b.sink_to_seat(tm,'click hwnd:100 route=guest-focus',fs,
                   armed=ARMED)
ck('envelope sink allocates next host lsn',
   fs.sent_records()==['snapshot',
                       'env|host|7|42|click|hwnd:100']
   and out[-1]=='seat|svc86|accepted=1|wins=1|tray=4 '
                 'env=host:7:42 established=false')
ref=render('shell refusal: duplicate-lsn host epoch=7 lsn=42',
           'shell unchanged',1,4)
fs=FakeSock([shell_reply(1,1,4,SNAP_ENV),
             shell_reply(0,1,4,ref)])
out=b.sink_to_seat(tm,'click hwnd:100 route=guest-focus',fs,
                   armed=ARMED)
ck('envelope replay refusal honest no success',
   out==['refused seat-duplicate-lsn host epoch=7 lsn=42',MLB])


# Pinned / quick-launch truth (2026-12-24): guest pin
# records ride build_state, snapshot pinned line ->
# pin-add records exact, sink pin/unpin recomputes and
# emits svc86 intent, sink_to_seat forwards enveloped.
tp=b.build_state(GM+['pin-add|steam|1','pin-add|notepad|0'],
                 KW,True,catalog_records=CAT)
ck('pinned state records ride',
   'pin-add|notepad|0' in tp and 'pin-add|steam|1' in tp
   and [e['id'] for e in
        b.plasma_shell.pinned_buttons(
            b.plasma_shell.parse_state(tp))]
       == ['notepad','steam'])
ck('sink unpin svc86 intent',
   b.sink(tp,'unpin notepad')
       == ['unpin notepad',ML,'svc86 unpin|notepad'])
ck('sink pin already refused',
   b.sink(tp,'pin notepad')
       == ['refused already-pinned notepad'])
tp2=b.build_state(GM,KW,True,catalog_records=CAT)
ck('sink pin svc86 intent',
   b.sink(tp2,'pin steam')
       == ['pin steam',ML,'svc86 pin|steam']
   and b.sink(tp2,'pin steam extra')
       == ['refused bad-pin-record pin steam extra']
   and b.sink(tp2,'unpin steam')
       == ['refused not-pinned steam'])
ck('sink pin no markers refused',
   b.sink(tc,'pin steam')
       == ['refused missing-identity-marker'])
# Task-button Pin/Unpin (2026-12-24): sink recomputes
# from the window group, expands to existing svc86
# pin|/unpin| intent; linux window pins guest row.
ck('sink task pin svc86 intent',
   b.sink(tp2,'task pin linux:-a1- route=guest-pin app=dolphin')
       == ['refused stale-app dolphin'])
tp3=b.build_state(GM+['win|hwnd:200|steam|Steam|0|200',
                      'win|hwnd:201|notepad|notes|0|201',
                      'pin-add|notepad|0'],
                  [{'internalId':'{c9}','caption':'notes',
                    'resourceClass':'steam','active':False}],
                  True,catalog_records=CAT)
ck('sink task unpin guest window svc86',
   b.sink(tp3,'task unpin hwnd:201 route=guest-unpin app=notepad')
       == ['task unpin hwnd:201 route=guest-unpin app=notepad',
           ML,'svc86 unpin|notepad'])
ck('sink task pin guest+linux window svc86',
   b.sink(tp3,'task pin hwnd:200 route=guest-pin app=steam')
       == ['task pin hwnd:200 route=guest-pin app=steam',ML,
           'svc86 pin|steam']
   and b.sink(tp3,'task pin linux:-c9- route=guest-pin app=steam')
       == ['task pin linux:-c9- route=guest-pin app=steam',ML,
           'svc86 pin|steam']
   and b.sink(tp3,'task pin hwnd:999 route=guest-pin app=steam')
       == ['refused stale-window hwnd:999'])
SNAP_PIN=SNAP.replace('focus-pending count=0 ids=[]',
    'pinned [notepad@0,steam@2]\n'
    'focus-pending count=1 ids=[unpin:steam]')
ck('snapshot pinned records exact',
   b.snapshot_records(SNAP_PIN)[-2:]
       == ['pin-add|notepad|0','pin-add|steam|2'])
for name,bad in [
  ('snapshot pinned dup id',SNAP_PIN.replace(
     'steam@2','notepad@2')),
  ('snapshot pinned dup order',SNAP_PIN.replace(
     'steam@2','steam@0')),
  ('snapshot pinned out of order',SNAP_PIN.replace(
     'notepad@0,steam@2','steam@2,notepad@0')),
  ('snapshot pinned bad id',SNAP_PIN.replace(
     'notepad@0','Bad@0')),
  ('snapshot pinned leading zero',SNAP_PIN.replace(
     'steam@2','steam@02')),
  ('snapshot pinned dup line',SNAP_PIN.replace(
     'focus-pending','pinned []\nfocus-pending'))]:
    try: b.snapshot_records(bad); ck(name+' refused',False)
    except ValueError: ck(name+' refused',True)
PIN_OK=render('shell verb=unpin',
    'unpin notepad route=guest-unpin pending=1',1,4)
fs=FakeSock([shell_reply(1,1,4,SNAP_PIN),
             shell_reply(1,1,4,PIN_OK)])
out=b.sink_to_seat(tp,'unpin notepad',fs)
ck('sink seat unpin enveloped sent',
   fs.sent_records()==['snapshot',
                       'env|host|1|1|unpin|notepad']
   and out[-1].startswith('seat|svc86|accepted=1'))

# Alt-Tab mru (2026-12-24): writer carries observed
# focus history across publishes, closed drops, corrupt
# prior refuses whole; sink recomputes exact, expands
# to existing svc86-click / kwin raise, seat forwards
# enveloped; stale claim refuses, zero seat traffic.
with tempfile.TemporaryDirectory() as d:
    p = os.path.join(d, 'shell-state.txt')
    b.write_state(p, G, KW, True)
    ck('mru bootstrap focused linux',
       'mru|linux:-a1-\n' in open(p).read())
    kw_off = [dict(k, active=False) for k in KW]
    g_foc = ['win|hwnd:100|explorer|Home|1|rail:1',
             'tray-add|tray:net|Network']
    b.write_state(p, g_foc, kw_off, True)
    ck('mru guest focus heads, prior survivor next',
       'mru|hwnd:100|linux:-a1-\n' in open(p).read())
    kw_b = [dict(k, active=(k['internalId'] == '{b2}'))
            for k in KW]
    b.write_state(p, ['tray-add|tray:net|Network'], kw_b,
                  True)
    ck('mru closed window drops',
       'mru|linux:-b2-|linux:-a1-\n' in open(p).read())
    with open(p, 'w') as f:
        f.write('bogus|x\n')
    try:
        b.write_state(p, G, KW, True)
        ck('mru corrupt prior refused', False)
    except ValueError:
        ck('mru corrupt prior refused',
           open(p).read() == 'bogus|x\n')
ATB = ('win|linux:a|dolphin|Home|0|none\n'
       'win|hwnd:100|notepad|notes|1|100\n'
       'win|hwnd:200|steam|Steam|0|200\n'
       'mru|hwnd:100|linux:a|hwnd:200\n'
       'guest|awake\nestablished=false\n')
ck('alt-tab sink linux kwin raise',
   b.sink(ATB, 'alt-tab steps=1 target=linux:a '
               'route=kwin-raise')[0]
   == 'alt-tab steps=1 target=linux:a route=kwin-raise'
   and any('activeWindow' in l for l in b.sink(
       ATB, 'alt-tab steps=1 target=linux:a '
            'route=kwin-raise')))
ck('alt-tab sink guest svc86-click',
   b.sink(ATB, 'alt-tab steps=2 target=hwnd:200 '
               'route=guest-focus')[-1]
   == 'svc86-click|hwnd:200')
ck('alt-tab sink stale claim refused',
   b.sink(ATB, 'alt-tab steps=1 target=hwnd:200 '
               'route=guest-focus')
   == ['refused bad-alt-tab-record alt-tab steps=1 '
       'target=hwnd:200 route=guest-focus']
   and b.sink(ATB, 'alt-tab steps=01 target=linux:a '
                   'route=kwin-raise')[0].startswith(
       'refused bad-alt-tab-record')
   and b.sink(ATB, 'alt-tab steps=3 target=hwnd:100 '
                   'route=guest-focus')
   == ['refused alt-tab-current hwnd:100'])
CLICK_OK = render('shell verb=click',
                  'click hwnd:200 route=guest-focus '
                  'pending=1', 1, 4)
fs = FakeSock([shell_reply(1, 1, 4, SNAP),
               shell_reply(1, 1, 4, CLICK_OK)])
out = b.sink_to_seat(ATB, 'alt-tab steps=2 '
                     'target=hwnd:200 route=guest-focus',
                     fs)
ck('alt-tab seat enveloped click sent',
   fs.sent_records() == ['snapshot',
                         'env|host|1|1|click|hwnd:200']
   and out[-1].startswith('seat|svc86|accepted=1'))
fs = FakeSock([shell_reply(1, 1, 4, SNAP)])
out = b.sink_to_seat(ATB, 'alt-tab steps=1 '
                     'target=hwnd:200 route=guest-focus',
                     fs)
ck('alt-tab seat stale claim no click sent',
   fs.sent_records() == ['snapshot']
   and out[0].startswith('refused bad-alt-tab-record'))

# Start recent/frequent writer (2026-12-24): bootstrap
# counts running start apps once, still-running never
# recounts, close+reappear recounts and heads, new
# app heads, catalog-shrink drops, corrupt prior
# refuses whole old file untouched.
CATR = ['app|dolphin|Dolphin|dolphin|-|host|host|profile|save|1',
        'app|explorer|Explorer|win-explorer|-|guest|guest|profile|save|1',
        'app|brave|Brave|brave|-|host|host|profile|save|1']
with tempfile.TemporaryDirectory() as d:
    p = os.path.join(d, 'shell-state.txt')
    b.write_state(p, G, KW, True, catalog_records=CATR)
    ck('recent bootstrap running counted once',
       'recent|explorer:1|dolphin:1|brave:1\n'
       in open(p).read())
    b.write_state(p, G, KW, True, catalog_records=CATR)
    ck('recent still-running never recounts',
       'recent|explorer:1|dolphin:1|brave:1\n'
       in open(p).read())
    kw_no_brave = [k for k in KW
                   if k['resourceClass'] != 'brave']
    b.write_state(p, G, kw_no_brave, True,
                  catalog_records=CATR)
    ck('recent closed stays in history',
       'recent|explorer:1|dolphin:1|brave:1\n'
       in open(p).read())
    b.write_state(p, G, KW, True, catalog_records=CATR)
    ck('recent reappear recounts and heads',
       'recent|brave:2|explorer:1|dolphin:1\n'
       in open(p).read())
    b.write_state(p, G, KW, True,
                  catalog_records=CATR[:2])
    ck('recent catalog-shrink drops',
       'recent|explorer:1|dolphin:1\n'
       in open(p).read())
    with open(p, 'w') as f:
        f.write('bogus|x\n')
    try:
        b.write_state(p, G, KW, True,
                      catalog_records=CATR)
        ck('recent corrupt prior refused', False)
    except ValueError:
        ck('recent corrupt prior refused',
           open(p).read() == 'bogus|x\n')
ck('recent no catalog no line',
   'recent|' not in b.build_state(G, KW, True))
ck('recent saturates 9999',
   'recent|dolphin:9999\n' in b.build_state(
       [], KW[:1], True, catalog_records=CATR,
       prior_recent=(('dolphin', 9999),),
       prior_groups=()))
# Frequent paint feed (2026-12-24): the one recent
# line the writer emits is the whole Frequent truth;
# plasma_shell.start_frequent over built state orders
# uses-desc, ties recent, and the Start QML paints it
# (Seat.menuFrequent) hidden during search.
import plasma_shell as _ps
_freq_state = _ps.parse_state(b.build_state(
    [], [], True, catalog_records=CATR,
    prior_recent=(('explorer', 2), ('dolphin', 5),
                  ('brave', 5)),
    prior_groups=()))
ck('frequent writer-state order',
   [e['id'] for e in _ps.start_frequent(_freq_state)]
   == ['dolphin', 'brave', 'explorer']
   and [e['id'] for e in _ps.start_recent(_freq_state)]
   == ['explorer', 'dolphin', 'brave'])
_start_qml = open(os.path.join(
    os.path.dirname(os.path.abspath(__file__)),
    'org.rustytree.start/contents/ui/main.qml')).read()
ck('pinned qml paints seat truth',
   'text: "Pinned"' in _start_qml
   and '? Seat.menuPinned(root.seatState) : []'
       in _start_qml
   and _start_qml.index('text: "Pinned"')
       < _start_qml.index('text: "Recent"'))
ck('frequent qml paints seat truth',
   'text: "Frequent"' in _start_qml
   and '? Seat.menuFrequent(root.seatState) : []'
       in _start_qml)
# All Programs paint feed (2026-12-24): expanded is
# widget-local, so the writer state is unchanged --
# start_all_programs over built state collapses to
# no catalog rows, expands to start_menu exact, and
# the Start QML paints the disclosure row.
ck('all-programs writer-state expand-collapse',
   _ps.start_all_programs(_freq_state)['entries'] == []
   and _ps.start_all_programs(_freq_state)['count'] == 3
   and [e['id'] for e in _ps.start_all_programs(
       _freq_state, True)['entries']]
       == [e['id'] for e in _ps.start_menu(_freq_state)]
   and [e['id'] for e in _ps.start_all_programs(
       _freq_state, False, 'brave')['entries']]
       == ['brave'])
ck('all-programs qml paints seat truth',
   '"All Programs"' in _start_qml
   and 'Seat.menuAllPrograms(root.seatState,' in _start_qml
   and 'root.allPrograms = !root.allPrograms' in _start_qml)


# Drag-reorder task buttons (2026-12-24): sink
# recomputes exact, persist writes task-order seat
# truth into the state file atomic, refusal leaves
# it untouched, writer carries order across
# publishes (closed drops, new paints after),
# seat path forwards task-order env|host
# (2026-12-25 vmci task-order arm).
DRAG = ('task-reorder linux:-b2- index=0 '
        'route=seat-task-order '
        'order=[linux:-b2-,hwnd:100,linux:-a1-]')
with tempfile.TemporaryDirectory() as d:
    p = os.path.join(d, 'shell-state.txt')
    b.write_state(p, G, KW, True)
    ck('task-order bootstrap no line',
       'task-order|' not in open(p).read())
    out = b.persist_task_order(p, DRAG)
    ck('task-order persist accepted lines',
       out[0] == DRAG
       and out[-1] == 'task-order|linux:-b2-|hwnd:100'
                      '|linux:-a1-')
    ck('task-order persisted in state file',
       'task-order|linux:-b2-|hwnd:100|linux:-a1-\n'
       in open(p).read()
       and [x['id'] for x in b.plasma_shell.task_buttons(
           b.plasma_shell.parse_state(open(p).read()))]
       == ['linux:-b2-', 'hwnd:100', 'linux:-a1-'])
    before = open(p).read()
    out = b.persist_task_order(
        p, 'task-reorder linux:-b2- index=1 '
           'route=seat-task-order '
           'order=[linux:-a1-,linux:-b2-,hwnd:100]')
    ck('task-order stale claim refused file untouched',
       out[0].startswith(
           'refused bad-task-order-record')
       and open(p).read() == before)
    out = b.persist_task_order(
        p, 'task-reorder linux:-b2- index=0 '
           'route=seat-task-order '
           'order=[linux:-b2-,hwnd:100,linux:-a1-]')
    ck('task-order own-slot refused file untouched',
       out == ['refused task-order-unchanged linux:-b2-']
       and open(p).read() == before)
    b.write_state(p, G, KW, True)
    ck('task-order writer carries across publish',
       'task-order|linux:-b2-|hwnd:100|linux:-a1-\n'
       in open(p).read())
    kw_no_brave = [k for k in KW
                   if k['resourceClass'] != 'brave']
    b.write_state(p, G, kw_no_brave, True)
    ck('task-order closed window drops',
       'task-order|hwnd:100|linux:-a1-\n'
       in open(p).read())
    b.write_state(p, G, KW, True)
    ck('task-order new window not added to line',
       'task-order|hwnd:100|linux:-a1-\n'
       in open(p).read()
       and [x['id'] for x in b.plasma_shell.task_buttons(
           b.plasma_shell.parse_state(open(p).read()))]
       == ['hwnd:100', 'linux:-a1-', 'linux:-b2-'])
ck('task-order sink bad shapes refused',
   b.sink(ATB, 'task-reorder linux:a index=01 '
               'route=seat-task-order '
               'order=[linux:a]')[0].startswith(
       'refused bad-task-order-record')
   and b.sink(ATB, 'task-reorder hwnd:999 index=0 '
                   'route=seat-task-order '
                   'order=[hwnd:999]') ==
   ['refused stale-window hwnd:999'])
fs = FakeSock([shell_reply(1, 1, 4, SNAP),
               shell_reply(1, 1, 4, render(
                 'shell verb=task-order',
                 'task-order hwnd:200|linux:a|hwnd:100 '
                 'route=guest-task-order '
                 'task-order-pending=1', 1, 4))])
out = b.sink_to_seat(
    ATB, 'task-reorder hwnd:200 index=0 '
         'route=seat-task-order '
         'order=[hwnd:200,linux:a,hwnd:100]', fs)
ck('task-order seat sends order not click',
   fs.sent_records() == ['snapshot',
                         'env|host|1|1|task-order|'
                         'hwnd:200|linux:a|hwnd:100']
   and out[-1].startswith('seat|svc86|accepted=1')
   and 'task-order|hwnd:200|linux:a|hwnd:100' in out)

# Toast click-through (2026-12-24): sink recomputes
# raise-only route, expands existing focus path +
# toast-remove seat line, persist drops the toast-add
# line atomic, refusal leaves file untouched, writer
# merges guest toast records, seat sends svc86-click.
TOAST = ('win|hwnd:100|notepad|notes|1|100\n'
         'win|linux:a|dolphin|Home|0|none\n'
         'toast-add|toast:save|hwnd:100|Saved\n'
         'toast-add|toast:dl|linux:a|Download done\n'
         'guest|awake\nestablished=false\n')
out = b.sink(TOAST, 'toast-click|toast:save')
ck('toast-sink-guest-focus-no-toggle',
   out[0] == 'toast-click|toast:save owner=hwnd:100 '
             'route=guest-focus'
   and 'svc86-click|hwnd:100' in out
   and 'toast-remove|toast:save' in out
   and not any('minimize' in l for l in out))
out = b.sink(TOAST, 'toast-click|toast:dl')
ck('toast-sink-linux-kwin-raise',
   out[0].endswith('route=kwin-raise')
   and 'kwin-raise-script' in out
   and 'toast-remove|toast:dl' in out)
out = b.sink(TOAST, 'toast-dismiss|toast:save')
ck('toast-sink-dismiss-no-raise',
   out[0] == 'toast-dismiss|toast:save route=seat-toast'
   and out[-1] == 'toast-remove|toast:save'
   and not any(l.startswith('svc86') for l in out))
ck('toast-sink-stale-refused',
   b.sink(TOAST, 'toast-click|toast:x')
   == ['refused stale-toast toast:x']
   and b.sink(TOAST, 'toast-dismiss|toast:x')
   == ['refused stale-toast toast:x'])
ck('toast-writer-merges-guest-record',
   'toast-add|toast:save|hwnd:100|Saved' in b.build_state(
       ['win|hwnd:100|notepad|notes|1|100',
        'toast-add|toast:save|hwnd:100|Saved'], [], True))
with tempfile.TemporaryDirectory() as d:
    p = os.path.join(d, 'shell-state.txt')
    open(p, 'w').write(TOAST)
    out = b.persist_toast_remove(p, 'toast-click|toast:save')
    ck('toast-click-persist-removes',
       'svc86-click|hwnd:100' in out
       and 'toast:save' not in open(p).read()
       and 'toast:dl' in open(p).read())
    before = open(p).read()
    out = b.persist_toast_remove(p, 'toast-click|toast:save')
    ck('toast-stale-persist-file-untouched',
       out == ['refused stale-toast toast:save']
       and open(p).read() == before)
    out = b.persist_toast_remove(p, 'toast-dismiss|toast:dl')
    ck('toast-dismiss-persist-removes',
       out[-1] == 'toast-remove|toast:dl'
       and 'toast-add' not in open(p).read())
# Toast-remove crosses the vmci seat (2026-12-25 weave):
# sink_to_seat forwards the toast-remove line env|host
# in sink order (svc86 seat accepts that host verb
# exact; dropping it resurrected the toast next
# snapshot publish, nested dispatch precedent).
TOAST_RM_OK = render('shell verb=toast-remove',
  'toast-removed toast:save toasts=0', 1, 4)
fs = FakeSock([shell_reply(1, 1, 4, SNAP),
               shell_reply(1, 1, 4, CLICK_OK),
               shell_reply(1, 1, 4, TOAST_RM_OK)])
out = b.sink_to_seat(TOAST, 'toast-click|toast:save', fs)
ck('toast-seat-sends-click-then-remove',
   fs.sent_records() == ['snapshot',
                         'env|host|1|1|click|hwnd:100',
                         'env|host|1|2|toast-remove|toast:save']
   and out[-1].startswith('seat|svc86|accepted=1')
   and 'env=host:1:2' in out[-1])
fs = FakeSock([shell_reply(1, 1, 4, SNAP),
               shell_reply(1, 1, 4, TOAST_RM_OK)])
out = b.sink_to_seat(TOAST, 'toast-dismiss|toast:save', fs)
ck('toast-seat-dismiss-sends-remove-only',
   fs.sent_records() == ['snapshot',
                         'env|host|1|1|toast-remove|toast:save']
   and out[-1].startswith('seat|svc86|accepted=1'))
ran = []
fs = FakeSock([shell_reply(1, 1, 4, SNAP),
               shell_reply(1, 1, 4, render(
                 'shell verb=toast-remove',
                 'toast-removed toast:dl toasts=1', 1, 4))])
out = b.sink_to_seat(TOAST, 'toast-click|toast:dl', fs,
                     kwin=ran.append)
ck('toast-seat-linux-raise-then-remove',
   len(ran) == 1 and 'activeWindow' in ran[0]
   and fs.sent_records() == ['snapshot',
                             'env|host|1|1|toast-remove|toast:dl']
   and 'kwin|executed=1 established=false' in out
   and out[-1].startswith('seat|svc86|accepted=1'))
fs = FakeSock([shell_reply(1, 1, 4, SNAP)])
out = b.sink_to_seat(TOAST, 'toast-click|toast:dl', fs)
ck('toast-seat-linux-unbound-remove-unsent',
   fs.sent_records() == ['snapshot']
   and out[0] == 'refused kwin-unbound')
fs = FakeSock([shell_reply(1, 1, 4, SNAP),
               shell_reply(0, 1, 4, render(
                 'shell refusal: stale-toast toast:save',
                 'shell unchanged', 1, 4))])
out = b.sink_to_seat(TOAST, 'toast-dismiss|toast:save', fs)
ck('toast-seat-stale-remove-refused-no-success',
   out[0] == 'refused seat-stale-toast toast:save'
   and not any(l.startswith('seat|svc86') for l in out))

# sink_to_seat forwards the task-order line env|host
# when it names a hwnd: id (vmci-seat task-order arm
# queues it for the guest face; dropping it left the
# order host-file-only, nested dispatch precedent).
# Linux-only order is host paint: seat|none, no send.
ORDER_OK = render('shell verb=task-order',
  'task-order hwnd:200|linux:a|hwnd:100 '
  'route=guest-task-order task-order-pending=1', 1, 4)
fs = FakeSock([shell_reply(1, 1, 4, SNAP),
               shell_reply(1, 1, 4, ORDER_OK)])
out = b.sink_to_seat(
    ATB, 'task-reorder hwnd:200 index=0 '
         'route=seat-task-order '
         'order=[hwnd:200,linux:a,hwnd:100]', fs)
ck('task-order-seat-sends-order',
   fs.sent_records() == ['snapshot',
                         'env|host|1|1|task-order|'
                         'hwnd:200|linux:a|hwnd:100']
   and out[-1].startswith('seat|svc86|accepted=1')
   and 'env=host:1:1' in out[-1])
LIN_ONLY = ('win|linux:a|dolphin|Home|0|none\n'
            'win|linux:b|brave|Web|0|none\n'
            'guest|awake\nestablished=false\n')
fs = FakeSock([shell_reply(1, 1, 4, SNAP)])
out = b.sink_to_seat(
    LIN_ONLY, 'task-reorder linux:b index=0 '
              'route=seat-task-order '
              'order=[linux:b,linux:a]', fs)
ck('task-order-seat-linux-only-none',
   fs.sent_records() == ['snapshot']
   and out[-1] == 'seat|none established=false')
fs = FakeSock([shell_reply(1, 1, 4, SNAP),
               shell_reply(0, 1, 4, render(
                 'shell refusal: stale-window hwnd:200',
                 'shell unchanged', 1, 4))])
out = b.sink_to_seat(
    ATB, 'task-reorder hwnd:200 index=0 '
         'route=seat-task-order '
         'order=[hwnd:200,linux:a,hwnd:100]', fs)
ck('task-order-seat-stale-refused-no-success',
   out[0] == 'refused seat-stale-window hwnd:200'
   and not any(l.startswith('seat|svc86') for l in out))


# svc89 route-badge writer (2026-12-24): presenter
# lines in guest_records paint into state, catalog
# shrink/side-withdrawn clears that badge only,
# malformed/duplicate refuses whole (old file kept),
# sink dispatch of the badged side is would-run only.
RB_G = GM + ['route-badge|notepad|host|instant-local',
             'route-badge|steam|guest|warm-guest']
rb_t = b.build_state(RB_G, [], True, catalog_records=CAT)
rb_s = b.plasma_shell.parse_state(rb_t)
ck('route-badge writer paints',
   'route-badge|notepad|host|instant-local' in rb_t
   and {e['id']: e['route_badge']
        for e in b.plasma_shell.start_menu(rb_s)}
   == {'notepad': 'host', 'steam': 'guest'})
ck('route-badge shrink clears paint',
   'route-badge|steam' not in b.build_state(
       RB_G, [], True, catalog_records=CAT[:1])
   and 'route-badge|notepad|host|instant-local'
   in b.build_state(RB_G, [], True,
                    catalog_records=CAT[:1]))
for name, bad in [('malformed', 'route-badge|notepad|host'),
                  ('wrong-mode',
                   'route-badge|notepad|host|warm-guest'),
                  ('duplicate',
                   'route-badge|notepad|guest|warm-guest')]:
    try:
        b.build_state(RB_G + [bad], [], True,
                      catalog_records=CAT)
        ck('route-badge refuse ' + name, False)
    except ValueError:
        ck('route-badge refuse ' + name, True)
rb_out = b.sink(rb_t, 'launch notepad side=host')
ck('route-badge dispatch would-run only',
   rb_out[0].startswith('svc89 launch|notepad|host|')
   and rb_out[2].startswith('argv ["rt-host-launch"')
   and not any(x.startswith('svc86 launch')
               for x in rb_out))

# KWin executor on sink_to_seat (2026-12-25 weave): linux
# script pairs execute via kwin= in sink line order beside
# guest sends; unbound/drift/executor refusal fail closed,
# no silent seat|none drop (nested dispatch precedent).
ran=[]
fs=FakeSock([shell_reply(1,1,4,SNAP)])
out=b.sink_to_seat(tm,'click linux:-b2- route=kwin-raise',fs,
                   kwin=ran.append)
ck('kwin seat linux raise executed',
   fs.sent_records()==['snapshot'] and len(ran)==1
   and "'-b2-'" in ran[0] and 'activeWindow' in ran[0]
   and 'kwin|executed=1 established=false' in out
   and out[-1]=='seat|none established=false')
ran=[]
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED)])
out=b.sink_to_seat(tt,'task close linux:-a1- route=kwin-close',
                   fs,kwin=ran.append)
ck('kwin seat linux close executed bound',
   fs.sent_records()==['snapshot'] and len(ran)==1
   and 'closeWindow' in ran[0]
   and 'binding-source|seat established=false' in out)
# show-desktop mixed: guest minimize sent, both linux
# minimize scripts executed, order guest-then-scripts exact
# as sink emitted; unbound refuses whole, guest not sent.
MIN_OK=render('shell verb=task-minimize',
  'task-minimize hwnd:100 route=guest-minimize pending=1',1,4)
ran=[]
fs=FakeSock([shell_reply(1,1,4,SNAP),shell_reply(1,1,4,MIN_OK)])
out=b.sink_to_seat(tbar,'taskbar-menu show-desktop '
  'route=seat-show-desktop '
  'targets=[hwnd:100,linux:-a1-,linux:-b2-]',fs,
  kwin=ran.append)
ck('kwin seat show-desktop mixed lands both arms',
   fs.sent_records()==['snapshot',
     'env|host|1|1|task-minimize|hwnd:100']
   and len(ran)==2 and "'-a1-'" in ran[0]
   and "'-b2-'" in ran[1]
   and 'kwin|executed=2 established=false' in out
   and out[-1].startswith('seat|svc86|accepted=1'))
fs=FakeSock([shell_reply(1,1,4,SNAP)])
out=b.sink_to_seat(tbar,'taskbar-menu show-desktop '
  'route=seat-show-desktop '
  'targets=[hwnd:100,linux:-a1-,linux:-b2-]',fs)
ck('kwin seat show-desktop unbound sends nothing',
   fs.sent_records()==['snapshot']
   and out[0]=='refused kwin-unbound')
# drifted body / unknown marker refuse whole, executor
# never handed drift; non-callable executor refuses before
# any seat traffic; executor refusal labelled.
for bad in (['kwin-raise-script','evil()'],
            ['kwin-raise-script',
             b.weston_nest.KWIN_RAISE_SCRIPT % '{a1}'],
            ['kwin-bogus-script','x'],
            ['kwin-close-script']):
    try:
        b.kwin_scripts(bad); ck('kwin drift refused',False)
    except ValueError as e:
        ck('kwin drift refused',
           str(e).startswith('kwin-script-drift'))
fs=FakeSock([])
out=b.sink_to_seat(tm,'click linux:-b2- route=kwin-raise',fs,
                   kwin='nope')
ck('kwin executor drift no traffic',
   out==['refused kwin-drift'] and fs.sent_records()==[])
def boom(_s): raise RuntimeError('kwin down')
fs=FakeSock([shell_reply(1,1,4,SNAP)])
out=b.sink_to_seat(tm,'click linux:-b2- route=kwin-raise',fs,
                   kwin=boom)
ck('kwin executor refusal labelled',
   out[0]=='refused kwin-executor'
   and fs.sent_records()==['snapshot'])

# Real KWin executor construction (2026-12-25 weave):
# make_kwin_executor load/run/unload over session bus via
# busctl (gdbus fallback), fail closed plain reason, CLI
# --click-seat wires it (linux click no longer kwin-unbound
# rc2-with-no-reason; no session bus = kwin-executor rc2).
def kwin_fake(replies, calls, bodies=None):
    def run(argv):
        calls.append(argv)
        method=argv[6] if argv[0].endswith('busctl') else argv[8]
        if bodies is not None and method.rsplit('.',1)[-1]=='loadScript':
            path=[a.strip("'") for a in argv
                  if 'rustytree-kwin-' in a][0]
            bodies.append((path,open(path).read()))
        return replies[method.rsplit('.',1)[-1]
                       if '.' in method else method]
    return run
BUS={'DBUS_SESSION_BUS_ADDRESS':'unix:path=/run/user/1000/bus'}
calls=[]; bodies=[]
ex=b.make_kwin_executor(
  runner=kwin_fake({'loadScript':(0,'i 7\n',''),
                    'run':(0,'',''),
                    'unloadScript':(0,'b true\n','')},
                   calls,bodies),
  environ=BUS, which=lambda n:'/usr/bin/'+n)
ex(b.weston_nest.KWIN_RAISE_SCRIPT % '-b2-')
ck('kwin executor busctl load run unload exact',
   [c[3:6] for c in calls]==[
     ['org.kde.KWin','/Scripting','org.kde.kwin.Scripting'],
     ['org.kde.KWin','/Scripting/Script7','org.kde.kwin.Script'],
     ['org.kde.KWin','/Scripting','org.kde.kwin.Scripting']]
   and calls[0][6:] == ['loadScript','ss',bodies[0][0],
                        calls[0][-1]]
   and calls[0][-1].startswith('rustytree-seat-')
   and calls[2][6:]==['unloadScript','s',calls[0][-1]]
   and "'-b2-'" in bodies[0][1]
   and not os.path.exists(bodies[0][0])
   and ex.last_error is None)
# no session bus / no tool / empty: refuse before any call
for env,which,body,why in (
    ({},lambda n:'/usr/bin/'+n,'x','kwin-no-session-bus'),
    (BUS,lambda n:None,'x','kwin-no-dbus-tool'),
    (BUS,lambda n:'/usr/bin/'+n,'  ','kwin-empty-script')):
    calls=[]
    ex=b.make_kwin_executor(runner=kwin_fake({},calls),
                            environ=env,which=which)
    try:
        ex(body); ck('kwin executor fail closed '+why,False)
    except RuntimeError as e:
        ck('kwin executor fail closed '+why,
           str(e).startswith(why) and calls==[]
           and ex.last_error.startswith(why))
# loadScript failure: no run/unload attempted
calls=[]
ex=b.make_kwin_executor(
  runner=kwin_fake({'loadScript':(1,'','ServiceUnknown')},
                   calls),
  environ=BUS,which=lambda n:'/usr/bin/'+n)
try:
    ex('x'); ck('kwin executor load failure',False)
except RuntimeError as e:
    ck('kwin executor load failure',
       'kwin-dbus-failed loadScript rc=1' in str(e)
       and len(calls)==1)
# bad load reply / unload false refuse plain
for replies,why in (
    ({'loadScript':(0,'i -1\n','')},
     'kwin-loadscript-bad-reply'),
    ({'loadScript':(0,'i 3\n',''),'run':(0,'',''),
      'unloadScript':(0,'b false\n','')},
     'kwin-unloadscript-false')):
    calls=[]
    ex=b.make_kwin_executor(runner=kwin_fake(replies,calls),
                            environ=BUS,
                            which=lambda n:'/usr/bin/'+n)
    try:
        ex('x'); ck('kwin executor '+why,False)
    except RuntimeError as e:
        ck('kwin executor '+why,str(e).startswith(why))
# KDE6 run path fails, KDE5 /<id> succeeds; both fail ->
# refuse, unload still attempted exactly once
def run_seq(fail_paths,calls):
    def run(argv):
        calls.append(argv)
        if argv[6]=='loadScript': return (0,'i 9\n','')
        if argv[6]=='unloadScript': return (0,'b true\n','')
        return (1,'','no object') if argv[4] in fail_paths \
            else (0,'','')
    return run
calls=[]
ex=b.make_kwin_executor(
  runner=run_seq({'/Scripting/Script9'},calls),
  environ=BUS,which=lambda n:'/usr/bin/'+n)
ex('x')
ck('kwin executor kde5 run path fallback',
   [c[4] for c in calls]==['/Scripting',
                           '/Scripting/Script9','/9',
                           '/Scripting'])
calls=[]
ex=b.make_kwin_executor(
  runner=run_seq({'/Scripting/Script9','/9'},calls),
  environ=BUS,which=lambda n:'/usr/bin/'+n)
try:
    ex('x'); ck('kwin executor run both paths fail',False)
except RuntimeError as e:
    ck('kwin executor run both paths fail',
       'kwin-dbus-failed run' in str(e)
       and [c[6] for c in calls]==['loadScript','run','run',
                                   'unloadScript'])
# gdbus fallback: quoted string args, tuple replies parsed
calls=[]
ex=b.make_kwin_executor(
  runner=kwin_fake({'loadScript':(0,'(7,)\n',''),
                    'run':(0,'()\n',''),
                    'unloadScript':(0,'(true,)\n','')},
                   calls),
  environ=BUS,
  which=lambda n:'/usr/bin/gdbus' if n=='gdbus' else None)
ex('x')
ck('kwin executor gdbus fallback exact',
   calls[0][1:9]==['call','--session','--dest','org.kde.KWin',
                   '--object-path','/Scripting','--method',
                   'org.kde.kwin.Scripting.loadScript']
   and calls[0][9].startswith("'/") and calls[0][9].endswith(".js'")
   and calls[1][6]=='/Scripting/Script7')
# CLI --click-seat linux click wires executor: no session
# bus in env -> rc2 refused kwin-executor + plain reason,
# snapshot only on wire, never kwin-unbound/silent success
with tempfile.TemporaryDirectory() as d:
    sp=os.path.join(d,'state.txt'); open(sp,'w').write(tm)
    got=[]
    addr,th=serve_replies([shell_reply(1,1,4,SNAP)],got)
    env={k:v for k,v in os.environ.items()
         if not k.startswith('RT_ARMED_')
         and k!='DBUS_SESSION_BUS_ADDRESS'}
    r=subprocess.run([sys.executable,'shell_bridge.py',
                      '--state',sp,'--seat',addr,
                      '--click-seat',
                      'click linux:-b2- route=kwin-raise'],
                     capture_output=True,text=True,env=env,
                     cwd=os.path.dirname(
                         os.path.abspath(__file__)))
    th.join(timeout=5)
    ck('kwin cli click-seat executor wired fail closed',
       r.returncode==2
       and 'refused kwin-executor' in r.stdout
       and 'kwin-executor-error|kwin-no-session-bus' \
           in r.stdout
       and 'kwin-unbound' not in r.stdout
       and got==['snapshot'])

print(f'PASS={P} FAIL={F}')
sys.exit(1 if F else 0)
