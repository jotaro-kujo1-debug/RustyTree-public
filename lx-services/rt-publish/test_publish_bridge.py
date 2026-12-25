#!/usr/bin/env python3
# rt-publish catalog as shell menu/association source (membrane).
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)),
                                '..', 'plasma-shell'))
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)),
                                '..', 'app-catalog'))
import publish_bridge as pb, shell_bridge as b, plasma_shell, catalog
P = F = 0
def ck(name, cond):
    global P, F
    if cond: P += 1
    else: F += 1; print('FAIL', name)
def refused(fn):
    try: fn(); return False
    except ValueError: return True

# Same catalog shape as src/main.rs embedded CATALOG.
PUB = (
 'Notepad|C:\\Windows\\System32\\notepad.exe|{file}|C:\\Users\\mikal|'
 'notepad.exe,0|txt,log|text/plain|guest|rail|10|1\n'
 'WordPad|C:\\Program Files\\Windows NT\\Accessories\\wordpad.exe|'
 '{file}|C:\\Users\\mikal\\Documents|wordpad.exe,0|rtf,docx|'
 'application/rtf|guest|rail|20|1\n'
 'WriterMono|C:\\RustyTree\\apps\\writer.exe|--open {file}|'
 'C:\\Users\\mikal\\Documents|writer.exe,0|docx,odt|'
 'application/vnd.openxmlformats-officedocument.wordprocessingml.document'
 '|local|mono|5|1\n'
 'PaintMono|C:\\RustyTree\\apps\\paint.exe|{file}|'
 'C:\\Users\\mikal\\Pictures|paint.exe,0|png,bmp|image/png|'
 'demand|mono|10|1\n'
 'LegacyViewer|C:\\RustyTree\\apps\\legacy.exe|{file}|'
 'C:\\Users\\mikal|legacy.exe,0|xyz|application/x-legacy|'
 'guest|rail|10|0\n')
PROF = 'profile:mikal'
entries = pb.parse_publish_catalog(PUB)
ck('parse 5 entries', len(entries) == 5
   and entries[0]['id'] == 'notepad' and not entries[4]['enabled'])
cat_lines, assoc_lines = pb.publish_inputs(PUB, PROF)
apps = catalog.parse_records(cat_lines)
by = {a['id']: a for a in apps}
ck('menu source enabled only', sorted(by) == ['notepad', 'paintmono',
                                              'wordpad', 'writermono'])
ck('placement guest/local/demand sides',
   by['notepad']['sides'] == ('guest',)
   and by['writermono']['sides'] == ('host',)
   and by['paintmono']['sides'] == ('host', 'guest')
   and by['paintmono']['preferred'] == 'guest')
ck('one profile, save per app, icon carried',
   all(a['profile_ref'] == PROF for a in apps)
   and by['notepad']['save_ref'] == 'save:notepad'
   and by['notepad']['icon_ref'] == 'notepad.exe,0'
   and by['notepad']['icon_sha256'] == '-')
menu = catalog.menu_entries(apps)
ck('menu entries name order, no disabled',
   [m['label'] for m in menu] == ['Notepad', 'PaintMono',
                                  'WordPad', 'WriterMono'])
assocs = pb.parse_assoc_records(assoc_lines)
ck('assoc records incl disabled', len(assocs) == 9
   and any(a['ext'] == 'xyz' and not a['enabled'] for a in assocs))
ck('assoc roundtrip', [pb.assoc_line(a) for a in assocs] == assoc_lines)
ck('resolve txt notepad', pb.resolve_assoc(
   assocs, 'C:\\Users\\mikal\\note.txt')['id'] == 'notepad')
ck('resolve docx priority wordpad', pb.resolve_assoc(
   assocs, 'report.docx')['id'] == 'wordpad')
ck('resolve png demand paintmono', pb.resolve_assoc(
   assocs, 'shot.PNG')['id'] == 'paintmono')
ck('unknown ext refused', pb.resolve_assoc(
   assocs, 'thing.zzz')['refused'] == 'refused unknown-extension zzz')
ck('disabled ext refused', pb.resolve_assoc(
   assocs, 'old.xyz')['refused'] == 'refused disabled-extension xyz')
ck('no ext refused', not pb.resolve_assoc(assocs, 'README')['ok'])
ck('pipe file refused', not pb.resolve_assoc(assocs, 'a|b.txt')['ok'])
for name, bad in [
  ('field count', 'X|C:\\x.exe\n'),
  ('bad placement', PUB.replace('|guest|rail|10|1', '|mars|rail|10|1', 1)),
  ('bad window', PUB.replace('|guest|rail|10|1', '|guest|float|10|1', 1)),
  ('bad enabled', PUB.replace('|10|1\n', '|10|yes\n', 1)),
  ('bad priority', PUB.replace('|10|1\n', '|hi|1\n', 1)),
  ('dup name', PUB + PUB.splitlines()[0] + '\n'),
  ('relative exe', PUB.replace('C:\\Windows\\System32\\notepad.exe',
                               'notepad.exe')),
  ('unc exe', PUB.replace('C:\\Windows\\System32\\notepad.exe',
                          '\\\\evil\\share\\notepad.exe')),
  ('traversal exe', PUB.replace('C:\\Windows\\System32\\notepad.exe',
                                'C:\\Windows\\..\\notepad.exe')),
  ('outside root exe', PUB.replace('C:\\Windows\\System32\\notepad.exe',
                                   'D:\\Windows\\notepad.exe')),
  ('not exe', PUB.replace('notepad.exe|{file}', 'notepad.dll|{file}')),
  ('bad mime', PUB.replace('text/plain', 'textplain')),
  ('bad ext', PUB.replace('txt,log', 't xt,log')),
]:
    ck('refused ' + name, refused(
        lambda bad=bad: pb.parse_publish_catalog(bad)))
ck('dup assoc refused', refused(lambda: pb.parse_assoc_records(
   assoc_lines + assoc_lines[:1])))
ck('bad assoc refused', refused(lambda: pb.parse_assoc_line(
   'assoc|notepad|txt|10|2|text/plain')))

# Shell state carries menu + associations; sink double-clicks.
KW = [{'internalId': '{a1}', 'caption': 'Dolphin',
       'resourceClass': 'dolphin', 'active': True}]
G = ['win|hwnd:100|explorer|Home - File Explorer|0|rail:1']
t = b.build_state(G, KW, True, catalog_records=cat_lines,
                  assoc_records=assoc_lines)
st = plasma_shell.parse_state(t)
ck('state apps+assocs', len(st['apps']) == 4 and len(st['assocs']) == 9)
out = b.sink(t, 'open-file C:\\Users\\mikal\\my note.txt')
ck('open txt warm guest intent', out[0] == 'assoc|txt|notepad|'
   'text/plain established=false'
   and out[1].startswith('svc89 launch|notepad|guest|warm-guest|')
   and out[3] == 'file|C:\\Users\\mikal\\my note.txt')
out = b.sink(t, 'open-file report.docx')
ck('open docx priority in sink', '|wordpad|guest|' in out[1])
out = b.sink(t, 'open-file shot.png')
ck('open png demand auto guest awake', '|paintmono|guest|'
   'warm-guest|' in out[1])
ta = b.build_state(G, KW, False, catalog_records=cat_lines,
                   assoc_records=assoc_lines)
out = b.sink(ta, 'open-file shot.png')
ck('open png demand asleep instant host + file argv',
   '|paintmono|host|instant-local|' in out[1]
   and 'auto-host-guest-asleep' in out[1]
   and '--file' in out[4] and 'shot.png' in out[4])
ck('open guest-only asleep refused', b.sink(
   ta, 'open-file note.txt')[0].startswith('refused guest-asleep'))
ck('open right-click local refused guest-only', b.sink(
   t, 'open-file note.txt side=local')[0].startswith(
       'refused side-unavailable'))
ck('open unknown refused', b.sink(
   t, 'open-file thing.zzz') == ['refused unknown-extension zzz'])
ck('open disabled refused', b.sink(
   t, 'open-file old.xyz') == ['refused disabled-extension xyz'])
t0 = b.build_state(G, KW, True)
ck('open no associations refused', b.sink(
   t0, 'open-file note.txt') == ['refused no-associations'])
ck('launch from published menu', b.sink(
   t, 'launch writermono')[0].startswith(
       'svc89 launch|writermono|host|instant-local|'))
ck('enabled assoc unknown app refused whole', refused(lambda:
   b.build_state(G, KW, True, assoc_records=[
       'assoc|ghost|txt|10|1|text/plain'])))
ck('bad assoc in build refused whole', refused(lambda:
   b.build_state(G, KW, True, catalog_records=cat_lines,
                 assoc_records=['assoc|notepad|txt|x|1|text/plain'])))
ck('armed session without markers refused', b.sink(
   t, 'open-file note.txt',
   session={'session_id': 1, 'profile_ref': PROF}
   )[0] == 'refused missing-identity-marker')
print('PASS=%d FAIL=%d' % (P, F))
sys.exit(1 if F else 0)
