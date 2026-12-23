"""RustyTree NT object manager in Python.

Portable core: named object tree, generational handles, reference counting,
sync objects (event/mutant/semaphore) with NT-shaped semantics.
Python is the stagehand layer: orchestration, prototyping, shell scripting.
The Rust authority keeps the hot path; this mirrors its object rules so
scripts and tests speak the same object language.
"""

from __future__ import annotations

import threading
from dataclasses import dataclass, field

STATUS_SUCCESS = 0x00000000
STATUS_INVALID_HANDLE = 0xC0000008
STATUS_OBJECT_NAME_NOT_FOUND = 0xC0000034
STATUS_OBJECT_NAME_COLLISION = 0xC0000035
STATUS_ABANDONED = 0x00000080
STATUS_TIMEOUT = 0x00000102


class NtStatusError(Exception):
    def __init__(self, status: int, what: str = ""):
        self.status = status
        super().__init__(f"NTSTATUS 0x{status:08X} {what}".strip())


@dataclass
class NtObject:
    type_name: str
    name: str | None = None
    refcount: int = 0
    body: dict = field(default_factory=dict)
    _event: threading.Event = field(default_factory=threading.Event, repr=False)
    _owner: int | None = None  # mutant owner thread id


@dataclass(frozen=True)
class Handle:
    slot: int
    generation: int

    def __repr__(self) -> str:
        return f"Handle({self.slot}:{self.generation})"


class ObjectManager:
    """Generational handle table + named directory tree.

    A stale handle (slot reused after close) fails with
    STATUS_INVALID_HANDLE instead of aliasing the new object.
    """

    def __init__(self) -> None:
        self._slots: list[NtObject | None] = []
        self._generations: list[int] = []
        self._free: list[int] = []
        self._names: dict[str, NtObject] = {}
        self._lock = threading.RLock()

    # -- handle table -----------------------------------------------------
    def _insert(self, obj: NtObject) -> Handle:
        if self._free:
            slot = self._free.pop()
            self._generations[slot] += 1
        else:
            slot = len(self._slots)
            self._slots.append(None)
            self._generations.append(1)
        self._slots[slot] = obj
        obj.refcount += 1
        return Handle(slot, self._generations[slot])

    def _resolve(self, handle: Handle) -> NtObject:
        if (
            handle.slot >= len(self._slots)
            or self._generations[handle.slot] != handle.generation
            or self._slots[handle.slot] is None
        ):
            raise NtStatusError(STATUS_INVALID_HANDLE, f"stale {handle!r}")
        return self._slots[handle.slot]

    # -- named objects ----------------------------------------------------
    def create(self, type_name: str, name: str | None = None, **body) -> Handle:
        with self._lock:
            if name is not None and name in self._names:
                raise NtStatusError(STATUS_OBJECT_NAME_COLLISION, name)
            obj = NtObject(type_name=type_name, name=name, body=dict(body))
            if name is not None:
                self._names[name] = obj
                obj.refcount += 1  # directory holds a reference
            return self._insert(obj)

    def open(self, name: str) -> Handle:
        with self._lock:
            obj = self._names.get(name)
            if obj is None:
                raise NtStatusError(STATUS_OBJECT_NAME_NOT_FOUND, name)
            return self._insert(obj)

    def duplicate(self, handle: Handle) -> Handle:
        with self._lock:
            return self._insert(self._resolve(handle))

    def close(self, handle: Handle) -> None:
        with self._lock:
            obj = self._resolve(handle)
            self._slots[handle.slot] = None
            self._free.append(handle.slot)
            obj.refcount -= 1
            if obj.refcount == 0 and obj.name is not None:
                self._names.pop(obj.name, None)

    def make_temporary(self, handle: Handle) -> None:
        """Remove the directory name; object dies at last handle close."""
        with self._lock:
            obj = self._resolve(handle)
            if obj.name is not None and self._names.get(obj.name) is obj:
                del self._names[obj.name]
                obj.refcount -= 1
            obj.name = None

    def query(self, handle: Handle) -> dict:
        obj = self._resolve(handle)
        return {
            "type": obj.type_name,
            "name": obj.name,
            "refcount": obj.refcount,
            "body": dict(obj.body),
        }

    def list_names(self, prefix: str = "\\") -> list[str]:
        return sorted(n for n in self._names if n.startswith(prefix))

    # -- sync objects -----------------------------------------------------
    def create_event(self, name: str | None = None, signaled: bool = False) -> Handle:
        h = self.create("Event", name)
        if signaled:
            self._resolve(h)._event.set()
        return h

    def set_event(self, handle: Handle) -> None:
        self._resolve(handle)._event.set()

    def reset_event(self, handle: Handle) -> None:
        self._resolve(handle)._event.clear()

    def wait(self, handle: Handle, timeout: float | None = None) -> int:
        obj = self._resolve(handle)
        if obj.type_name == "Mutant":
            return self._acquire_mutant(obj, timeout)
        if obj._event.wait(timeout):
            return STATUS_SUCCESS
        return STATUS_TIMEOUT

    def create_mutant(self, name: str | None = None) -> Handle:
        h = self.create("Mutant", name)
        self._resolve(h)._event.set()  # unowned = signaled
        return h

    def _acquire_mutant(self, obj: NtObject, timeout: float | None) -> int:
        me = threading.get_ident()
        if obj._owner == me:
            obj.body["recursion"] = obj.body.get("recursion", 0) + 1
            return STATUS_SUCCESS
        if not obj._event.wait(timeout):
            return STATUS_TIMEOUT
        abandoned = obj.body.pop("abandoned", False)
        obj._event.clear()
        obj._owner = me
        obj.body["recursion"] = 1
        return STATUS_ABANDONED if abandoned else STATUS_SUCCESS

    def release_mutant(self, handle: Handle) -> None:
        obj = self._resolve(handle)
        if obj._owner != threading.get_ident():
            raise NtStatusError(STATUS_INVALID_HANDLE, "mutant not owned by caller")
        obj.body["recursion"] -= 1
        if obj.body["recursion"] == 0:
            obj._owner = None
            obj._event.set()

    def abandon_mutants_of(self, thread_id: int) -> int:
        """Owner thread died: its mutants become abandoned, next waiter
        gets STATUS_ABANDONED instead of hanging forever."""
        count = 0
        with self._lock:
            for obj in self._names.values():
                if obj.type_name == "Mutant" and obj._owner == thread_id:
                    obj._owner = None
                    obj.body["abandoned"] = True
                    obj.body["recursion"] = 0
                    obj._event.set()
                    count += 1
        return count
