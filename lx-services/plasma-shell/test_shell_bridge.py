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
ck('sink seat click sent', fs.sent_records()==['snapshot','click|hwnd:100'])
ck('sink seat click accepted line', out[-1]=='seat|svc86|accepted=1|wins=1|tray=4 established=false' and ML in out
   and 'binding-source|legacy-unbound established=false' in out)
START_OK=render('shell verb=tray-click','tray-click tray:start route=guest-tray pending=1',1,4)
fs=FakeSock([shell_reply(1,1,4,SNAP),shell_reply(1,1,4,START_OK)])
out=b.sink_to_seat(tm,'start route=x',fs)
ck('sink seat start sent', fs.sent_records()==['snapshot','tray-click|tray:start'] and out[-1].startswith('seat|svc86|accepted=1'))
fs=FakeSock([shell_reply(1,1,4,SNAP)])
out=b.sink_to_seat(tm,'click linux:-a1- route=kwin-raise',fs)
ck('sink linux click snapshot only', fs.sent_records()==['snapshot'] and out[-1]=='seat|none established=false')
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
   fs.sent_records()==['snapshot','click|hwnd:100']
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
    try: b.presenter_loop(fs,7001,fp,ticks=0)
    except ValueError as e:
        ck('presenter bad ticks refused', 'bad-ticks' in str(e))
    else: ck('presenter bad ticks refused',False)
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
   fs.sent_records()==['snapshot','click|hwnd:100']
   and MLB in out
   and 'binding-source|seat established=false' in out
   and out[-1]=='seat|svc86|accepted=1|wins=1|tray=4 '
                 'established=false')
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             shell_reply(1,1,4,START_OK)])
out=b.sink_to_seat(tm,'tray-click|tray:start',fs,armed=ARMED)
ck('sink seat-fetched env equal tray sent',
   fs.sent_records()==['snapshot','tray-click|tray:start']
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
   fs.sent_records()==['snapshot','dismiss|hwnd:102']
   and 'binding-source|seat established=false' in out
   and out[-1]=='seat|svc86|accepted=1|wins=3|tray=4 '
                 'established=false')
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             shell_reply(0,3,4,render(
                 'shell refusal: not-grabbed hwnd:102',
                 'shell unchanged',3,4))])
out=b.sink_to_seat(tgm,'dismiss hwnd:102',fs,armed=ARMED)
ck('sink seat dismiss refusal honest',
   fs.sent_records()==['snapshot','dismiss|hwnd:102']
   and out[0]=='refused seat-not-grabbed hwnd:102')
fs=FakeSock([shell_reply(1,1,4,SNAP_UNARMED),
             shell_reply(1,1,4,CLICK_OK)])
out=b.sink_to_seat(tm,'click hwnd:100 route=guest-focus',fs)
ck('sink seat unarmed honest unbound sent',
   fs.sent_records()==['snapshot','click|hwnd:100']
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
       and got==['snapshot','click|hwnd:100'])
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
ck('task sink restore rides click modal',
   b.sink(tt,'task restore hwnd:600 route=guest-restore modal=hwnd:601 restore=[hwnd:600]')
   == ['task restore hwnd:600 route=guest-restore modal=hwnd:601 restore=[hwnd:600]',
       ML, 'svc86-click|hwnd:601'])
ck('task sink route not trusted',
   b.sink(tt,'task close hwnd:500 route=guest-close')
   == ['refused modal-open modal=hwnd:501']
   and b.sink(tt,'task minimize hwnd:503 route=guest-minimize')
   == ['refused already-minimized hwnd:503']
   and b.sink(tt,'task restore hwnd:500 route=guest-restore')
   == ['refused not-minimized hwnd:500']
   and b.sink(tt,'task close hwnd:501 route=guest-close')
   == ['refused not-task-window hwnd:501']
   and b.sink(tt,'task close hwnd:999 route=guest-close')
   == ['refused stale-window hwnd:999']
   and b.sink(tt,'task maximize hwnd:500 route=x')
   == ['refused bad-task-action maximize'])
ck('task sink linux kwin scripts',
   b.sink(tt,'task minimize linux:-a1- route=kwin-minimize')[2]
       == 'kwin-minimize-script'
   and 'w.minimized = true'
       in b.sink(tt,'task minimize linux:-a1- route=kwin-minimize')[3]
   and 'closeWindow()'
       in b.sink(tt,'task close linux:-a1- route=kwin-close')[3]
   and 'workspace.activeWindow = w'
       in b.sink(tt,'task restore linux:-a1- route=kwin-restore')[3])
TASK_MIN_OK=render('shell verb=task-minimize',
  'task-minimize hwnd:500 route=guest-minimize minimize-pending=1',5,3)
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             shell_reply(1,5,3,TASK_MIN_OK)])
out=b.sink_to_seat(tt,'task minimize hwnd:500 route=guest-minimize modal=hwnd:501',fs)
ck('task seat minimize sent bound',
   fs.sent_records()==['snapshot','task-minimize|hwnd:500']
   and 'binding-source|seat established=false' in out
   and out[-1].startswith('seat|svc86|accepted=1'))
TASK_CLOSE_OK=render('shell verb=task-close',
  'task-close hwnd:503 route=guest-close close-pending=1',5,3)
fs=FakeSock([shell_reply(1,1,4,SNAP_ARMED),
             shell_reply(1,5,3,TASK_CLOSE_OK)])
out=b.sink_to_seat(tt,'task close hwnd:503 route=guest-close',fs,armed=ARMED)
ck('task seat close sent bound',
   fs.sent_records()==['snapshot','task-close|hwnd:503']
   and out[-1].startswith('seat|svc86|accepted=1'))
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
ck('task seat linux close seat none',
   fs.sent_records()==['snapshot']
   and 'seat|none established=false' in out
   and 'kwin-close-script' in out)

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
   fs.sent_records()==['snapshot','tray-context|tray:net']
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
   fs.sent_records()==['snapshot','tray-dblclick|tray:net']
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
   fs.sent_records()==['snapshot','tray-middleclick|tray:net']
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
   fs.sent_records()==['snapshot','launch|notepad|guest']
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
print(f'PASS={P} FAIL={F}')
sys.exit(1 if F else 0)
