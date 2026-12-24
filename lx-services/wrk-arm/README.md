# wrk-arm — WRK cm registry arm (membrane)

Relevance, plain words: RustyTree runs Windows apps natively on
Linux under one root/session/shell/profile. UE-V profile
semantics and the NK arms need registry verbs answered by our
own arm off NK, NK upstream untouched. Each lane here links the
real WRK config object(s) (donor local/read-only, never
committed) with own glue replacing loud stubs, exact negatives,
flush + fresh-process reopen verify. Membrane only: container
Wine proof is not PC proof, not NK guest proof, no driver is
ready from this arm, RustyTree is not fully built.

Closed cm verbs, in order: parse/query, create/set-value,
enumerate/delete, query/flush, value set/query (all classes),
registry callbacks (CmRegisterCallbackEx arm), rename, notify
(CmNotifyChangeKey), key security, load/unload key, save/
restore key (CmSaveKey/CmRestoreKey/CmDumpKey), and now
save-merged-keys.

## Save-merged-keys closure (this lane)

Real `CmSaveMergedKeys` (cmsavres.o, linked by the save/restore
lane but never exercised) + real `CmpMergeKeyValues`/
`CmpCopySyncTree` (cmtrecpy.o), own NtSaveMergedKeys-shaped
wrapper in `cm-merged-shims.c`, proof in `cm-merged-test.c`,
build/run `build-cm-merged.sh`.

Proven (container Wine, SYSTEM + DEFAULT hive copies only):
high-precedence profile subtree in the mounted DEFAULT hive
merged over low-precedence base subtree in the SYSTEM copy,
saved regf major 1 minor 3, 16384 B, restored over junk
targets exact — high wins shared root/child/default values,
high-only and low-only values/subkeys both present, 5000 B
value checksum exact, junk value/subkey gone; swapped
precedence flips shared winners; source trees untouched.
Exact negatives: UserMode `STATUS_PRIVILEGE_NOT_HELD`, NULL
high/low/file and same-hive merge (both hives)
`STATUS_INVALID_PARAMETER`, deleted high/low
`STATUS_KEY_DELETED`. Create 189 checks, verify (fresh
process, remount) 131 checks, both PASS. Regression:
save/restore 157+58 PASS, load/unload 65+26 PASS.

Not proven: NOLAZY-dirty hive rejection arm, .LOG crash
recovery, real token/privilege checks (KernelMode membrane
stand-in), PC/NK guest behaviour, UE-V itself.

## Next seam

`CmQueryMultipleValueKey` (real body in already-linked
cmapi.o, unexercised). Note: `CmReplaceKey` and
`CmRenameValueKey` are declaration-only in the WRK donor
(cmp.h + ntapi.c caller, no body), so they cannot be closed
by linking a real object; they would need own implementation
faithful to the NtReplaceKey contract, a separate decision.
