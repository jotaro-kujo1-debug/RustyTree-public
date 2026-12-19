#!/usr/bin/env python3
import copy
import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import rt_cache_sync as cs

DEP = "a" * 64
REC = "b" * 64


def result(epoch=1, dep=DEP, rec=REC, ok=True):
    return {
        "ok": ok, "program": "charmap.exe",
        "mode": "membrane-only_live_leg_not_live_nk_strings",
        "record": {"epoch": epoch, "dependency_hash": dep,
                   "record_hash": rec, "authority": "nk_heart",
                   "cache_kind": "knowledge_not_authority",
                   "nk_processes": ["dwm.exe", "logonui.exe"],
                   "grendels": ["svchost.exe"],
                   "nkvc_correlation":
                       {"session_complete_proven": False}},
        "route_charmap": {"route": "native_string"},
    }


class CacheSyncTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.cache = os.path.join(self.tmp.name, "cache")
        self.runtime = os.path.join(self.tmp.name, "runtime")
        self.result_path = os.path.join(self.tmp.name, "result.json")
        with open(self.result_path, "w") as f:
            json.dump(result(), f)

    def tearDown(self):
        self.tmp.cleanup()

    def export(self):
        return cs.export_result(self.result_path, self.cache)

    def test_export_verify_apply_check_exact(self):
        out = self.export()
        self.assertEqual(out["entries"], 1)
        self.assertEqual(cs.verify(self.cache)["verified"], 1)
        applied = cs.apply(self.cache, self.runtime, epoch=1)
        self.assertEqual(len(applied["installed"]), 1)
        self.assertEqual(applied["quarantined_stale_epoch"], [])
        hit = cs.check(self.runtime, "charmap.exe", 1, DEP, REC)
        self.assertTrue(hit["match"])
        self.assertEqual(hit["route"], "native_string")

    def test_check_miss_is_fallback_not_serve(self):
        self.export()
        cs.apply(self.cache, self.runtime, epoch=1)
        for epoch, dep, rec in ((2, DEP, REC), (1, "c" * 64, REC),
                                (1, DEP, "d" * 64)):
            miss = cs.check(self.runtime, "charmap.exe",
                            epoch, dep, rec)
            self.assertFalse(miss["match"])

    def test_stale_epoch_quarantined_on_apply(self):
        self.export()
        applied = cs.apply(self.cache, self.runtime, epoch=2)
        self.assertEqual(applied["installed"], [])
        self.assertEqual(len(applied["quarantined_stale_epoch"]), 1)
        self.assertFalse(cs.check(self.runtime, "charmap.exe",
                                  1, DEP, REC)["match"])

    def test_unproven_result_refused(self):
        with open(self.result_path, "w") as f:
            json.dump(result(ok=False), f)
        with self.assertRaises(cs.CacheError):
            self.export()

    def test_tampered_entry_and_manifest_refused(self):
        self.export()
        name = os.listdir(os.path.join(self.cache, "entries"))[0]
        path = os.path.join(self.cache, "entries", name)
        entry = json.load(open(path))
        entry["route"] = "projection"  # hash no longer matches
        json.dump(entry, open(path, "w"))
        with self.assertRaises(cs.CacheError):
            cs.verify(self.cache)

    def test_hostile_claims_refused(self):
        entry = cs.entry_from_result(result(), "result.json")
        for mutate in (
                lambda e: e.update(heart_backed=True),
                lambda e: e.update(session_complete=True),
                lambda e: e.update(authority="membrane"),
                lambda e: e.update(source="/home/mikal/result.json"),
                lambda e: e.update(nk_processes=["x.dll"]),
                lambda e: e.update(token="abc")):
            bad = copy.deepcopy(entry)
            mutate(bad)
            bad["entry_hash"] = cs._hash(
                {k: v for k, v in bad.items() if k != "entry_hash"})
            with self.assertRaises(cs.CacheError):
                cs.validate_entry(bad)

    def test_unlisted_entry_refused(self):
        self.export()
        with open(os.path.join(self.cache, "entries",
                               "extra.json"), "w") as f:
            f.write("{}")
        with self.assertRaises(cs.CacheError):
            cs.verify(self.cache)


if __name__ == "__main__":
    unittest.main()
