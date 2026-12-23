#!/usr/bin/env python3
"""ivshmem-server client prototype for the LX seat (host side).

Protocol (QEMU ivshmem spec, client-server): server sends one-way
messages, each a single 8-byte little-endian signed number, optionally
with one fd via SCM_RIGHTS. On connect, in order:
  1. protocol version (0)
  2. own peer ID (0..65535)
  3. -1 + shared-memory fd
  4. per existing peer: peer ID repeated N times, one eventfd each
     (for interrupting that peer, vectors 0..N-1)
  5. own ID repeated N times, one eventfd each
     (for receiving interrupts, vectors 0..N-1)
Later: peer ID + fd group = connect, peer ID alone = disconnect.
Ring a peer: write native u64 1 to its eventfd. Receive: drain u64s.

Membrane honest: prototype only. No ivshmem-server, QEMU, or guest has
run against this. Doorbell is a hint; ring head/tail stays truth and
polling fallback is permanent (wait_wake polls when no eventfd fires).
"""
import array
import os
import select
import socket
import struct
import time

VECTORS = 2            # 0=dispatch ready, 1=reverse ready
PROTOCOL_VERSION = 0
MAX_PEER_ID = 65535

# Ring-header peer publish (prototype offsets in the 4096B header,
# after lxring v2 fields ending at offset 36). Integration must
# reserve these in lx-direct before anything reads them.
OFF_HOST_PEER_ID = 40    # u32, 0xFFFFFFFF = unpublished
OFF_GUEST_PEER_ID = 44   # u32
OFF_DOORBELL_FLAGS = 48  # u32 bit0 host client up, bit1 guest known
OFF_PEER_GENERATION = 52  # u32, bumps on every publish
UNPUBLISHED = 0xFFFFFFFF


class ProtocolError(Exception):
    pass


def recv_message(sock):
    """One 8-byte LE signed message + optional SCM_RIGHTS fd."""
    fds = array.array("i")
    msg, anc, _flags, _addr = sock.recvmsg(
        8, socket.CMSG_LEN(fds.itemsize))
    if len(msg) != 8:
        raise ProtocolError(f"short message {len(msg)} bytes (server gone?)")
    fd = None
    for level, typ, data in anc:
        if level == socket.SOL_SOCKET and typ == socket.SCM_RIGHTS:
            got = array.array("i")
            got.frombytes(data[:len(data) - (len(data) % got.itemsize)])
            if len(got) > 1:
                for extra in got[1:]:
                    os.close(extra)
                raise ProtocolError("more than one fd in one message")
            if got:
                fd = got[0]
    return struct.unpack("<q", msg)[0], fd


def send_message(sock, value, fd=None):
    """Test/server-side helper: same wire shape."""
    data = struct.pack("<q", value)
    if fd is None:
        sock.sendall(data)
    else:
        sock.sendmsg([data], [(socket.SOL_SOCKET, socket.SCM_RIGHTS,
                               array.array("i", [fd]))])


class IvshmemClient:
    def __init__(self, sock, vectors=VECTORS):
        self.sock = sock
        self.vectors = vectors
        self.own_id = None
        self.shm_fd = None
        self.peer_fds = {}    # peer_id -> [eventfd per vector] (ring them)
        self.recv_fds = []    # own eventfds per vector (they ring us)

    def _expect(self, what):
        value, fd = recv_message(self.sock)
        return value, fd

    def handshake(self):
        version, fd = self._expect("version")
        if fd is not None:
            os.close(fd)
            raise ProtocolError("version message carried an fd")
        if version != PROTOCOL_VERSION:
            raise ProtocolError(f"protocol version {version}, want 0; fail closed")
        own, fd = self._expect("own id")
        if fd is not None or not (0 <= own <= MAX_PEER_ID):
            if fd is not None:
                os.close(fd)
            raise ProtocolError(f"bad own id {own}")
        self.own_id = own
        marker, fd = self._expect("shm")
        if marker != -1 or fd is None:
            if fd is not None:
                os.close(fd)
            raise ProtocolError(f"shm message {marker} fd={fd}, want -1 + fd")
        self.shm_fd = fd
        # Existing-peer groups, then own setup group. A group is the
        # same ID repeated `vectors` times, one fd each. Own group
        # ends the initial burst.
        while True:
            first, fd = self._expect("peer/setup group")
            if fd is None:
                raise ProtocolError(f"initial group id {first} without fd")
            group = [fd]
            for _ in range(self.vectors - 1):
                again, fd = self._expect("group continuation")
                if again != first or fd is None:
                    if fd is not None:
                        os.close(fd)
                    raise ProtocolError(
                        f"group id changed {first}->{again} mid-group")
                group.append(fd)
            if first == self.own_id:
                self.recv_fds = group
                return self
            if not (0 <= first <= MAX_PEER_ID):
                for f in group:
                    os.close(f)
                raise ProtocolError(f"bad peer id {first}")
            self.peer_fds[first] = group

    def handle_later_message(self):
        """One post-handshake server message: connect group or disconnect.
        Returns ('connect', peer) or ('disconnect', peer)."""
        peer, fd = recv_message(self.sock)
        if not (0 <= peer <= MAX_PEER_ID) or peer == self.own_id:
            if fd is not None:
                os.close(fd)
            raise ProtocolError(f"bad later peer id {peer}")
        if fd is None:
            for f in self.peer_fds.pop(peer, []):
                os.close(f)
            return ("disconnect", peer)
        group = [fd]
        for _ in range(self.vectors - 1):
            again, fd = recv_message(self.sock)
            if again != peer or fd is None:
                if fd is not None:
                    os.close(fd)
                raise ProtocolError("connect group id changed mid-group")
            group.append(fd)
        for f in self.peer_fds.get(peer, []):
            os.close(f)
        self.peer_fds[peer] = group
        return ("connect", peer)

    def ring(self, peer, vector=0):
        """Ring peer's vector. False = no doorbell; caller polls instead.
        Never raises for absent peer/vector (fallback is normal)."""
        fds = self.peer_fds.get(peer)
        if not fds or not (0 <= vector < len(fds)):
            return False
        try:
            os.write(fds[vector], struct.pack("=Q", 1))
            return True
        except OSError:
            return False

    def drain(self):
        """Drain pending receive eventfds; returns vectors that fired."""
        fired = []
        for vector, fd in enumerate(self.recv_fds):
            try:
                while True:
                    data = os.read(fd, 8)
                    if len(data) < 8:
                        break
                    if vector not in fired:
                        fired.append(vector)
            except BlockingIOError:
                pass
            except OSError:
                pass
        return fired

    def wait_wake(self, timeout_s, poll_fn, poll_interval_s=0.005):
        """Wait for doorbell or poll_fn() truth, bounded. Returns
        ('doorbell', [vectors]) or ('poll', True) or ('timeout', None).
        Polling runs regardless: interrupt is a hint, ring is truth."""
        for fd in self.recv_fds:
            os.set_blocking(fd, False)
        deadline = time.monotonic() + timeout_s
        while True:
            if poll_fn():
                return ("poll", True)
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                return ("timeout", None)
            wait = min(poll_interval_s, remaining)
            if self.recv_fds:
                ready, _, _ = select.select(self.recv_fds, [], [], wait)
                if ready:
                    fired = self.drain()
                    if poll_fn():
                        return ("doorbell", fired)
                    # Spurious/early hint: keep waiting, bounded.
                    continue
            else:
                time.sleep(wait)

    def publish_peer_ids(self, ring, guest_peer_id=None):
        """Write peer IDs into ring header (bytearray/mmap, >=56 bytes).
        Guest learns host ID here instead of fixed connect order."""
        if len(ring) < OFF_PEER_GENERATION + 4:
            raise ProtocolError("ring too small for peer publish")
        guest = UNPUBLISHED if guest_peer_id is None else guest_peer_id
        flags = 1 | (2 if guest_peer_id is not None else 0)
        generation = struct.unpack_from("<I", ring, OFF_PEER_GENERATION)[0] + 1
        struct.pack_into("<I", ring, OFF_HOST_PEER_ID, self.own_id)
        struct.pack_into("<I", ring, OFF_GUEST_PEER_ID, guest)
        struct.pack_into("<I", ring, OFF_DOORBELL_FLAGS, flags)
        struct.pack_into("<I", ring, OFF_PEER_GENERATION, generation)
        return generation

    def close(self):
        for fds in self.peer_fds.values():
            for f in fds:
                try:
                    os.close(f)
                except OSError:
                    pass
        self.peer_fds.clear()
        for f in self.recv_fds:
            try:
                os.close(f)
            except OSError:
                pass
        self.recv_fds = []
        if self.shm_fd is not None:
            try:
                os.close(self.shm_fd)
            except OSError:
                pass
            self.shm_fd = None


def read_peer_ids(ring):
    host, guest, flags, generation = struct.unpack_from(
        "<IIII", ring, OFF_HOST_PEER_ID)
    return {"host": None if host == UNPUBLISHED else host,
            "guest": None if guest == UNPUBLISHED else guest,
            "flags": flags, "generation": generation}
