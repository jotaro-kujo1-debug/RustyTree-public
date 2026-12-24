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
ck('linux click kwin script', any('activeWindow' in l for l in b.sink(t,'click linux:-a1- route=kwin-raise')))
ck('guest click svc86', b.sink(t,'click hwnd:100 route=guest-focus')[-1]=='svc86-click|hwnd:100')
ck('stale refused', b.sink(t,'click hwnd:999 route=guest-focus')[0].startswith('refused stale'))
ck('route not trusted', 'kwin-raise' in b.sink(t,'click linux:-a1- route=guest-focus')[0])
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
ML='session|sid=%s|session=1|profile=C:\\Users\\mikal|start=1 established=false' % SID
ck('markers parsed', b.session_markers(b.plasma_shell.parse_state(tm))[0]=={'sid':SID,'session':1,'profile':'C:\\Users\\mikal','start':True,'established':False})
ck('guest click carries markers', b.sink(tm,'click hwnd:100 route=guest-focus')[1]==ML)
ck('linux click carries markers', ML in b.sink(tm,'click linux:-a1- route=kwin-raise'))
ck('start carries markers', ML in b.sink(tm,'start route=x'))
ck('tray click carries markers', ML in b.sink(tm,'tray-click|tray:net'))
ck('absent markers unbound not fake', b.sink(t,'click hwnd:100 route=guest-focus')[1]=='session|unbound established=false')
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
print(f'PASS={P} FAIL={F}')
sys.exit(1 if F else 0)
