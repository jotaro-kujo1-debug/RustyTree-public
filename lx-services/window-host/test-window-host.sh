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
         frame-pointer record_pointer check_pixel_file; do
  grep -q "$s" wl_client.c; ok $? "frame mode uses $s"
done
# frame env misuse refuses before any display, rc=1 plain
out=$(RT_FRAME_POINTER_FILE=/tmp/x ./build/wl_client --once 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q "without RT_FRAME_PIXEL_FILE"; ok $? "pointer file without pixel file refuses"
out=$(RT_FRAME_PIXEL_FILE=/tmp/x RT_FRAME_RELOAD_INTERVAL_MS=1 ./build/wl_client --once 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q "RELOAD_INTERVAL_MS bad"; ok $? "bad reload interval refuses"
out=$(RT_FRAME_PIXEL_FILE=/tmp/x RT_FRAME_POINTER_TEST=1,1 ./build/wl_client --once 2>&1); rc=$?
[ $rc = 1 ] && echo "$out" | grep -q "POINTER_TEST bad"; ok $? "pointer test hook without pointer file refuses"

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
  kill $WPID 2>/dev/null
else
  echo "SKIP weston leg (not installed)"
fi

echo "WINDOW-HOST TESTS: PASS=$PASS FAIL=$FAIL"
[ $FAIL = 0 ]
