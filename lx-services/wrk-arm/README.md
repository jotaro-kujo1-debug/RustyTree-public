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
restore key (CmSaveKey/CmRestoreKey/CmDumpKey),
save-merged-keys, query-multiple-value,
set-information-key (last-write-time + user flags),
move/compress (NtCompactKeys/NtCompressKey), and now
lock-key-for-write (NtLockRegistryKey).

## Lock-key-for-write closure (this lane)

Relevance, plain words: registry truth and locking
are core to one root/session/shell/profile — the
UE-V profile hive, NK arms and fences need a key
that can be locked against writes exactly like
Windows, or profile/session state races while
Windows apps run natively on Linux under one
coherent profile. Shell direction note (Mikal
2026-12-23): the shell behaves like DWM, not a WDM
driver; this lane builds no driver, registry arm
only.

Real `CmLockKcbForWrite` (cmapi.o, linked by the
value/query lanes but never exercised; verified in
tree before relying on it), own
NtLockRegistryKey-shaped wrapper in
`cm-lock-shims.c`, proof in `cm-lock-test.c`,
build/run `build-cm-lock.sh`. The real body has no
unlock counterpart: it tags the KCB read-only plus
no-delay-close and adds one artificial refcount so
the tag stays in memory; write blocking lives in
the tag's consumers (donor Nt layer / parse path
`CmIsKcbReadOnly` checks).

Proven (container Wine, SYSTEM hive copy only):
lock sets both ExtFlags bits with other bits
preserved and refcount +1 exact per call; second
lock succeeds again, refcount +1 again, bits
unchanged (no unlock verb in the donor contract);
locked key blocks writes — set-information
write-time and user-flags `STATUS_ACCESS_DENIED`,
real subkey create under the locked parent
`STATUS_ACCESS_DENIED` with the child staying
absent — while value query and existing-child open
stay exact; sibling key stays writable (per-KCB,
not global); closing/reopening the body in-process
keeps the same locked KCB (artificial refcount);
UserMode `STATUS_PRIVILEGE_NOT_HELD` (wins over
NULL body and deleted key, donor privilege-first
order), NULL/wrong-type body
`STATUS_INVALID_PARAMETER`, deleted key
`STATUS_KEY_DELETED` with bits/refcount unchanged.
Create 49 checks, verify (fresh process, reopen)
24 checks, both PASS: contents persist exact and
the lock tag does not persist (in-memory only,
donor semantics — set-information and subkey create
succeed again after reopen). Regression: move
142+53, setinfo 101+20, multi 145+119, merged
189+131, save/restore 157+58, load/unload 65+26
PASS, all at prior counts.

Not proven: set-value/delete-value/delete-key/
rename/save write-block arms on a locked key (only
set-information + subkey-create consumers proven),
real token/privilege checks (KernelMode membrane
stand-in; donor also requires SeLockMemoryPrivilege),
delayed-close rundown of the artificial refcount,
PC/NK guest behaviour, UE-V itself.

## Move/compress closure (previous lane)

Relevance, plain words: registry truth is core to one
root/session/shell/profile — UE-V profile hive and
fence profile need real NT registry semantics answered
by our arm, not stubs; move/compress are remaining cm
verbs.

Real `CmMoveKey` + `CmCompressKey` (cmapi.o, linked by
the value/query lanes but never exercised; both have
real donor bodies, unlike declaration-only
`CmReplaceKey`/`CmRenameValueKey`), own
NtCompactKeys/NtCompressKey-shaped wrappers in
`cm-move-shims.c`, proof in `cm-move-test.c`, build/run
`build-cm-move.sh`. Own cmsubs.c helpers the real
bodies call (`CmpRebuildKcbCache`,
`CmpCleanUpKCBCacheTable`,
`CmpSearchKeyControlBlockTree`; cmsubs.o duplicates
proven shims and cannot link) plus real
`CmpDoFileSetSize` (was a return-0 stub; compress
shrink truncation needs it), convert-list init in
`rt_cm_init_cmhive`, and a real `<hive>.LOG` handle in
the load shim (real `CmpOverwriteHive` writes the log
before the primary; log truncated on open, never
replayed — crash recovery still not proven).

Proven (container Wine, SYSTEM + DEFAULT hive copies
only): compact moves a stable key (values, 5000 B big
value checksum, subkey) to a new cell at/past donor
GrowOffset, exact via same body and reopened path;
two-key compact moves both to distinct new cells; root
in array `STATUS_INVALID_PARAMETER` recorded while the
other key still moves; volatile compact SUCCESS no-op
cell unchanged (deleted before flush — volatile
persistence across reopen not proven, donor cmchek
clearing not linked); deleted/different-hive pre-scan
`STATUS_KEY_DELETED`/`STATUS_INVALID_PARAMETER`,
nothing moves; count 0 SUCCESS, huge count/NULL
array/NULL/wrong-type entry
`STATUS_INVALID_PARAMETER`, UserMode
`STATUS_PRIVILEGE_NOT_HELD` even count 0 (donor
privilege-first). Compress: mounted DEFAULT bloated
to 692224 B stable, bloat deleted (free bins 643072,
over 25% level), real `CmCompressKey` shrinks stable
length to 49152, keeper exact via pre-existing body
and reopened path, file truncated to 53248 B exact;
second compress real `HvAutoCompressCheck` no-op
SUCCESS length unchanged; non-root
`STATUS_INVALID_PARAMETER`, deleted
`STATUS_KEY_DELETED` (wins over non-root), UserMode
`STATUS_PRIVILEGE_NOT_HELD` (wins over NULL),
NULL/wrong-type `STATUS_INVALID_PARAMETER`; master
SYSTEM root below compress level no-op SUCCESS length
unchanged (donor order: autocompress check before
master rejection). Create 142 checks, verify (fresh
process, reopen + remount) 53 checks, both PASS.
Regression: setinfo 101+20, multi 145+119, merged
189+131, save/restore 157+58, load/unload 65+26 PASS.

Not proven: symlink-key compact rejection, master
hive at/over compress level rejection arm, .LOG crash
recovery, volatile persistence across reopen, real
token/privilege checks (KernelMode membrane stand-in),
PC/NK guest behaviour, UE-V itself.

## Set-information-key closure (previous lane)

Relevance, plain words: registry truth is core to one
root/session/shell/profile — UE-V profile hive
semantics need exact NtSetInformationKey-class
behavior (last-write-time + user flags) answered by
the NK/WRK arm, not faked, so Windows apps see one
coherent registry on Linux.

Real `CmSetLastWriteTimeKey` + `CmSetKeyUserFlags`
(cmapi.o, linked by the value/query lanes but never
exercised), own NtSetInformationKey-shaped wrapper in
`cm-setinfo-shims.c`, proof in `cm-setinfo-test.c`,
build/run `build-cm-setinfo.sh`.

Proven (container Wine, SYSTEM hive copy only):
last-write-time sentinel/zero/max read back exact via
KeyBasicInformation; user flags 0/0x5/0xF/0 read back
exact via KeyFlagsInformation, node/KCB flag bits
12-15 packed with low bits preserved;
`CmSetKeyUserFlags` bumps LastWriteTime to system
time (window-checked, sentinel gone); invalid flag
bits `STATUS_INVALID_PARAMETER` with flags/time
unchanged; class/length contract
(`STATUS_INVALID_INFO_CLASS` /
`STATUS_INFO_LENGTH_MISMATCH`, validated before body
and mode, donor Nt order); UserMode
`STATUS_ACCESS_DENIED`, NULL/wrong-type body, NULL
info, read-only KCB `STATUS_ACCESS_DENIED`; deleted
key `STATUS_KEY_DELETED` both classes, deleted wins
over invalid flags (real body order). Flush +
fresh-process reopen: write-time sentinel and flags
0x5 persist exact on one key; flags 0xF and the
bumped system time persist on the other. Create 101
checks, verify 20 checks, both PASS. Regression:
multi 145+119, merged 189+131, save/restore 157+58,
load/unload 65+26 PASS.

Not proven: registry callbacks
(RegNtPre/PostSetInformationKey not fired by the
wrapper, same as the value lane), real token/access
checks (KernelMode membrane stand-in), PC/NK guest
behaviour, UE-V itself.

## Query-multiple-value closure (previous lane)

Relevance, plain words: registry truth is core to one
root/session/shell/profile — UE-V profile hive reads
need exact multi-value query semantics answered by the
NK/WRK arm, not faked, so Windows apps see one coherent
registry on Linux.

Real `CmQueryMultipleValueKey` (cmapi.o, linked by the
value lanes but never exercised), own
NtQueryMultipleValueKey-shaped wrapper in
`cm-multi-shims.c`, proof in `cm-multi-test.c`,
build/run `build-cm-multi.sh`.

Proven (container Wine, SYSTEM hive copy only): mixed
types/sizes exact incl. default value, zero-length,
unaligned lengths with ULONG-aligned DataOffsets and
untouched padding, duplicate + case-insensitive names,
custom type, 20000 B big-data value checksum; exact-fit
success; buffer-too-small `STATUS_BUFFER_OVERFLOW` with
exact used/required lengths, entries at/after the
overflow point untouched (even ones that would fit);
NULL-buffer zero-length sizing; NULL RequiredLength
both ways; missing value `STATUS_OBJECT_NAME_NOT_FOUND`
with both lengths untouched and earlier entries filled;
zero entries (incl. NULL arrays); deleted key
`STATUS_KEY_DELETED`. Wrapper negatives: UserMode
`STATUS_ACCESS_DENIED`, NULL/wrong-type body, NULL
entries/length/name, NULL buffer with nonzero length
`STATUS_INVALID_PARAMETER`, entry count over the donor
Nt cap `STATUS_INSUFFICIENT_RESOURCES`. Create 145
checks, verify (fresh process, reopen) 119 checks, both
PASS. Regression: merged 189+131, save/restore 157+58,
load/unload 65+26 PASS.

Not proven: registry callbacks
(RegNtPre/PostQueryMultipleValueKey not fired by the
wrapper, same as the value lane), real token/access
checks (KernelMode membrane stand-in), PC/NK guest
behaviour, UE-V itself.

## Save-merged-keys closure (earlier lane)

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

No further real-body cm verb is named open in this
README. `CmReplaceKey` and `CmRenameValueKey`
remain declaration-only in the WRK donor (cmp.h +
ntapi.c caller, no body), so they cannot be closed
by linking a real object; they would need own
implementation faithful to the NtReplaceKey /
NtRenameValueKey contracts, a separate decision —
not implemented in the lock lane. Next heartbeat
threads outside this arm, in standing order: seat
transport round-trip for svc81 fence, guest
agent/driver ring BAR, real .NET-to-.NET (PC only
on Mikal exact go-ahead), userspace shell
presenter/start, WinPriv+version guest, NK logon
arms.
