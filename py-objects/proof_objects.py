"""Real-run proof: python3 proof_objects.py"""

import threading

from rustytree_objects import (
    STATUS_ABANDONED,
    STATUS_INVALID_HANDLE,
    STATUS_OBJECT_NAME_COLLISION,
    STATUS_SUCCESS,
    NtStatusError,
    ObjectManager,
)

om = ObjectManager()

# Named tree, same shape as the NK driver pod proof.
driver = om.create("Driver", "\\Driver\\RustyEcho")
device = om.create("Device", "\\Device\\RustyEcho0", driver="\\Driver\\RustyEcho")
print("names:", om.list_names())
print("device:", om.query(device))

# Open by name + duplicate: refcount tracks every handle.
opened = om.open("\\Device\\RustyEcho0")
dup = om.duplicate(opened)
print("refcount with 3 handles + directory:", om.query(device)["refcount"])

# Collision is an honest error, not a silent overwrite.
try:
    om.create("Device", "\\Device\\RustyEcho0")
    print("collision: NOT DETECTED (bug)")
except NtStatusError as e:
    assert e.status == STATUS_OBJECT_NAME_COLLISION
    print("collision: STATUS_OBJECT_NAME_COLLISION ok")

# Stale handle after close + slot reuse must not alias the new object.
om.close(dup)
stale = om.create_event()
om.close(stale)
reused = om.create("Event", "\\BaseNamedObjects\\ReusedSlot")
try:
    om.query(stale)
    print("stale handle: ALIASED (bug)")
except NtStatusError as e:
    assert e.status == STATUS_INVALID_HANDLE
    print("stale handle: STATUS_INVALID_HANDLE ok, reused slot is", om.query(reused)["name"])

# Event wait/set across threads.
ev = om.create_event("\\BaseNamedObjects\\PaintDone")
threading.Timer(0.05, om.set_event, args=(ev,)).start()
print("event wait status: 0x%08X" % om.wait(ev, timeout=2))

# Mutant recursion + abandonment on owner death.
mut = om.create_mutant("\\BaseNamedObjects\\SessionLock")
print("mutant acquire: 0x%08X" % om.wait(mut, timeout=1))
print("mutant recursive acquire: 0x%08X" % om.wait(mut, timeout=1))
om.release_mutant(mut)
om.release_mutant(mut)

holder = {}

def hold_and_die():
    h = om.open("\\BaseNamedObjects\\SessionLock")
    holder["status"] = om.wait(h, timeout=1)
    holder["tid"] = threading.get_ident()
    # thread exits without releasing: owner death

t = threading.Thread(target=hold_and_die)
t.start()
t.join()
print("holder acquired: 0x%08X, died holding it" % holder["status"])
print("abandoned mutants swept:", om.abandon_mutants_of(holder["tid"]))
status = om.wait(mut, timeout=1)
print("next acquire: 0x%08X (STATUS_ABANDONED expected)" % status)
assert status == STATUS_ABANDONED
om.release_mutant(mut)
print("mutant recovered, acquire again: 0x%08X" % om.wait(mut, timeout=1))
om.release_mutant(mut)

for h in (driver, device, reused, ev, mut):
    om.make_temporary(h)
for h in (driver, device, opened, reused, ev, mut):
    om.close(h)
print("remaining names:", om.list_names())
print("PROOF OK")
