#!/usr/bin/env python3
"""RustyTree Norn cache sync: GitHub pull -> runtime cache.

The stored cache is KNOWLEDGE, not authority. Entries are small
JSON records (program, epoch, dependency hash, record hash,
route, Grendels, NK process names) that a Norn learned from a
real NK/membrane run. They contain no Microsoft binaries, hives,
fonts, icons, product identifiers, secrets, handles, tokens, or
activation material, and they cannot widen what the membrane may
serve: the supervisor still gates every knock on epoch +
dependency hash + launch binding, and a stale or mismatched
entry falls back to NK/heart.

Sync shape (the weekend slice Norns patch on):

  learn (NK oracle + membrane run) -> export-result
    -> cache/entries/*.json + cache/manifest.json  (git, private)
    -> git pull on another machine / heartbeat lane
    -> apply: verify manifest hashes, atomically install into
       the runtime cache dir (default ~/.cache/rustytree/norn-cache)
    -> check: exact epoch/dep/record match or fallback (exit 3)

A `.brn` brain file is a local runtime artifact regenerated from
knowledge; the synced form is diffable JSON so a pull shows
exactly what a Norn learned. Binary `.brn` files are refused as
entries: opaque blobs cannot be audited in review.
"""
import argparse
import hashlib
import json
import os
import re
import shutil
import sys
import tempfile

SCHEMA = "rt-cache-manifest/1"
ENTRY_SCHEMA = "rt-cache-entry/1"
MAX_ENTRY_BYTES = 256 * 1024
_HEX64 = re.compile(r"^[0-9a-f]{64}$")
_PROGRAM = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}\.exe$")
_FORBIDDEN_KEY = re.compile(
    r"secret|password|credential|token|activation|product[_-]?key",
    re.IGNORECASE)
# Absolute host paths and Windows drive paths never sync: they are
# machine-local and leak layout. Logical names + hashes only.
_ABS_PATH = re.compile(r"(^|[\s\"'])(/[A-Za-z0-9._-]+/|[A-Za-z]:\\)")


class CacheError(Exception):
    pass


def _canonical(obj):
    return json.dumps(obj, sort_keys=True,
                      separators=(",", ":")).encode()


def _hash(obj):
    return hashlib.sha256(_canonical(obj)).hexdigest()


def _check_clean(obj, where="entry"):
    """Refuse anything that must never ride a git sync."""
    if isinstance(obj, dict):
        for k, v in obj.items():
            if _FORBIDDEN_KEY.search(str(k)):
                raise CacheError(f"{where}: forbidden key {k!r}")
            _check_clean(v, where)
    elif isinstance(obj, list):
        for v in obj:
            _check_clean(v, where)
    elif isinstance(obj, str):
        if _ABS_PATH.search(obj):
            raise CacheError(f"{where}: absolute path {obj!r}")
        if obj.lower().endswith((".brn", ".dll", ".sys", ".msi",
                                  ".iso", ".qcow2")):
            raise CacheError(f"{where}: binary artifact {obj!r}")


def validate_entry(entry):
    """Fail closed. Returns entry or raises CacheError."""
    if not isinstance(entry, dict):
        raise CacheError("entry: not an object")
    if len(_canonical(entry)) > MAX_ENTRY_BYTES:
        raise CacheError("entry: oversize")
    _check_clean(entry)
    if entry.get("schema") != ENTRY_SCHEMA:
        raise CacheError("entry: bad schema")
    if entry.get("authority") != "nk_heart":
        raise CacheError("entry: authority must stay nk_heart")
    if entry.get("cache_kind") != "knowledge_not_authority":
        raise CacheError("entry: cache_kind must be "
                         "knowledge_not_authority")
    if not _PROGRAM.match(entry.get("program") or ""):
        raise CacheError("entry: bad program")
    epoch = entry.get("epoch")
    if not isinstance(epoch, int) or isinstance(epoch, bool) \
            or epoch <= 0:
        raise CacheError("entry: bad epoch")
    for field in ("dependency_hash", "record_hash"):
        if not _HEX64.match(entry.get(field) or ""):
            raise CacheError(f"entry: bad {field}")
    if entry.get("route") not in ("native_string", "projection",
                                   "fallback_nk_heart"):
        raise CacheError("entry: bad route")
    # A synced entry can never claim heart-backed serve or a
    # complete NK session its own process list denies.
    if entry.get("heart_backed"):
        raise CacheError("entry: heart_backed claim refused; "
                         "only a live NK served-ack proves that")
    if entry.get("import_tier") not in (None, "observed_demoted"):
        raise CacheError("entry: imported tier must be "
                         "observed_demoted")
    procs = entry.get("nk_processes") or []
    if entry.get("session_complete") and not (
            {"userinit.exe", "explorer.exe"} <= set(procs)):
        raise CacheError("entry: session_complete denied by "
                         "its own nk_processes")
    body = {k: v for k, v in entry.items() if k != "entry_hash"}
    if entry.get("entry_hash") != _hash(body):
        raise CacheError("entry: entry_hash mismatch")
    return entry


def entry_from_result(result, source_name):
    """strings-live result.json -> one sanitized cache entry.

    Only learned knowledge crosses: hashes, route, process names,
    Grendels. Pixel counts and timings stay in the run evidence.
    """
    rec = result.get("record") or {}
    route = (result.get("route_charmap") or {}).get("route")
    entry = {
        "schema": ENTRY_SCHEMA,
        "program": (result.get("program") or "").lower(),
        "epoch": rec.get("epoch"),
        "dependency_hash": rec.get("dependency_hash"),
        "record_hash": rec.get("record_hash"),
        "authority": rec.get("authority"),
        "cache_kind": rec.get("cache_kind"),
        "route": route,
        "nk_processes": sorted(rec.get("nk_processes") or []),
        "grendels": sorted(rec.get("grendels") or []),
        "session_complete": bool(
            (rec.get("nkvc_correlation") or {})
            .get("session_complete_proven")),
        "heart_backed": False,
        # Imported knowledge lands demoted: a git pull never
        # imports authority or a promotion tier. Local shadow
        # verification against NK/heart re-earns trust.
        "import_tier": "observed_demoted",
        "mode": result.get("mode"),
        "source": os.path.basename(source_name),
    }
    entry["entry_hash"] = _hash(entry)
    return validate_entry(entry)


def _entry_name(entry):
    return (f"{entry['program'][:-4]}-epoch{entry['epoch']}-"
            f"{entry['record_hash'][:12]}.json")


def _atomic_write(path, data):
    directory = os.path.dirname(os.path.abspath(path))
    os.makedirs(directory, exist_ok=True)
    fd, tmp = tempfile.mkstemp(dir=directory, suffix=".tmp")
    try:
        with os.fdopen(fd, "wb") as f:
            f.write(data)
            f.flush()
            os.fsync(f.fileno())
        os.replace(tmp, path)
    except BaseException:
        try:
            os.unlink(tmp)
        except OSError:
            pass
        raise


def _load_manifest(cache_dir):
    path = os.path.join(cache_dir, "manifest.json")
    if not os.path.exists(path):
        return {"schema": SCHEMA, "entries": []}
    with open(path) as f:
        manifest = json.load(f)
    if manifest.get("schema") != SCHEMA:
        raise CacheError("manifest: bad schema")
    return manifest


def export_result(result_path, cache_dir):
    with open(result_path) as f:
        result = json.load(f)
    if not result.get("ok"):
        raise CacheError("export: result ok!=true; unproven "
                         "knowledge does not sync")
    entry = entry_from_result(result, result_path)
    name = _entry_name(entry)
    entries_dir = os.path.join(cache_dir, "entries")
    _atomic_write(os.path.join(entries_dir, name),
                  json.dumps(entry, indent=1, sort_keys=True)
                  .encode() + b"\n")
    manifest = _load_manifest(cache_dir)
    rows = [r for r in manifest["entries"] if r["file"] != name]
    rows.append({"file": name, "program": entry["program"],
                 "epoch": entry["epoch"],
                 "dependency_hash": entry["dependency_hash"],
                 "record_hash": entry["record_hash"],
                 "entry_hash": entry["entry_hash"]})
    rows.sort(key=lambda r: r["file"])
    manifest = {"schema": SCHEMA, "entries": rows}
    manifest["manifest_hash"] = _hash(
        {k: v for k, v in manifest.items()
         if k != "manifest_hash"})
    _atomic_write(os.path.join(cache_dir, "manifest.json"),
                  json.dumps(manifest, indent=1, sort_keys=True)
                  .encode() + b"\n")
    return {"exported": name, "entry_hash": entry["entry_hash"],
            "manifest_hash": manifest["manifest_hash"],
            "entries": len(rows)}


def verify(cache_dir):
    manifest = _load_manifest(cache_dir)
    expect = _hash({k: v for k, v in manifest.items()
                    if k != "manifest_hash"})
    if manifest.get("manifest_hash") != expect:
        raise CacheError("manifest: manifest_hash mismatch")
    seen = set()
    by_key = {}
    for row in manifest["entries"]:
        # Same program+epoch+dep with a divergent record is a
        # Grendel conflict, never last-writer-wins: refuse the
        # whole slice until shadow-verified against NK/heart.
        key = (row["program"], row["epoch"],
               row["dependency_hash"])
        if key in by_key and by_key[key] != row["record_hash"]:
            raise CacheError(
                f"manifest: conflicting records for {key}; "
                "quarantine, fallback NK/heart")
        by_key[key] = row["record_hash"]
        name = row["file"]
        if name in seen or os.path.basename(name) != name:
            raise CacheError(f"manifest: bad file {name!r}")
        seen.add(name)
        path = os.path.join(cache_dir, "entries", name)
        if not os.path.exists(path):
            raise CacheError(f"manifest: missing {name}")
        with open(path) as f:
            entry = validate_entry(json.load(f))
        for field in ("program", "epoch", "dependency_hash",
                      "record_hash", "entry_hash"):
            if entry[field] != row[field]:
                raise CacheError(
                    f"manifest: {name} {field} mismatch")
    on_disk = set(os.listdir(os.path.join(cache_dir, "entries"))) \
        if os.path.isdir(os.path.join(cache_dir, "entries")) \
        else set()
    extra = sorted(on_disk - seen)
    if extra:
        raise CacheError(f"manifest: unlisted entries {extra}")
    return {"verified": len(seen),
            "manifest_hash": manifest["manifest_hash"]}


def apply(cache_dir, runtime_dir, epoch=None):
    """git pull -> runtime: verify, then atomically install.

    Entries from another epoch are quarantined (listed, not
    installed): stale knowledge falls back to NK/heart, it is
    never silently served on a new epoch.
    """
    info = verify(cache_dir)
    manifest = _load_manifest(cache_dir)
    installed, quarantined = [], []
    os.makedirs(runtime_dir, exist_ok=True)
    for row in manifest["entries"]:
        if epoch is not None and row["epoch"] != epoch:
            quarantined.append(row["file"])
            continue
        src = os.path.join(cache_dir, "entries", row["file"])
        with open(src, "rb") as f:
            data = f.read()
        _atomic_write(os.path.join(runtime_dir, row["file"]), data)
        installed.append(row["file"])
    applied = {"schema": SCHEMA,
               "manifest_hash": info["manifest_hash"],
               "installed": sorted(installed),
               "quarantined_stale_epoch": sorted(quarantined),
               "epoch": epoch}
    _atomic_write(os.path.join(runtime_dir, "applied.json"),
                  json.dumps(applied, indent=1, sort_keys=True)
                  .encode() + b"\n")
    return applied


def check(runtime_dir, program, epoch, dependency_hash,
          record_hash):
    """Exact-match gate before a membrane serve. A miss is a
    fallback to NK/heart, never a serve on near knowledge."""
    if not os.path.isdir(runtime_dir):
        return {"match": False, "why": "no_runtime_cache"}
    for name in sorted(os.listdir(runtime_dir)):
        if not name.endswith(".json") or name == "applied.json":
            continue
        try:
            with open(os.path.join(runtime_dir, name)) as f:
                entry = validate_entry(json.load(f))
        except (CacheError, ValueError, OSError):
            return {"match": False,
                    "why": f"hostile_or_corrupt_entry:{name}"}
        if entry["program"] == program.lower() \
                and entry["epoch"] == epoch \
                and entry["dependency_hash"] == dependency_hash \
                and entry["record_hash"] == record_hash:
            return {"match": True, "file": name,
                    "route": entry["route"],
                    "entry_hash": entry["entry_hash"]}
    return {"match": False, "why": "no_exact_entry_fallback_nk_heart"}


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__)
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("export-result", "verify", "apply", "check"):
        p = sub.add_parser(name)
        p.add_argument("--cache-dir", default="cache")
        if name == "export-result":
            p.add_argument("result")
        if name == "apply":
            p.add_argument("--runtime-dir", default=os.path.expanduser(
                "~/.cache/rustytree/norn-cache"))
            p.add_argument("--epoch", type=int)
        if name == "check":
            p.add_argument("--runtime-dir", default=os.path.expanduser(
                "~/.cache/rustytree/norn-cache"))
            p.add_argument("--program", required=True)
            p.add_argument("--epoch", type=int, required=True)
            p.add_argument("--dep", required=True)
            p.add_argument("--record-hash", required=True)
    args = ap.parse_args(argv)
    try:
        if args.cmd == "export-result":
            out = export_result(args.result, args.cache_dir)
        elif args.cmd == "verify":
            out = verify(args.cache_dir)
        elif args.cmd == "apply":
            out = apply(args.cache_dir, args.runtime_dir,
                        epoch=args.epoch)
        else:
            out = check(args.runtime_dir, args.program, args.epoch,
                        args.dep, args.record_hash)
            print(json.dumps(out, sort_keys=True))
            return 0 if out["match"] else 3
    except CacheError as e:
        print(json.dumps({"error": str(e)}), file=sys.stderr)
        return 2
    print(json.dumps(out, sort_keys=True))
    return 0


if __name__ == "__main__":
    sys.exit(main())
