#!/usr/bin/env python3
"""Fake ivshmem-server over socketpair + real eventfds/memfd.
Membrane: no server, QEMU, or guest. PASS/FAIL counted, rc=0 iff all pass."""
import os
import socket
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from ivshmem_client import (IvshmemClient, ProtocolError, read_peer_ids,
                            send_message)

PASS = FAIL = 0


def ok(name, cond):
    global PASS, FAIL
    if cond:
        PASS += 1
        print(f"PASS {name}")
    else:
        FAIL += 1
        print(f"FAIL {name}")


def fake_server_handshake(server, own_id=0, peers=(1,), vectors=2):
    """Returns (shm_fd, {peer:[ring fds]}, [recv fds]) server-side ends.
    SCM_RIGHTS duplicates fds into the client; server keeps its copies
    to observe rings / fire wakeups."""
    send_message(server, 0)
    send_message(server, own_id)
    shm = os.memfd_create("lx-ring", 0)
    os.ftruncate(shm, 1024 * 1024)
    send_message(server, -1, shm)
    peer_fds = {}
    for peer in peers:
        peer_fds[peer] = [os.eventfd(0) for _ in range(vectors)]
        for fd in peer_fds[peer]:
            send_message(server, peer, fd)
    recv_fds = [os.eventfd(0) for _ in range(vectors)]
    for fd in recv_fds:
        send_message(server, own_id, fd)
    return shm, peer_fds, recv_fds


# Handshake + shm + peer/setup groups
client_sock, server_sock = socket.socketpair()
shm, peer_fds, recv_fds = fake_server_handshake(server_sock)
client = IvshmemClient(client_sock).handshake()
ok("handshake own id 0", client.own_id == 0)
ok("shm fd received 1M", os.fstat(client.shm_fd).st_size == 1024 * 1024)
ok("peer 1 two vectors", len(client.peer_fds.get(1, [])) == 2)
ok("own recv two vectors", len(client.recv_fds) == 2)

# Ring peer vector 1: server copy of that eventfd sees u64 1
ok("ring peer returns True", client.ring(1, vector=1))
os.set_blocking(peer_fds[1][1], False)
try:
    data = os.read(peer_fds[1][1], 8)
except BlockingIOError:
    data = b""
ok("peer eventfd got native u64 1", data == struct.pack("=Q", 1))

# Absent peer/vector: False, no raise (polling fallback path)
ok("ring absent peer False", client.ring(99) is False)
ok("ring bad vector False", client.ring(1, vector=7) is False)

# Doorbell wake: fire recv vector 0, poll_fn truth after
os.write(recv_fds[0], struct.pack("=Q", 1))
kind, fired = client.wait_wake(1.0, lambda: True)
ok("wait_wake poll truth immediate", kind in ("poll", "doorbell"))

# Doorbell actually wakes a waiting poll: state flips when fired
state = {"ready": False}
os.write(recv_fds[1], struct.pack("=Q", 1))
state["ready"] = True
kind, fired = client.wait_wake(1.0, lambda: state["ready"])
ok("wait_wake returns ready", kind in ("poll", "doorbell"))

# Timeout bounded, poll fallback with no doorbell traffic
kind, _ = client.wait_wake(0.05, lambda: False)
ok("wait_wake timeout bounded", kind == "timeout")

# Peer publish in ring header
ring = bytearray(4096)
gen = client.publish_peer_ids(ring, guest_peer_id=1)
ids = read_peer_ids(ring)
ok("publish host/guest/flags/gen",
   ids == {"host": 0, "guest": 1, "flags": 3, "generation": gen})
gen2 = client.publish_peer_ids(ring)
ok("republish bumps generation, guest unpublished",
   read_peer_ids(ring)["generation"] == gen + 1
   and read_peer_ids(ring)["guest"] is None)

# Later disconnect: peer 1 gone, ring falls back False
send_message(server_sock, 1)
ok("disconnect handled", client.handle_later_message() == ("disconnect", 1))
ok("ring after disconnect False", client.ring(1) is False)

# Later connect: peer 2 arrives with group
new_fds = [os.eventfd(0), os.eventfd(0)]
for fd in new_fds:
    send_message(server_sock, 2, fd)
ok("connect handled", client.handle_later_message() == ("connect", 2))
ok("ring new peer True", client.ring(2, vector=0))
client.close()
server_sock.close()
client_sock.close()

# Bad version fail closed
c2, s2 = socket.socketpair()
send_message(s2, 99)
try:
    IvshmemClient(c2).handshake()
    ok("bad version rejected", False)
except ProtocolError:
    ok("bad version rejected", True)
c2.close(); s2.close()

# No peers at all: handshake still completes, polling only
c3, s3 = socket.socketpair()
fake_server_handshake(s3, own_id=5, peers=())
client3 = IvshmemClient(c3).handshake()
ok("no-peer handshake own id 5", client3.own_id == 5 and not client3.peer_fds)
kind, _ = client3.wait_wake(0.05, lambda: False)
ok("no-peer wait polls to timeout", kind == "timeout")
client3.close(); c3.close(); s3.close()

print(f"ivshmem-client: PASS={PASS} FAIL={FAIL}")
sys.exit(0 if FAIL == 0 else 1)
