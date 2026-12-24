#!/usr/bin/env python3
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import explorer_split as es
import crop_present as cp
P = F = 0
def ck(name, cond):
    global P, F
    if cond: P += 1
    else: F += 1; print("FAIL", name)
def raises(fn):
    try: fn(); return False
    except ValueError: return True

pieces = es.layout()
by = {p["id"]: p for p in pieces}

# frame source records: one source, dirty in-bounds, no takeover
ck("frame-rec", cp.frame_record(1, 1, [(0, 860, 1600, 40)])
   == "frame|1|gen=1|source=wine-desktop|dirty=0,860,1600,40")
ck("frame-second-source-refused", raises(lambda:
   cp.frame_record(1, 1, [(0, 0, 10, 10)], source="retrobar")))
ck("frame-fullscreen-refused", raises(lambda:
   cp.frame_record(1, 1, [(0, 0, 10, 10)], desktop=(1920, 900))))
ck("frame-dirty-oob", raises(lambda:
   cp.frame_record(1, 1, [(0, 880, 100, 40)])))
ck("frame-bad-seq", raises(lambda: cp.frame_record(0, 1, [(0, 0, 1, 1)])))
ck("frame-no-dirty", raises(lambda: cp.frame_record(1, 1, [])))

# KWin piece shape: windowed, boss kwin, icons/fullscreen refused
sh = cp.kwin_piece_shape(by["taskbar"])
ck("kwin-argv", sh["argv"][:2] == ["rustytree-kwin-piece", "--id"]
   and "--windowed" in sh["argv"] and "kwin" in sh["argv"])
ck("kwin-record", sh["record"].startswith(
   "kwin-piece|taskbar|taskbar|place=0,1040,1700,40|")
   and sh["record"].endswith("boss=kwin|windowed"))
ck("kwin-icons-refused", raises(lambda: cp.kwin_piece_shape(by["icons"])))
big = dict(by["taskbar"], place=(0, 0, 1920, 1080))
ck("kwin-fullscreen-refused", raises(lambda: cp.kwin_piece_shape(big)))

# toggle off by default: no frame, no present, no inject
off = cp.CropPresenter(es.config(), es.Pager(es.layout()))
ck("off-frame-refused", raises(lambda: off.submit_frame(1, [(0, 860, 10, 40)])))
ck("off-present-refused", raises(lambda: off.present()))
ck("off-inject-refused", raises(lambda: off.inject("taskbar", 1, 1, 1)))
ck("ctor-fullscreen-refused", raises(lambda: cp.CropPresenter(
    {"virtual_desktop": True, "fullscreen": True}, es.Pager(es.layout()))))
ck("ctor-default-on-refused", raises(lambda: cp.CropPresenter(
    {"virtual_desktop": True, "virtual_desktop_default": True},
    es.Pager(es.layout()))))

# present: taskbar first, single seq/source, dirty-only, demand page
pg = es.Pager(es.layout())
pr = cp.CropPresenter(es.config(virtual_desktop=True), pg)
ck("present-no-frame", raises(lambda: pr.present()))
pr.submit_frame(1, [(0, 860, 1600, 40)])       # whole strip dirty
out = pr.present()
ck("present-taskbar-first", out[0].startswith("present|taskbar|seq=1|"))
ck("present-tray-second", out[1].startswith("present|tray|seq=1|"))
ck("present-popup-clean-undrawn", len(out) == 2
   and "start-popup" not in pg.resident)
ck("present-single-source", all(
   "source=wine-desktop|tear=single-source" in r for r in out))
ck("present-resident", pg.resident == {"taskbar", "tray"})
ck("present-dirty-subrect", "dirty=0,860,1380,40" in out[0]
   and "dirty=1380,860,220,40" in out[1])
pr.submit_frame(2, [(10, 400, 100, 50)])       # popup-only dirty
out2 = pr.present()
ck("present-popup-only", len(out2) == 1
   and out2[0].startswith("present|start-popup|seq=2|")
   and "dirty=10,400,100,50" in out2[0])
ck("present-requested-clean-skipped", pr.present(["taskbar"]) == [])
pr.submit_frame(3, [(0, 860, 100, 40)])
ck("present-clean-piece-empty", pr.present(["tray"]) == [])

# atomic batch: unknown/icons refuses whole, nothing presented
before = dict(pr.presented)
ck("present-unknown-refused", raises(lambda: pr.present(["taskbar", "nope"])))
ck("present-icons-refused", raises(lambda: pr.present(["icons"])))
ck("present-atomic", pr.presented == before)

# stale seq / generation refused whole
ck("stale-seq", raises(lambda: pr.submit_frame(3, [(0, 860, 10, 40)])))
ck("stale-seq-old", raises(lambda: pr.submit_frame(1, [(0, 860, 10, 40)])))
ck("stale-gen-frame", raises(lambda:
   pr.submit_frame(4, [(0, 860, 10, 40)], generation=99)))
ck("seq-not-consumed-by-refusal", pr.last_seq == 3)
pg.relayout(es.layout())                        # gen 2, residency cleared
ck("present-stale-gen-after-relayout", raises(lambda: pr.present()))
pr.submit_frame(4, [(0, 860, 1600, 40)])
ck("present-after-relayout", pr.present()[0].startswith(
   "present|taskbar|seq=4|gen=2|"))

# input injection records mapped coords, stale refused
r = pr.inject("taskbar", 850, 20, pg.generation, seq=4)
ck("inject-map", r == "inject|taskbar|click|left|explorer=690,880"
   "|gen=2|seq=4|route=explorer-input")
ck("inject-right-down", "|down|right|" in pr.inject(
   "tray", 110, 20, pg.generation, button="right", kind="down"))
ck("inject-stale-gen", pr.inject("taskbar", 1, 1, 1).startswith(
   "refused stale-generation"))
ck("inject-stale-seq", pr.inject("taskbar", 1, 1, pg.generation,
   seq=3).startswith("refused stale-frame-seq"))
ck("inject-bad-button", pr.inject("taskbar", 1, 1, pg.generation,
   button="side").startswith("refused bad-input"))
ck("inject-icons", pr.inject("icons", 1, 1, pg.generation)
   == "refused icons-are-kde drag=kde")
ck("inject-oob", pr.inject("taskbar", 99999, 1, pg.generation).startswith(
   "refused click-out-of-piece"))

recs = pr.records()
ck("records", recs[-1] == "established=false"
   and any(r.startswith("frame|4|gen=2|") for r in recs)
   and any(r == "presented|taskbar|seq=4|source=wine-desktop"
           for r in recs))

print(f"crop-present PASS={P} FAIL={F}")
sys.exit(1 if F else 0)
