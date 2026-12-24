#!/bin/bash
# Headless tests: registry PASS + client compile + plain headless.
set -u
cd "$(dirname "$0")"
PASS=0; FAIL=0
ok(){ if [ "$1" = 0 ]; then PASS=$((PASS+1)); echo "PASS $2"; else FAIL=$((FAIL+1)); echo "FAIL $2"; fi; }

python3 test_window_host.py > /tmp/wh-py.out 2>&1; rc=$?
tail -1 /tmp/wh-py.out
ok $rc "registry python tests"

bash build.sh > /tmp/wh-build.out 2>&1; rc=$?
cat /tmp/wh-build.out
ok $rc "wl_client+wl_probe compile -Wall -Wextra -Werror"

# headless: no display -> exit 2, plain words, no crash
out=$(WAYLAND_DISPLAY= XDG_RUNTIME_DIR=/nonexistent ./build/wl_client --once 2>&1); rc=$?
echo "$out"
[ $rc = 2 ] && echo "$out" | grep -q "no wayland display"; ok $? "wl_client headless exit2 plain"

out=$(WAYLAND_DISPLAY= XDG_RUNTIME_DIR=/nonexistent ./build/wl_probe 2>&1); rc=$?
[ $rc = 2 ]; ok $? "wl_probe headless exit2"

# glue shape present in source: binds + ack + seat listeners
for s in wl_compositor wl_shm xdg_wm_base wl_seat \
         xdg_surface_ack_configure wl_seat_get_pointer \
         wl_seat_get_keyboard wl_surface_frame xdg_wm_base_pong \
         ZXDG_TOPLEVEL_DECORATION_V1_MODE_SERVER_SIDE memfd_create; do
  grep -q "$s" wl_client.c; ok $? "client binds/uses $s"
done
grep -qF '0.0.0.0' wl_client.c build.sh; [ $? != 0 ]; ok $? "no 0.0.0.0"
grep -qi 'wine' wl_client.c; [ $? != 0 ]; ok $? "no Wine name in client UI strings"
for s in RT_FRAME_PIXEL_FILE RT_FRAME_POINTER_FILE \
         torn-pixel-file pixel-drift unbound-pixel-file \
         frame-pointer record_pointer check_pixel_file \
         RT_WINDOW_HOST_SNAPSHOT_FILE RT_WINDOW_HOST_PIXEL_DIR \
         registry-window parse_snapshot check_snapshot_file \
         unarmed-session sid-mismatch binding-drift \
         too-many-windows RT_WINDOW_HOST_SEAT_ADDR \
         check_seat_snapshot seat-malformed-reply \
         seat-unreachable xdg_surface_get_popup \
         xdg_toplevel_set_parent xdg_positioner_set_size \
         popup-deferred kind-change owner-removed \
         geometry-absent geometry-change modal=1 xdg_popup_grab \
         grab-deferred grab-change owner-minimized \
         check_seat_frames seat-svc87 pull-pixels torn-frame \
         queue_seat_input registry-input verb=input \
         record_reg_key evdev_to_vk registry-key \
         RT_WINDOW_HOST_KEY_TEST unmapped-key kbd_win \
         unknown-surface frame-source registry-frame-seat; do
  grep -q "$s" wl_client.c; ok $? "frame mode uses $s"
done
# frame env misuse refuses before any display, rc=1 plain
out=$(RT_FRAME_POINTER_FILE=/tmp/x ./build/wl_client --once 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q "without RT_FRAME_PIXEL_FILE"; ok $? "pointer file without pixel file refuses"
out=$(RT_FRAME_PIXEL_FILE=/tmp/x RT_FRAME_RELOAD_INTERVAL_MS=1 ./build/wl_client --once 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q "RELOAD_INTERVAL_MS bad"; ok $? "bad reload interval refuses"
out=$(RT_FRAME_PIXEL_FILE=/tmp/x RT_FRAME_POINTER_TEST=1,1 ./build/wl_client --once 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q "POINTER_TEST bad"; ok $? "pointer test hook without pointer file refuses"

out=$(RT_WINDOW_HOST_PIXEL_DIR=/tmp/x ./build/wl_client --once 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q "without RT_WINDOW_HOST_SNAPSHOT_FILE"; ok $? "pixel dir without snapshot refuses"
out=$(RT_FRAME_PIXEL_FILE=/tmp/x RT_WINDOW_HOST_SNAPSHOT_FILE=/tmp/y ./build/wl_client --once 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q "both set"; ok $? "frame+registry modes together refuse"
out=$(RT_WINDOW_HOST_SNAPSHOT_FILE=/tmp/y RT_WINDOW_HOST_POINTER_TEST=7001,1,1 ./build/wl_client --once 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q "POINTER_TEST bad"; ok $? "registry pointer hook without pointer file refuses"
out=$(RT_WINDOW_HOST_SNAPSHOT_FILE=/tmp/y RT_WINDOW_HOST_SEAT_ADDR=127.0.0.1:9 ./build/wl_client --once 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q "SEAT_ADDR both set"; ok $? "snapshot file + seat addr together refuse one truth source"
out=$(RT_WINDOW_HOST_SEAT_ADDR=badaddr ./build/wl_client --once 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q "SEAT_ADDR bad"; ok $? "bad seat addr refuses before display"
out=$(RT_WINDOW_HOST_SNAPSHOT_FILE=/tmp/y RT_WINDOW_HOST_KEY_TEST=7001,30,1 ./build/wl_client --once 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q "KEY_TEST bad"; ok $? "key hook without live seat refuses no file sink"
out=$(RT_WINDOW_HOST_SEAT_ADDR=127.0.0.1:9 RT_WINDOW_HOST_KEY_TEST=7001,30,2 ./build/wl_client --once 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q "KEY_TEST bad"; ok $? "key hook bad state refuses before display"

# real compositor leg when weston exists: headless backend, no seat
if command -v weston >/dev/null; then
  export XDG_RUNTIME_DIR=/tmp/wh-xdg-$$
  mkdir -p "$XDG_RUNTIME_DIR"; chmod 700 "$XDG_RUNTIME_DIR"
  weston --backend=headless-backend.so --socket=wh-test-$$ \
    --idle-time=0 > /tmp/wh-weston-$$.log 2>&1 &
  WPID=$!; sleep 2
  out=$(WAYLAND_DISPLAY=wh-test-$$ timeout 10 ./build/wl_client --once 2>&1); rc=$?
  echo "$out" | grep -E 'bound|configure|frame|once'
  [ $rc = 0 ] && echo "$out" | grep -q "frame 1 committed"; ok $? "weston headless configure+frame"
  # frame mode leg: bridge pixel file repainted in-process on
  # the real Weston surface, seq change only, torn/unbound/
  # drift refused whole last good kept, format2 conversion,
  # labelled scripted pointer-test hook (no wl_seat here,
  # real pointer proof is PC/KDE). Pattern 64x48 hwnd=7001:
  # base RGB, px0 red, center green, last blue, seq bar.
  FT=/tmp/wh-frame-$$
  mkdir -p "$FT"
  gen_pixels(){ python3 - "$FT/frame.pixels" "$1" "$2" "$3" "$4" <<'PYEOF'
import os,sys
path,seq,fmt,base,mode=sys.argv[1],int(sys.argv[2]),int(sys.argv[3]),int(sys.argv[4],16),sys.argv[5]
w,h=64,48
px=[]
for y in range(h):
  for x in range(w):
    r,g,b=base,0x50,0x30
    if y==1 and x<seq*2: r,g,b=255,255,0
    px.append((r,g,b))
px[0]=(255,0,0); px[w*h//2]=(0,255,0); px[-1]=(0,0,255)
raw=bytearray()
for r,g,b in px:
  raw+=bytes((b,g,r,255)) if fmt==1 else bytes((r,g,b,255))
ck=0x811c9dc5
for c in raw: ck=((ck^c)*0x01000193)&0xffffffff
nz=sum(1 for i in range(0,len(raw),4) if raw[i] or raw[i+1] or raw[i+2])
if mode=='drift': ck=0xdeadbeef
bind='unbound' if mode=='unbound' else 'bound'
hdr=('rt-frame-pixels hwnd=7001 rail=1 seq=%d geometry=10,20 '
     '64x48 format=%d nonzero=%d checksum=%08x pixel-bytes=%d '
     'binding=%s source=seat established=false\n'
     %(seq,fmt,nz,ck,len(raw),bind)).encode()
body=hdr+(bytes(raw[:len(raw)//2]) if mode=='torn' else bytes(raw))
tmp=path+'.tmp'
open(tmp,'wb').write(body); os.replace(tmp,path)
print('%08x'%ck)
PYEOF
  }
  wait_grep(){ for i in $(seq 1 50); do grep -q "$1" "$2" 2>/dev/null && return 0; sleep 0.1; done; return 1; }
  CK3=$(gen_pixels 3 1 30 ok)
  : > "$FT/pointer.txt"
  WAYLAND_DISPLAY=wh-test-$$ RT_FRAME_PIXEL_FILE="$FT/frame.pixels" \
    RT_FRAME_POINTER_FILE="$FT/pointer.txt" \
    RT_FRAME_POINTER_TEST=32,24 RT_FRAME_RELOAD_INTERVAL_MS=50 \
    timeout 15 ./build/wl_client 6000 > "$FT/client.log" 2>&1 &
  CPID=$!
  wait_grep "frame-pixels committed seq=3 .*checksum=$CK3 commits=1 refused=0 unchanged=0 px00=ffff0000 pxcenter=ff00ff00 pxlast=ff0000ff" "$FT/client.log"
  ok $? "weston frame seq3 BGRA committed exact pixels checksum=$CK3"
  wait_grep "pointer-test-hook scripted=1 real=0" "$FT/client.log"
  ok $? "pointer test hook labelled scripted not real"
  [ "$(cat "$FT/pointer.txt")" = 'frame-pointer hwnd=7001 seq=3 kind=2 x=32 y=24 code=0 flags=1 established=false' ]
  ok $? "pointer record exact bridge grammar surface-local"
  gen_pixels 3 1 30 ok >/dev/null
  wait_grep "frame-pixels unchanged seq=3 .*commits=1 refused=0 unchanged=1" "$FT/client.log"
  ok $? "same seq rewrite unchanged no recommit"
  CK4=$(gen_pixels 4 1 70 ok)
  wait_grep "frame-pixels committed seq=4 .*checksum=$CK4 commits=2" "$FT/client.log"
  ok $? "seq4 repaint in-process commits=2 checksum=$CK4"
  gen_pixels 5 1 70 torn >/dev/null
  wait_grep "frame-pixels refused reason=torn-pixel-file seq=5 commits=2 refused=1 .*last-seq=4" "$FT/client.log"
  ok $? "torn seq5 refused last good kept"
  gen_pixels 6 1 70 unbound >/dev/null
  wait_grep "frame-pixels refused reason=unbound-pixel-file .*commits=2 refused=2" "$FT/client.log"
  ok $? "unbound seq6 refused never painted"
  gen_pixels 7 1 70 drift >/dev/null
  wait_grep "frame-pixels refused reason=pixel-drift seq=7 commits=2 refused=3" "$FT/client.log"
  ok $? "drift seq7 refused checksum mismatch"
  CK8=$(gen_pixels 8 2 70 ok)
  wait_grep "frame-pixels committed seq=8 .*format=2 nonzero=3072 checksum=$CK8 commits=3 refused=3 unchanged=1 px00=ffff0000 pxcenter=ff00ff00 pxlast=ff0000ff" "$FT/client.log"
  ok $? "seq8 RGBA8 converted exact ARGB pixels checksum=$CK8"
  wait $CPID; rc=$?
  grep -E 'frame-pixels|frame-pointer|frame-mode' "$FT/client.log"
  [ $rc = 0 ] && grep -q "frame-mode done checks=7 commits=3 refused=3 unchanged=1 pointer-records=1 pointer-refused=0 last-seq=8 established=false" "$FT/client.log"
  ok $? "frame-mode summary exact checks/commits/refused"
  [ "$(grep -c 'frame-pixels committed' "$FT/client.log")" = 3 ]
  ok $? "exactly 3 pixel commits no fake repaint"
  # outside-surface hook records nothing
  gen_pixels 3 1 30 ok >/dev/null; : > "$FT/pointer.txt"
  out=$(WAYLAND_DISPLAY=wh-test-$$ RT_FRAME_PIXEL_FILE="$FT/frame.pixels" \
    RT_FRAME_POINTER_FILE="$FT/pointer.txt" RT_FRAME_POINTER_TEST=999,24 \
    timeout 10 ./build/wl_client 2000 2>&1); rc=$?
  echo "$out" | grep -E 'frame-pointer|frame-mode'
  [ $rc = 0 ] && [ ! -s "$FT/pointer.txt" ] && \
    echo "$out" | grep -q "frame-pointer refused source=test-hook reason=outside-surface records=0 pointer-refused=1" && \
    echo "$out" | grep -q "commits=1 refused=0 unchanged=0 pointer-records=0 pointer-refused=1"
  ok $? "outside pointer hook records nothing counted"
  # no painted frame: unbound from start, hook refused no-frame
  gen_pixels 3 1 30 unbound >/dev/null; : > "$FT/pointer.txt"
  out=$(WAYLAND_DISPLAY=wh-test-$$ RT_FRAME_PIXEL_FILE="$FT/frame.pixels" \
    RT_FRAME_POINTER_FILE="$FT/pointer.txt" RT_FRAME_POINTER_TEST=1,1 \
    timeout 10 ./build/wl_client 2000 2>&1); rc=$?
  echo "$out" | grep -E 'frame-pixels|frame-pointer|frame-mode'
  [ $rc = 0 ] && [ ! -s "$FT/pointer.txt" ] && \
    echo "$out" | grep -q "reason=unbound-pixel-file" && \
    echo "$out" | grep -q "frame-pointer refused source=test-hook reason=no-frame" && \
    echo "$out" | grep -q "checks=1 commits=0 refused=1 unchanged=0 pointer-records=0 pointer-refused=1 last-seq=0"
  ok $? "unbound only commits=0 hook no-frame records nothing"
  # registry mode leg: svc86 snapshot (armed binding +
  # identity/profile markers exact) drives per-HWND
  # toplevels; per-HWND pixel files paint each surface;
  # snapshot v2 destroys/retitles/focus-changes/creates;
  # unarmed v3 refused whole, last good kept. Scripted
  # pointer hook labelled (no wl_seat headless).
  RT2=/tmp/wh-reg-$$
  mkdir -p "$RT2/pixels"
  gen_snap(){ python3 - "$RT2" "$1" <<'PYEOF'
import os,sys
d,mode=sys.argv[1],sys.argv[2]
SID='S-1-5-21-100-200-300-1001'
wins={'v1':[(7001,'Notepad',1,7001),(7002,'Explorer',0,7002)],
      'v2':[(7001,'Notepad - notes',0,7001),(7003,'Calc',1,7003)],
      'unarmed':[(7001,'Notepad',1,7001)],
      'mismatch':[(7001,'Notepad',1,7001)]}[mode]
ident='S-1-5-21-100-200-300-1002' if mode=='mismatch' else SID
lines=['shell verb=snapshot','taskbar groups=x tray=[] wins=%d'%len(wins)]
for hwnd,title,foc,surf in wins:
  lines.append('win hwnd:%d group=app title=%s focused=%d surface=%d'%(hwnd,title,foc,surf))
lines+=['tray tray:identity tip=sid=%s session=1'%ident,
        'tray tray:profile tip=C:\\Users\\mikal',
        'tray tray:start tip=Start','focus-pending count=0 ids=[]']
if mode=='unarmed':
  lines.append('shell binding state=unarmed established=false')
else:
  lines.append('shell binding state=armed sid=%s session=1 profile=C:\\Users\\mikal established=false'%SID)
lines+=['shell wins=%d tray=3 refused=0 gen=3'%len(wins),
        'shell established=false (membrane records only)']
tmp=d+'/snap.txt.tmp'; open(tmp,'w').write('\n'.join(lines)+'\n')
os.replace(tmp,d+'/snap.txt')
def pixels(hwnd,seq,base):
  w,h=64,48; raw=bytearray()
  for y in range(h):
    for x in range(w): raw+=bytes((0x30,0x50,base,255))
  raw[0:4]=bytes((0,0,255,255))
  raw[w*h//2*4:w*h//2*4+4]=bytes((0,255,0,255))
  raw[-4:]=bytes((255,0,0,255))
  ck=0x811c9dc5
  for c in raw: ck=((ck^c)*0x01000193)&0xffffffff
  nz=sum(1 for i in range(0,len(raw),4) if raw[i] or raw[i+1] or raw[i+2])
  hdr=('rt-frame-pixels hwnd=%d rail=1 seq=%d geometry=0,0 64x48 format=1 nonzero=%d checksum=%08x pixel-bytes=%d binding=bound source=seat established=false\n'%(hwnd,seq,nz,ck,len(raw))).encode()
  p='%s/pixels/%d.pixels'%(d,hwnd)
  open(p+'.tmp','wb').write(hdr+bytes(raw)); os.replace(p+'.tmp',p)
  print('%d %08x'%(hwnd,ck))
if mode=='v1': pixels(7001,3,0x30); pixels(7002,1,0x90)
if mode=='v2': pixels(7003,1,0x60)
PYEOF
  }
  gen_snap v1 > "$RT2/ck1.txt"; cat "$RT2/ck1.txt"
  : > "$RT2/pointer.txt"
  WAYLAND_DISPLAY=wh-test-$$ RT_WINDOW_HOST_SNAPSHOT_FILE="$RT2/snap.txt" \
    RT_WINDOW_HOST_PIXEL_DIR="$RT2/pixels" \
    RT_FRAME_POINTER_FILE="$RT2/pointer.txt" \
    RT_WINDOW_HOST_POINTER_TEST=7002,10,12 \
    RT_FRAME_RELOAD_INTERVAL_MS=50 \
    timeout 15 ./build/wl_client 7000 > "$RT2/client.log" 2>&1 &
  CPID=$!
  wait_grep "registry-window created hwnd=7001 .*title=Notepad focused=1 windows=1 kind=top owner=0 parented=0 modal=0 geom=none grab=0 min=0 hidden=0 binding=bound" "$RT2/client.log"
  ok $? "registry creates hwnd=7001 toplevel from seat truth"
  wait_grep "registry-window created hwnd=7002 .*title=Explorer focused=0 windows=2" "$RT2/client.log"
  ok $? "registry creates hwnd=7002 second toplevel"
  CK7001=$(awk '$1==7001{print $2}' "$RT2/ck1.txt")
  CK7002=$(awk '$1==7002{print $2}' "$RT2/ck1.txt")
  wait_grep "registry-frame committed hwnd=7001 seq=3 .*checksum=$CK7001 .*px00=ffff0000 pxcenter=ff00ff00 pxlast=ff0000ff" "$RT2/client.log"
  ok $? "registry frame hwnd=7001 exact pixels checksum=$CK7001"
  wait_grep "registry-frame committed hwnd=7002 seq=1 .*checksum=$CK7002" "$RT2/client.log"
  ok $? "registry frame hwnd=7002 exact pixels checksum=$CK7002"
  wait_grep "registry-pointer-test-hook scripted=1 real=0 hwnd=7002" "$RT2/client.log"
  ok $? "registry pointer hook labelled scripted not real"
  [ "$(cat "$RT2/pointer.txt")" = 'frame-pointer hwnd=7002 seq=1 kind=2 x=10 y=12 code=0 flags=1 established=false' ]
  ok $? "registry pointer record routed to hwnd=7002 exact"
  gen_snap v2 > "$RT2/ck2.txt"
  wait_grep "registry-window destroyed hwnd=7002 why=seat-removed windows=1" "$RT2/client.log"
  ok $? "snapshot v2 destroys removed hwnd=7002"
  wait_grep "registry-window retitled hwnd=7001 title=Notepad - notes" "$RT2/client.log"
  ok $? "snapshot v2 retitles hwnd=7001"
  wait_grep "registry-window focus hwnd=7001 focused=0 activation=compositor" "$RT2/client.log"
  ok $? "snapshot v2 focus change recorded activation=compositor"
  CK7003=$(awk '$1==7003{print $2}' "$RT2/ck2.txt")
  wait_grep "registry-frame committed hwnd=7003 seq=1 .*checksum=$CK7003" "$RT2/client.log"
  ok $? "snapshot v2 creates+paints hwnd=7003 checksum=$CK7003"
  gen_snap unarmed >/dev/null
  wait_grep "registry-snapshot refused reason=unarmed-session windows=2 snapshot-refused=1" "$RT2/client.log"
  ok $? "unarmed snapshot refused whole last good kept"
  wait $CPID; rc=$?
  grep -E 'registry-' "$RT2/client.log"
  [ $rc = 0 ] && grep -q "registry-mode done checks=3 windows=2 created=3 destroyed=1 retitled=1 focus-changes=1 snapshot-refused=1 frame-commits=3 frame-refused=0 pointer-records=1 pointer-refused=0 popups=0 owned=0 popup-deferred=0 reparented=0 established=false" "$RT2/client.log"
  ok $? "registry-mode summary exact"
  # sid mismatch from start: nothing created, hook refused
  gen_snap mismatch >/dev/null; : > "$RT2/pointer.txt"
  out=$(WAYLAND_DISPLAY=wh-test-$$ RT_WINDOW_HOST_SNAPSHOT_FILE="$RT2/snap.txt" \
    RT_WINDOW_HOST_PIXEL_DIR="$RT2/pixels" \
    RT_FRAME_POINTER_FILE="$RT2/pointer.txt" \
    RT_WINDOW_HOST_POINTER_TEST=7001,1,1 \
    timeout 10 ./build/wl_client 2000 2>&1); rc=$?
  echo "$out" | grep -E 'registry-'
  [ $rc = 0 ] && [ ! -s "$RT2/pointer.txt" ] && \
    echo "$out" | grep -q "registry-snapshot refused reason=sid-mismatch windows=0" && \
    echo "$out" | grep -q "registry-pointer refused source=test-hook hwnd=0 reason=unknown-window" && \
    echo "$out" | grep -q "registry-mode done checks=1 windows=0 created=0 destroyed=0 retitled=0 focus-changes=0 snapshot-refused=1 frame-commits=0 frame-refused=0 pointer-records=0 pointer-refused=1 popups=0 owned=0 popup-deferred=0 reparented=0"
  ok $? "sid-mismatch creates nothing hook records nothing"

  # popup/owned parenting leg: owned dialog set_parent,
  # popup menu xdg_popup, dangling-owner popup deferred
  # exact (no stray toplevel), popup owner change
  # recreates, owner removal destroys popup + unparents
  # owned. Weston headless, placeholder pixels only.
  RT3=/tmp/wh-pop-$$
  mkdir -p "$RT3"
  gen_pop(){ python3 - "$RT3" "$1" <<'PYEOF'
import os,sys
d,mode=sys.argv[1],sys.argv[2]
SID='S-1-5-21-100-200-300-1001'
wins={'p1':[(7001,'Notepad',1,' geom=100,50,800,600'),
            (7004,'Save As',0,' owner=hwnd:7001 kind=owned modal=1 geom=300,200,400,300'),
            (7005,'File menu',0,' owner=hwnd:7001 kind=popup geom=120,80,220,300'),
            (7006,'Ghost menu',0,' owner=hwnd:7999 kind=popup geom=10,10,200,200')],
      'p2':[(7001,'Notepad',1,' geom=100,50,800,600'),
            (7004,'Save As',0,' owner=hwnd:7001 kind=owned modal=1 geom=300,200,400,300'),
            (7005,'File menu',0,' owner=hwnd:7004 kind=popup geom=120,80,220,300'),
            (7006,'Ghost menu',0,' owner=hwnd:7999 kind=popup geom=10,10,200,200'),
            (7999,'Calc',0,' geom=0,0,400,300')],
      'p3':[(7004,'Save As',0,' owner=hwnd:7001 kind=owned modal=1 geom=300,200,400,300'),
            (7005,'File menu',0,' owner=hwnd:7004 kind=popup geom=120,80,220,300'),
            (7006,'Ghost menu',0,' owner=hwnd:7999 kind=popup geom=10,10,200,200')],
      'p4':[(7004,'Save As',0,' owner=hwnd:7001 kind=owned modal=1 geom=300,200,400,300'),
            (7005,'File menu',0,' owner=hwnd:7004 kind=popup geom=130,90,220,300'),
            (7006,'Ghost menu',0,' owner=hwnd:7999 kind=popup geom=10,10,200,200'),
            (7007,'NoGeom menu',0,' owner=hwnd:7004 kind=popup')],
      'p5':[(7004,'Save As',0,' owner=hwnd:7001 kind=owned modal=1 geom=300,200,400,300'),
            (7005,'File menu',0,' owner=hwnd:7004 kind=popup geom=130,90,0,300')],
      'p6':[(7001,'Notepad',0,' geom=100,50,800,600 min=1'),
            (7004,'Save As',0,' owner=hwnd:7001 kind=owned modal=1 geom=300,200,400,300 hidden=1'),
            (7005,'File menu',0,' owner=hwnd:7001 kind=popup geom=120,80,220,300 grab=1 hidden=1')],
      'p7':[(7001,'Notepad',1,' geom=100,50,800,600'),
            (7004,'Save As',0,' owner=hwnd:7001 kind=owned modal=1 geom=300,200,400,300'),
            (7005,'File menu',0,' owner=hwnd:7001 kind=popup geom=120,80,220,300 grab=1')],
      'p8':[(7001,'Notepad',1,' geom=100,50,800,600'),
            (7004,'Save As',0,' owner=hwnd:7001 kind=owned modal=1 geom=300,200,400,300'),
            (7005,'File menu',0,' owner=hwnd:7001 kind=popup geom=120,80,220,300')]}[mode]
lines=['shell verb=snapshot','taskbar groups=x tray=[] wins=%d'%len(wins)]
for hwnd,title,foc,suffix in wins:
  lines.append('win hwnd:%d group=app title=%s focused=%d surface=%d%s'%(hwnd,title,foc,hwnd,suffix))
lines+=['tray tray:identity tip=sid=%s session=1'%SID,
        'tray tray:profile tip=C:\\Users\\mikal',
        'tray tray:start tip=Start','focus-pending count=0 ids=[]',
        'shell binding state=armed sid=%s session=1 profile=C:\\Users\\mikal established=false'%SID,
        'shell wins=%d tray=3 refused=0 gen=3'%len(wins),
        'shell established=false (membrane records only)']
tmp=d+'/snap.txt.tmp'; open(tmp,'w').write('\n'.join(lines)+'\n')
os.replace(tmp,d+'/snap.txt')
PYEOF
  }
  gen_pop p1
  WAYLAND_DISPLAY=wh-test-$$ RT_WINDOW_HOST_SNAPSHOT_FILE="$RT3/snap.txt" \
    RT_FRAME_RELOAD_INTERVAL_MS=50 \
    timeout 20 ./build/wl_client 12000 > "$RT3/client.log" 2>&1 &
  CPID=$!
  wait_grep "registry-window created hwnd=7004 .*kind=owned owner=7001 parented=1 modal=1 geom=300,200,400,300" "$RT3/client.log"
  ok $? "modal owned dialog created set_parent owner=7001 geom seat truth"
  wait_grep "registry-window created hwnd=7005 .*kind=popup owner=7001 parented=1 modal=0 geom=120,80,220,300" "$RT3/client.log"
  ok $? "popup menu created xdg_popup owner=7001 geom seat truth"
  wait_grep "registry-window popup deferred hwnd=7006 owner=7999 reason=owner-absent popup-deferred=1" "$RT3/client.log"
  ok $? "dangling-owner popup deferred no stray toplevel"
  wait_grep "registry-snapshot accepted wins=4 windows=3" "$RT3/client.log"
  ok $? "popup snapshot windows=3 of wins=4 deferred exact"
  gen_pop p2
  wait_grep "registry-window destroyed hwnd=7005 why=kind-change" "$RT3/client.log"
  ok $? "popup owner change destroys for recreate"
  wait_grep "registry-window created hwnd=7005 .*kind=popup owner=7004 parented=1" "$RT3/client.log"
  ok $? "popup recreated under owned dialog owner=7004"
  wait_grep "registry-window created hwnd=7006 .*kind=popup owner=7999 parented=1" "$RT3/client.log"
  ok $? "deferred popup creates when owner lands"
  gen_pop p3
  wait_grep "registry-window destroyed hwnd=7006 why=owner-removed" "$RT3/client.log"
  ok $? "owner removal destroys popup child first"
  wait_grep "registry-window unparented hwnd=7004 owner=7001 kind=owned" "$RT3/client.log"
  ok $? "owner removal unparents owned dialog stays"
  gen_pop p4
  wait_grep "registry-window destroyed hwnd=7005 why=geometry-change" "$RT3/client.log"
  ok $? "popup geometry drift destroys for recreate"
  wait_grep "registry-window created hwnd=7005 .*kind=popup owner=7004 parented=1 modal=0 geom=130,90,220,300" "$RT3/client.log"
  ok $? "popup recreated at new seat geometry"
  wait_grep "registry-window popup deferred hwnd=7007 owner=7004 reason=geometry-absent" "$RT3/client.log"
  ok $? "popup without geometry deferred never fake placement"
  gen_pop p5
  wait_grep "registry-snapshot refused reason=seat-bad-snapshot windows=2" "$RT3/client.log"
  ok $? "malformed geometry snapshot refused whole windows kept"
  gen_pop p6
  wait_grep "registry-window destroyed hwnd=7004 why=owner-minimized" "$RT3/client.log"
  ok $? "owner minimize destroys owned surface hidden coupling"
  wait_grep "registry-window deferred hwnd=7001 owner=0 reason=minimized" "$RT3/client.log"
  ok $? "minimized top surface deferred exact"
  wait_grep "registry-snapshot accepted wins=3 windows=0" "$RT3/client.log"
  ok $? "minimized snapshot no host surfaces"
  gen_pop p7
  wait_grep "registry-window created hwnd=7005 .*kind=popup owner=7001 parented=1 modal=0 geom=120,80,220,300 grab=1 min=0 hidden=0" "$RT3/client.log"
  ok $? "restore recreates popup grab seat truth"
  wait_grep "registry-window popup grab-deferred hwnd=7005 owner=7001 reason=no-input-serial" "$RT3/client.log"
  ok $? "popup grab deferred no input serial labelled"
  gen_pop p8
  wait_grep "registry-window destroyed hwnd=7005 why=grab-change" "$RT3/client.log"
  ok $? "grab end recreates popup no xdg ungrab"
  wait $CPID; rc=$?
  grep -E 'registry-' "$RT3/client.log"
  [ $rc = 0 ] && grep -q "registry-mode done checks=8 windows=3 created=11 destroyed=8 retitled=0 focus-changes=0 snapshot-refused=1 frame-commits=0 frame-refused=0 pointer-records=0 pointer-refused=0 popups=1 owned=1 popup-deferred=7 reparented=3 established=false" "$RT3/client.log"
  ok $? "popup/owned/modal/geometry/grab/minimize summary exact created/destroyed/deferred/reparented"

  # live seat fetch leg: loopback stub seat speaks svc86
  # wire exact (frame 86+len, payload ver1+record, reply
  # status+24B header+render, established pinned 0);
  # registry reloads on gen change only, drift/unarmed/
  # lying-header refused whole last good kept, recovery
  # re-accepts. Stub seat container only, not guest.
  ST=/tmp/wh-seat-$$
  mkdir -p "$ST"
  echo v1 > "$ST/mode"
  python3 - "$ST" <<'STUBEOF' &
import os,socket,struct,sys,threading
d=sys.argv[1]
SID='S-1-5-21-100-200-300-1001'; SID2='S-1-5-21-100-200-300-1002'
MODES={
 'v1':(3,[(7001,'Notepad',1),(7002,'Explorer',0)],SID,0),
 'v2':(5,[(7001,'Notepad - notes',0),(7003,'Calc',1)],SID,0),
 'drift':(6,[(7001,'Notepad - notes',0),(7003,'Calc',1)],SID2,0),
 'unarmed':(7,[(7001,'Notepad',1)],None,0),
 'malformed':(8,[(7001,'Notepad',1)],SID,1)}
def render(mode):
  gen,wins,sid,lie=MODES[mode]
  lines=['shell verb=snapshot',
         'taskbar groups=app:[%s] tray=[tray:identity tray:profile tray:start] wins=%d'
         %(' '.join('hwnd:%d'%w[0] for w in wins),len(wins))]
  for hwnd,title,foc in wins:
    lines.append('win hwnd:%d group=app title=%s focused=%d surface=%d'
                 %(hwnd,title,foc,hwnd))
  ident=sid or SID
  lines+=['tray tray:identity tip=sid=%s session=1'%ident,
          'tray tray:profile tip=C:\\Users\\mikal',
          'tray tray:start tip=Start','focus-pending count=0 ids=[]']
  if sid is None:
    lines.append('shell binding state=unarmed established=false')
  else:
    lines.append('shell binding state=armed sid=%s session=1 profile=C:\\Users\\mikal established=false'%sid)
  lines+=['shell wins=%d tray=3 refused=0 gen=%d'%(len(wins),gen),
    'shell established=false (membrane records only; guest shell agent may originate records, no established guest session, no PC/VM)']
  text=('\n'.join(lines)+'\n').encode()
  hdr=struct.pack('<6I',1,1,len(wins),3,lie,len(text))
  body=struct.pack('<i',0)+hdr+text
  return struct.pack('<II',86,len(body))+body
def conn(c):
  try:
    while True:
      hdr=b''
      while len(hdr)<8:
        chunk=c.recv(8-len(hdr))
        if not chunk: return
        hdr+=chunk
      svc,length=struct.unpack('<II',hdr)
      payload=b''
      while len(payload)<length:
        chunk=c.recv(length-len(payload))
        if not chunk: return
        payload+=chunk
      rec=payload[4:].decode('ascii','replace')
      with open(d+'/requests.txt','a') as f:
        f.write('%d %s\n'%(svc,rec))
      mode=open(d+'/mode').read().strip()
      c.sendall(render(mode))
  except OSError:
    pass
  finally:
    c.close()
srv=socket.socket(); srv.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1)
srv.bind(('127.0.0.1',0)); srv.listen(4)
open(d+'/port','w').write(str(srv.getsockname()[1]))
while True:
  c,_=srv.accept()
  threading.Thread(target=conn,args=(c,),daemon=True).start()
STUBEOF
  STUBPID=$!
  wait_grep "." "$ST/port"
  SPORT=$(cat "$ST/port")
  WAYLAND_DISPLAY=wh-test-$$ RT_WINDOW_HOST_SEAT_ADDR=127.0.0.1:$SPORT \
    RT_WINDOW_HOST_PIXEL_DIR="$RT2/pixels" \
    RT_FRAME_RELOAD_INTERVAL_MS=50 \
    timeout 20 ./build/wl_client 11000 > "$ST/client.log" 2>&1 &
  CPID=$!
  wait_grep "registry mode seat-addr=127.0.0.1:$SPORT" "$ST/client.log"
  ok $? "registry live seat mode announced exact addr"
  wait_grep "registry-snapshot accepted wins=2 windows=2 .*gen=3 binding=bound" "$ST/client.log"
  ok $? "seat fetch gen3 accepted creates surfaces"
  wait_grep "registry-window created hwnd=7002 .*title=Explorer" "$ST/client.log"
  ok $? "seat fetch creates hwnd=7002 toplevel"
  sleep 0.6
  [ "$(grep -c 'registry-snapshot accepted' "$ST/client.log")" = 1 ]
  ok $? "same gen refetch unchanged no re-accept"
  echo v2 > "$ST/mode"
  wait_grep "registry-window destroyed hwnd=7002 why=seat-removed" "$ST/client.log"
  ok $? "seat gen5 removes hwnd=7002 surface"
  wait_grep "registry-snapshot accepted wins=2 windows=2 .*gen=5" "$ST/client.log"
  ok $? "seat gen5 accepted adds hwnd=7003"
  echo drift > "$ST/mode"
  wait_grep "registry-snapshot refused reason=binding-drift windows=2 snapshot-refused=1" "$ST/client.log"
  ok $? "seat gen6 binding drift refused whole last good kept"
  echo unarmed > "$ST/mode"
  wait_grep "registry-snapshot refused reason=unarmed-session windows=2 snapshot-refused=2" "$ST/client.log"
  ok $? "seat gen7 unarmed refused whole last good kept"
  echo malformed > "$ST/mode"
  wait_grep "registry-snapshot refused reason=seat-malformed-reply source=seat-socket windows=2 snapshot-refused=3" "$ST/client.log"
  ok $? "lying established header refused seat-malformed-reply"
  echo v2 > "$ST/mode"
  wait_grep "registry-snapshot accepted wins=2 windows=2 created=3 destroyed=1 .*gen=5" "$ST/client.log"
  ok $? "seat recovery re-accepts bound snapshot"
  wait $CPID; rc=$?
  grep -E 'registry-' "$ST/client.log"
  [ $rc = 0 ] && grep -q "registry-mode done checks=6 windows=2 created=3 destroyed=1 retitled=1 focus-changes=1 snapshot-refused=3 frame-commits=3 frame-refused=0 pointer-records=0 pointer-refused=0 popups=0 owned=0 popup-deferred=0 reparented=0 established=false" "$ST/client.log" && \
    grep -Eq "registry-seat done fetches=[0-9]+ unchanged=[1-9][0-9]* last-gen=5 established=false" "$ST/client.log"
  ok $? "seat-mode summary exact checks/refused/unchanged"
  [ "$(sort -u "$ST/requests.txt")" = "86 snapshot" ] && [ "$(wc -l < "$ST/requests.txt")" -ge 6 ]
  ok $? "stub seat saw only svc86 snapshot records"
  kill $STUBPID 2>/dev/null

  # live presenter pull/paint leg: real stub seat binary,
  # svc82 arm + svc86 markers/windows + svc87 frame
  # deposits; wl_client live-seat mode (no pixel dir)
  # pulls per-hwnd on seq change and paints exact,
  # unchanged seq no recommit, torn deposit refused
  # seat-side no paint, identity-marker drift and
  # logoff-unarmed refuse frame gate whole last good
  # kept. Weston headless, stub seat not a guest.
  CARGO=${CARGO:-$HOME/.cargo/bin/cargo}
  if [ -x "$CARGO" ]; then
    (cd ../vmci-seat && "$CARGO" build --offline -q \
       --bin seat-session) > /tmp/wh-seat-build.out 2>&1; rc=$?
    ok $rc "cargo vmci-seat seat-session stub"
    SEAT_SESSION=../vmci-seat/target/debug/seat-session
    LT=/tmp/wh-live-$$
    mkdir -p "$LT"
    "$SEAT_SESSION" serve-stub 127.0.0.1:0 > "$LT/seat.log" 2>&1 &
    LPID=$!; sleep 0.3
    LADDR=$(sed -n 's/.*listening //p' "$LT/seat.log")
    LSID='S-1-5-21-100-200-300-1001'
    "$SEAT_SESSION" logon-arm "$LADDR" --user mikal \
      --domain RUSTYTREE --secret-ref lsa:DefaultPassword \
      --sid "$LSID" --profile 'C:\Users\mikal' > /dev/null 2>&1
    ok $? "svc82 logon-arm stub seat sid/profile recorded"
    for rec in "tray-add|tray:identity|sid=$LSID session=1" \
               'tray-add|tray:profile|C:\Users\mikal' \
               'win|hwnd:7001|notepad|Notepad|1|7001' \
               'win|hwnd:7002|explorer|Explorer|0|7002'; do
      "$SEAT_SESSION" shell "$LADDR" --record "$rec" \
        > /dev/null 2>&1
    done
    deposit_frame(){ LADDR="$LADDR" LSID="$LSID" python3 - \
        "$1" "$2" "$3" "$4" <<'PYEOF'
import os,socket,struct,sys
hwnd,seq,base,mode=int(sys.argv[1]),int(sys.argv[2]),int(sys.argv[3],16),sys.argv[4]
sid=os.environ['LSID'].encode()
w,h=64,48; raw=bytearray()
for y in range(h):
  for x in range(w): raw+=bytes((0x30,0x50,base,255))
raw[0:4]=bytes((0,0,255,255))
raw[w*h//2*4:w*h//2*4+4]=bytes((0,255,0,255))
raw[-4:]=bytes((255,0,0,255))
ck=0x811c9dc5
for c in raw: ck=((ck^c)*0x01000193)&0xffffffff
send_ck=ck^0xdead if mode=='torn' else ck
body=(struct.pack('<4I',1,1,1,len(sid))+sid
  +struct.pack('<QQ',hwnd,seq)
  +struct.pack('<8I',0,0,w,h,1,w*4,1,1)
  +struct.pack('<QQQ',0,0,len(raw))
  +struct.pack('<II',send_ck,0)
  +struct.pack('<4I',0,0,w,h)+bytes(raw))
host,port=os.environ['LADDR'].rsplit(':',1)
with socket.create_connection((host,int(port)),timeout=2) as sk:
  sk.sendall(struct.pack('<II',87,len(body))+body)
  hdr=b''
  while len(hdr)<8: hdr+=sk.recv(8-len(hdr))
  svc,ln=struct.unpack('<II',hdr); data=b''
  while len(data)<ln: data+=sk.recv(ln-len(data))
assert svc==87 and struct.unpack('<i',data[:4])[0]==0, data
if mode=='torn':
  assert b'frame-input refusal: torn-frame' in data, data
else:
  assert b'nonzero-pixels=3072' in data, data
print('%08x'%ck)
PYEOF
    }
    wait_count(){ for i in $(seq 1 50); do \
      [ "$(grep -c "$1" "$2" 2>/dev/null)" -ge "$3" ] \
        && return 0; sleep 0.1; done; return 1; }
    LCK1=$(deposit_frame 7001 1 30 ok)
    ok $? "svc87 deposit hwnd=7001 seq1 nonzero=3072 checksum=$LCK1"
    LCK2=$(deposit_frame 7002 1 90 ok)
    ok $? "svc87 deposit hwnd=7002 seq1 nonzero=3072 checksum=$LCK2"
    WAYLAND_DISPLAY=wh-test-$$ \
      RT_WINDOW_HOST_SEAT_ADDR="$LADDR" \
      RT_WINDOW_HOST_POINTER_TEST=7001,10,12 \
      RT_WINDOW_HOST_KEY_TEST='7001,30,1;7001,30,0;7002,30,1;7001,999,1;7001,42,1;7001,42,0' \
      RT_FRAME_RELOAD_INTERVAL_MS=50 \
      timeout 20 ./build/wl_client 14000 > "$LT/client.log" 2>&1 &
    CPID=$!
    wait_grep "registry mode seat-addr=$LADDR .*frame-source=seat-svc87-live" "$LT/client.log"
    ok $? "live presenter mode frame-source=seat-svc87-live no pixel dir"
    wait_grep "registry-frame pulled hwnd=7001 seq=1 .*nonzero=3072 checksum=$LCK1 pulls=1 source=seat-svc87 binding=bound" "$LT/client.log"
    ok $? "svc87 pull hwnd=7001 seq1 exact checksum=$LCK1"
    wait_grep "registry-frame committed hwnd=7001 seq=1 .*checksum=$LCK1 commits=1 .*px00=ffff0000 pxcenter=ff00ff00 pxlast=ff0000ff" "$LT/client.log"
    ok $? "live paint hwnd=7001 seq1 exact pixels"
    wait_grep "registry-frame committed hwnd=7002 seq=1 .*checksum=$LCK2 commits=1" "$LT/client.log"
    ok $? "live paint hwnd=7002 seq1 exact checksum=$LCK2"
    wait_grep "registry-frame unchanged hwnd=7001 seq=1 commits=1 unchanged=1 source=seat-svc87" "$LT/client.log"
    ok $? "unchanged seq1 hwnd=7001 no recommit"
    # live input queue: labelled hook on focused 7001 queues
    # svc87 verb2 under bound tuple, no pointer file; guest
    # drain verb3 returns the exact record once, then empty.
    wait_grep "registry-input queued source=test-hook hwnd=7001 seq=1 frame-seq=1 kind=2 x=10 y=12 code=0 flags=1 queued=1 verb=input source=seat-svc87 binding=bound" "$LT/client.log"
    ok $? "svc87 verb2 input queued focused hwnd=7001 exact"
    # live keyboard queue: labelled hook A down/up +
    # shift down/up queue kind=4 VKs seq2-5 under bound
    # tuple; unfocused 7002 + unmapped evdev999 refuse
    # exact zero seat traffic. Real wl_keyboard is PC.
    wait_grep "registry-key-test-hook scripted=1 real=0 keys=6" "$LT/client.log"
    ok $? "registry key hook labelled scripted not real"
    wait_grep "registry-key queued source=test-hook hwnd=7001 seq=2 frame-seq=1 kind=4 evdev=30 vk=65 flags=1 .*queued=2 verb=input source=seat-svc87 binding=bound" "$LT/client.log"
    ok $? "svc87 kind=4 key A down vk=65 flags=1 queued seq=2"
    wait_grep "registry-key queued source=test-hook hwnd=7001 seq=3 .*kind=4 evdev=30 vk=65 flags=2 .*queued=3" "$LT/client.log"
    ok $? "svc87 kind=4 key A up vk=65 flags=2 queued seq=3"
    wait_grep "registry-key queued source=test-hook hwnd=7001 seq=4 .*kind=4 evdev=42 vk=160 flags=1 .*queued=4" "$LT/client.log"
    ok $? "modifier shift down queues own VK=160 seq=4"
    wait_grep "registry-key queued source=test-hook hwnd=7001 seq=5 .*kind=4 evdev=42 vk=160 flags=2 .*queued=5" "$LT/client.log"
    ok $? "modifier shift up queues VK=160 flags=2 seq=5"
    wait_grep "registry-key refused source=test-hook hwnd=7002 evdev=30 reason=unfocused-window queued=3 input-refused=1" "$LT/client.log"
    ok $? "key to unfocused hwnd=7002 refused exact"
    wait_grep "registry-key refused source=test-hook hwnd=7001 evdev=999 reason=unmapped-key queued=3 input-refused=2" "$LT/client.log"
    ok $? "unmapped evdev=999 refused never guessed VK"
    LADDR="$LADDR" LSID="$LSID" python3 - <<'PYEOF2'
import os,socket,struct
sid=os.environ['LSID'].encode()
def exch(verb,extra=b''):
  body=struct.pack('<4I',1,verb,1,len(sid))+sid+extra
  host,port=os.environ['LADDR'].rsplit(':',1)
  with socket.create_connection((host,int(port)),timeout=2) as sk:
    sk.sendall(struct.pack('<II',87,len(body))+body)
    hdr=b''
    while len(hdr)<8: hdr+=sk.recv(8-len(hdr))
    svc,ln=struct.unpack('<II',hdr); data=b''
    while len(data)<ln: data+=sk.recv(ln-len(data))
  assert svc==87 and struct.unpack('<i',data[:4])[0]==0, data
  return data
d=exch(3)
assert b'frame-input verb=poll-input' in d, d
assert b'input-record hwnd=7001 seq=1 kind=2 x=10 y=12 code=0 flags=1' in d, d
assert b'input-record hwnd=7001 seq=2 kind=4 x=0 y=0 code=65 flags=1' in d, d
assert b'input-record hwnd=7001 seq=3 kind=4 x=0 y=0 code=65 flags=2' in d, d
assert b'input-record hwnd=7001 seq=4 kind=4 x=0 y=0 code=160 flags=1' in d, d
assert b'input-record hwnd=7001 seq=5 kind=4 x=0 y=0 code=160 flags=2' in d, d
assert b'hwnd=7002' not in d, d
assert struct.unpack('<I',d[4+16:4+20])[0]==5, d
d=exch(3)
assert struct.unpack('<I',d[4+16:4+20])[0]==0, d
assert b'input-record' not in d, d
print('poll-input drain exact 5 records once then empty')
PYEOF2
    ok $? "svc87 verb3 drain exact pointer+key records once then empty"
    LCK3=$(deposit_frame 7001 2 70 ok)
    ok $? "svc87 deposit hwnd=7001 seq2 checksum=$LCK3"
    wait_grep "registry-frame committed hwnd=7001 seq=2 .*checksum=$LCK3 commits=2" "$LT/client.log"
    ok $? "seq2 repaint hwnd=7001 commits=2 checksum=$LCK3"
    wait_grep "registry-frame unchanged hwnd=7001 seq=2 commits=2 unchanged=2 source=seat-svc87" "$LT/client.log"
    ok $? "unchanged seq2 no recommit"
    sleep 0.4
    [ "$(grep -c 'registry-frame committed' "$LT/client.log")" = 3 ]
    ok $? "exactly 3 live commits unchanged pulls nothing"
    deposit_frame 7001 3 70 torn > /dev/null
    ok $? "torn svc87 deposit seq3 refused seat-side torn-frame"
    sleep 0.5
    ! grep -q "registry-frame committed hwnd=7001 seq=3" "$LT/client.log" && \
      [ "$(grep -c 'registry-frame committed' "$LT/client.log")" = 3 ]
    ok $? "torn frame no paint last good seq2 kept"
    "$SEAT_SESSION" shell "$LADDR" --record \
      'tray-update|tray:identity|sid=S-1-5-21-100-200-300-1002 session=1' \
      > /dev/null 2>&1
    wait_grep "registry-frame refused hwnd=0 reason=sid-mismatch .*source=seat-svc87" "$LT/client.log"
    ok $? "identity drift frame gate refused whole no svc87 paint"
    "$SEAT_SESSION" shell "$LADDR" --record \
      "tray-update|tray:identity|sid=$LSID session=1" \
      > /dev/null 2>&1
    wait_count "registry-snapshot accepted wins=2 windows=2" \
      "$LT/client.log" 2
    ok $? "binding recovery re-accepts snapshot last good kept"
    "$SEAT_SESSION" logoff "$LADDR" --session 1 \
      --user mikal > /dev/null 2>&1
    wait_grep "registry-frame refused hwnd=0 reason=unarmed-session .*source=seat-svc87" "$LT/client.log"
    ok $? "logoff unarmed frame gate refused whole no paint"
    wait $CPID; rc=$?
    grep -E 'registry-' "$LT/client.log"
    [ $rc = 0 ] && grep -Eq "registry-mode done checks=[0-9]+ windows=2 created=2 destroyed=0 retitled=0 focus-changes=0 snapshot-refused=[0-9]+ frame-commits=3 frame-refused=2 pointer-records=1 pointer-refused=0 popups=0 owned=0 popup-deferred=0 reparented=0 established=false" "$LT/client.log" && \
      grep -q "registry-frame-seat done pulls=3 commits=3 refused=2 unchanged=3 input-queued=5 input-refused=2 source=seat-svc87 established=false" "$LT/client.log"
    ok $? "live presenter+pointer+keyboard summary exact pulls/commits/refused/unchanged/queued"
    kill $LPID 2>/dev/null
  else
    echo "SKIP live presenter real-seat leg (no cargo)"
  fi

  # torn pull leg: fake stub seat truncates the verb 5
  # pixel tail for seq2; wl_client refuses torn-frame
  # whole, last good seq1 kept, no recommit. Stub only.
  TT=/tmp/wh-torn-$$
  mkdir -p "$TT"
  echo seq1 > "$TT/mode"
  python3 - "$TT" <<'STUBEOF' &
import os,socket,struct,sys,threading
d=sys.argv[1]
SID='S-1-5-21-100-200-300-1001'
def pattern(base):
  w,h=64,48; raw=bytearray()
  for y in range(h):
    for x in range(w): raw+=bytes((0x30,0x50,base,255))
  raw[0:4]=bytes((0,0,255,255))
  raw[w*h//2*4:w*h//2*4+4]=bytes((0,255,0,255))
  raw[-4:]=bytes((255,0,0,255))
  ck=0x811c9dc5
  for c in raw: ck=((ck^c)*0x01000193)&0xffffffff
  return bytes(raw),ck
FRAMES={1:pattern(0x30),2:pattern(0x70)}
for seq,(raw,ck) in FRAMES.items():
  open('%s/ck%d'%(d,seq),'w').write('%08x'%ck)
def shell_render():
  lines=['shell verb=snapshot',
    'taskbar groups=app:[hwnd:7001] tray=[tray:identity tray:profile tray:start] wins=1',
    'win hwnd:7001 group=app title=Notepad focused=1 surface=7001',
    'tray tray:identity tip=sid=%s session=1'%SID,
    'tray tray:profile tip=C:\\Users\\mikal',
    'tray tray:start tip=Start','focus-pending count=0 ids=[]',
    'shell binding state=armed sid=%s session=1 profile=C:\\Users\\mikal established=false'%SID,
    'shell wins=1 tray=3 refused=0 gen=3',
    'shell established=false (membrane records only; guest shell agent may originate records, no established guest session, no PC/VM)']
  text=('\n'.join(lines)+'\n').encode()
  body=struct.pack('<i',0)+struct.pack('<6I',1,1,1,3,0,len(text))+text
  return struct.pack('<II',86,len(body))+body
def frame_reply(verb,detail,tail=b''):
  text=('frame-input verb=%s\n%s\nframe-input surfaces=1 queued-input=0 refused=0 gen=1\n'
    'frame-input established=false (membrane pattern/container payload only; no real Windows window, no real IVSHMEM/GPU, no Wayland/KWin surface, no PC/VM)\n'
    %('snapshot' if verb==4 else 'pull-pixels',detail)).encode()
  body=(struct.pack('<i',0)
    +struct.pack('<6I',1,1,verb,0,1,len(text))+text+tail)
  return struct.pack('<II',87,len(body))+body
def conn(c):
  try:
    while True:
      hdr=b''
      while len(hdr)<8:
        chunk=c.recv(8-len(hdr))
        if not chunk: return
        hdr+=chunk
      svc,length=struct.unpack('<II',hdr); payload=b''
      while len(payload)<length:
        chunk=c.recv(length-len(payload))
        if not chunk: return
        payload+=chunk
      mode=open(d+'/mode').read().strip()
      seq=2 if mode=='torn2' else 1
      raw,ck=FRAMES[seq]
      if svc==86:
        rec=payload[4:].decode('ascii','replace')
        with open(d+'/requests.txt','a') as f:
          f.write('86 %s\n'%rec)
        c.sendall(shell_render())
      elif svc==87:
        verb=struct.unpack('<I',payload[4:8])[0]
        with open(d+'/requests.txt','a') as f:
          f.write('87 verb=%d\n'%verb)
        if verb==4:
          detail=('snapshot bound sid=%s session=1 profile=C:\\Users\\mikal established=false\n'
            'surface hwnd=7001 rail_surface=7001 seq=%d geometry=0,0 64x48 format=1 nonzero-pixels=3072 checksum=%08x frames=%d duplicates=0'
            %(SID,seq,ck,seq))
          c.sendall(frame_reply(4,detail))
        elif verb==5:
          detail=('pull bound sid=%s session=1 profile=C:\\Users\\mikal established=false\n'
            'pixels hwnd=7001 rail_surface=7001 seq=%d geometry=0,0 64x48 format=1 nonzero-pixels=3072 checksum=%08x pixel-bytes=%d'
            %(SID,seq,ck,len(raw)))
          tail=raw[:len(raw)//2] if mode=='torn2' else raw
          c.sendall(frame_reply(5,detail,tail))
  except OSError:
    pass
  finally:
    c.close()
srv=socket.socket(); srv.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1)
srv.bind(('127.0.0.1',0)); srv.listen(4)
open(d+'/port','w').write(str(srv.getsockname()[1]))
while True:
  c,_=srv.accept()
  threading.Thread(target=conn,args=(c,),daemon=True).start()
STUBEOF
  TPID=$!
  wait_grep "." "$TT/port"
  TPORT=$(cat "$TT/port")
  WAYLAND_DISPLAY=wh-test-$$ \
    RT_WINDOW_HOST_SEAT_ADDR=127.0.0.1:$TPORT \
    RT_FRAME_RELOAD_INTERVAL_MS=50 \
    timeout 15 ./build/wl_client 7000 > "$TT/client.log" 2>&1 &
  CPID=$!
  TCK1=$(cat "$TT/ck1")
  wait_grep "registry-frame committed hwnd=7001 seq=1 .*checksum=$TCK1 commits=1" "$TT/client.log"
  ok $? "torn-pull stub seq1 paints exact checksum=$TCK1"
  wait_grep "registry-frame unchanged hwnd=7001 seq=1 commits=1 unchanged=1 source=seat-svc87" "$TT/client.log"
  ok $? "torn-pull stub unchanged seq1 no recommit"
  echo torn2 > "$TT/mode"
  wait_grep "registry-frame refused hwnd=7001 reason=torn-frame seq=2 commits=1 refused=1 last-seq=1 source=seat-svc87" "$TT/client.log"
  ok $? "torn pull tail refused whole last good seq1 kept"
  sleep 0.4
  [ "$(grep -c 'registry-frame committed' "$TT/client.log")" = 1 ]
  ok $? "torn pull exactly 1 commit no fake repaint"
  wait $CPID; rc=$?
  grep -E 'registry-' "$TT/client.log"
  [ $rc = 0 ] && grep -q "registry-frame-seat done pulls=1 commits=1 refused=1 unchanged=1 input-queued=0 input-refused=0 source=seat-svc87 established=false" "$TT/client.log" && \
    grep -q "87 verb=4" "$TT/requests.txt" && \
    grep -q "87 verb=5" "$TT/requests.txt"
  ok $? "torn pull summary exact svc87 snapshot+pull on wire"
  kill $TPID 2>/dev/null
  kill $WPID 2>/dev/null
else
  echo "SKIP weston leg (not installed)"
fi

echo "WINDOW-HOST TESTS: PASS=$PASS FAIL=$FAIL"
[ $FAIL = 0 ]
