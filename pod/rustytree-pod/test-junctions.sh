#!/usr/bin/env bash
# Junction wiring tests. No container, no Windows, no real profile.
# Static checks prove the wiring shape; a bash mirror of the guest logic
# (symlinks standing in for junctions) proves idempotent + backup-rename.
# The guest .cmd actually running in Windows is PC proof, not done here.
set -uo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TMP="$(mktemp -d /tmp/rt-junctions-test.XXXXXX)"
trap 'rm -rf "$TMP"' EXIT
PASS=0; FAIL=0
ok()  { echo "PASS $1"; PASS=$((PASS+1)); }
bad() { echo "FAIL $1"; FAIL=$((FAIL+1)); }
has() { grep -qF "$2" "$HERE/$1"; }          # file, literal string
hasnt() { ! grep -qF "$2" "$HERE/$1"; }

# --- static: compose profile volume + env gate ---
has compose.yaml '${RT_PROFILE_DIR:-${HOME}/.local/share/rustytree/root/users/mikal}:/profile:Z' \
  && ok "compose mounts one-root profile at /profile" || bad "compose mounts one-root profile at /profile"
has compose.yaml 'RT_POD_PROFILE_SMB: "1"' \
  && ok "compose env gate RT_POD_PROFILE_SMB visible, default on" || bad "compose env gate RT_POD_PROFILE_SMB visible, default on"

# --- static: entrypoint smb arg, gated ---
has entrypoint.sh 'smb=/profile' \
  && ok "entrypoint shares /profile via qemu user-net smb=" || bad "entrypoint shares /profile via qemu user-net smb="
has entrypoint.sh 'PROFILE_SMB="${RT_POD_PROFILE_SMB:-1}"' \
  && ok "entrypoint honors RT_POD_PROFILE_SMB gate" || bad "entrypoint honors RT_POD_PROFILE_SMB gate"
has entrypoint.sh 'if [ "$PROFILE_SMB" = 1 ]' \
  && ok "smb arg only added when gate is 1" || bad "smb arg only added when gate is 1"

# --- static: Containerfile samba, named + commented ---
has Containerfile 'samba' \
  && ok "Containerfile installs samba (qemu smb= needs smbd)" || bad "Containerfile installs samba (qemu smb= needs smbd)"

# --- static: guest scripts shape ---
has guest/junctions.cmd 'mklink /J' \
  && ok "junctions.cmd uses mklink /J" || bad "junctions.cmd uses mklink /J"
has guest/junctions.cmd '\\10.0.2.4\qemu' \
  && ok "junctions.cmd targets \\\\10.0.2.4\\qemu share" || bad "junctions.cmd targets share"
has guest/junctions.cmd '.pre-junction-' \
  && ok "junctions.cmd renames existing folder to pre-junction backup" || bad "junctions.cmd renames existing folder to pre-junction backup"
has guest/junctions.cmd 'fsutil reparsepoint query' \
  && ok "junctions.cmd skips already-junctioned folders (idempotent)" || bad "junctions.cmd skips already-junctioned folders"
for name in Documents Desktop Pictures Music Videos Downloads "Saved Games"; do
  has guest/junctions.cmd "call :link" && grep -qF "$name" "$HERE/guest/junctions.cmd" \
    && ok "junctions.cmd covers $name" || bad "junctions.cmd covers $name"
done
has guest/unjunctions.cmd 'rmdir "%LOCAL%"' \
  && ok "unjunctions.cmd removes junction with plain rmdir" || bad "unjunctions.cmd removes junction with plain rmdir"
# No recursive delete on any profile path, in either guest script.
if grep -qiE '^[[:space:]]*(rmdir|rd|del|erase)[[:space:]].*/s' "$HERE/guest/junctions.cmd" "$HERE/guest/unjunctions.cmd"; then
  bad "no recursive delete in guest scripts"
else
  ok "no recursive delete in guest scripts"
fi
# No delete verb at all in junctions.cmd (rename-never-delete).
if grep -qiE '^[[:space:]]*(del|erase|rmdir|rd)[[:space:]]' "$HERE/guest/junctions.cmd"; then
  bad "junctions.cmd never deletes"
else
  ok "junctions.cmd never deletes"
fi

# --- static: pod.sh creates + prints profile ---
has pod.sh 'PROFILE="${RT_PROFILE_DIR:-$HOME/.local/share/rustytree/root/users/mikal}"' \
  && ok "pod.sh knows one-root profile path" || bad "pod.sh knows one-root profile path"
grep -q 'mkdir -p .*"\$PROFILE"' "$HERE/pod.sh" \
  && ok "pod.sh up creates profile dir" || bad "pod.sh up creates profile dir"
# check/status print it (status calls check): run check on dummy storage.
out=$(RT_POD_STORAGE="$TMP/storage" RT_PROFILE_DIR="$TMP/profile" bash "$HERE/pod.sh" check 2>&1)
echo "$out" | grep -q "profile (one-root.*$TMP/profile" \
  && ok "pod.sh check prints profile path" || bad "pod.sh check prints profile path"

# --- static: nothing bound to 0.0.0.0 anywhere in the pod ---
if grep -rn '0\.0\.0\.0' "$HERE/compose.yaml" "$HERE/entrypoint.sh" "$HERE/pod.sh" "$HERE/Containerfile" "$HERE/guest/" 2>/dev/null | grep -vq 'nothing.*0\.0\.0\.0\|never.*0\.0\.0\.0'; then
  bad "no 0.0.0.0 binds in pod wiring"
else
  ok "no 0.0.0.0 binds in pod wiring"
fi

# --- static: compose YAML still parses, profile volume + env present ---
python3 - "$HERE/compose.yaml" <<'PY' && ok "compose YAML valid with profile volume + env" || bad "compose YAML valid with profile volume + env"
import sys, yaml
d = yaml.safe_load(open(sys.argv[1]))
svc = d["services"]["windows"]
assert any(v.endswith(":/profile:Z") for v in svc["volumes"]), svc["volumes"]
assert svc["environment"]["RT_POD_PROFILE_SMB"] == "1"
assert all(p.startswith("127.0.0.1:") for p in svc["ports"]), svc["ports"]
PY

bash -n "$HERE/entrypoint.sh" && bash -n "$HERE/pod.sh" \
  && ok "entrypoint + pod.sh syntax valid" || bad "entrypoint + pod.sh syntax valid"

# --- logic mirror: same rules as junctions.cmd, symlinks for junctions ---
# link_one <name>: skip if link, mkdir target, rename real dir to
# <name>.pre-junction-<stamp> (never delete), then link.
GUEST="$TMP/guest-profile"; SHARE="$TMP/linux-profile"; STAMP="20261221-170000"
mkdir -p "$GUEST" "$SHARE"
link_one() {
  local name="$1" local_p="$GUEST/$1" target="$SHARE/$1"
  [ -L "$local_p" ] && { echo "$name: already a junction, skipped."; return 0; }
  mkdir -p "$target"
  if [ -d "$local_p" ]; then mv "$local_p" "$GUEST/$name.pre-junction-$STAMP"; fi
  ln -s "$target" "$local_p"
  echo "$name: junction -> $target"
}
unlink_one() {
  local name="$1" local_p="$GUEST/$1"
  [ -L "$local_p" ] || { echo "$name: not a junction, left alone."; return 0; }
  rm "$local_p"   # removes the sign only, never the target
  local backup
  backup=$(ls -d "$GUEST/$name".pre-junction-* 2>/dev/null | head -1)
  [ -n "$backup" ] && mv "$backup" "$local_p"
  echo "$name: junction removed."
}

# Existing real Documents with a file in it; Desktop absent entirely.
mkdir -p "$GUEST/Documents"; echo "guest note" > "$GUEST/Documents/note.txt"
mkdir -p "$SHARE/Documents"; echo "linux note" > "$SHARE/Documents/linux.txt"

link_one Documents >/dev/null
[ -L "$GUEST/Documents" ] && ok "mirror: Documents became a link" || bad "mirror: Documents became a link"
[ -f "$GUEST/Documents/linux.txt" ] && ok "mirror: guest sees Linux-side file through link" || bad "mirror: guest sees Linux-side file through link"
[ -f "$GUEST/Documents.pre-junction-$STAMP/note.txt" ] \
  && ok "mirror: old real folder renamed, file intact (never deleted)" \
  || bad "mirror: old real folder renamed, file intact (never deleted)"

link_one Desktop >/dev/null
[ -L "$GUEST/Desktop" ] && [ -d "$SHARE/Desktop" ] \
  && ok "mirror: absent folder gets target created + link" || bad "mirror: absent folder gets target created + link"

# Idempotent: second run skips, backup not renamed again, link unchanged.
out=$(link_one Documents)
echo "$out" | grep -q "already a junction, skipped" \
  && ok "mirror: second run skips (idempotent)" || bad "mirror: second run skips (idempotent)"
[ ! -e "$GUEST/Documents.pre-junction-$STAMP.pre-junction-$STAMP" ] \
  && ok "mirror: backup not re-renamed on second run" || bad "mirror: backup not re-renamed on second run"

# Write through the link lands on the Linux side: one copy, no sync.
echo "save game" > "$GUEST/Documents/save.dat"
[ -f "$SHARE/Documents/save.dat" ] \
  && ok "mirror: write through link is the Linux-side file (one copy)" \
  || bad "mirror: write through link is the Linux-side file (one copy)"

# Reverse: sign removed, backup restored, Linux-side files untouched.
unlink_one Documents >/dev/null
[ ! -L "$GUEST/Documents" ] && [ -f "$GUEST/Documents/note.txt" ] \
  && ok "mirror: unjunction restores pre-junction folder" || bad "mirror: unjunction restores pre-junction folder"
[ -f "$SHARE/Documents/save.dat" ] && [ -f "$SHARE/Documents/linux.txt" ] \
  && ok "mirror: unjunction leaves Linux-side files untouched" || bad "mirror: unjunction leaves Linux-side files untouched"

echo "JUNCTION TESTS: $PASS PASS, $FAIL FAIL"
[ "$FAIL" = 0 ]
