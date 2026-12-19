// GENERATED from schema/arm.capnp by codegen.py - do not edit

// Mirror of gen/arm.py wire format. Not run: no node in container.
export function encodeArm(seq, epoch, door, name, payload, sha256) {
  const nameB = Buffer.from(name);
  const segLen = 32 + nameB.length + payload.length + 32;
  const words = Math.ceil(segLen / 8);
  const out = Buffer.alloc(8 + words * 8);
  out.writeUInt32LE(0, 0); out.writeUInt32LE(words, 4);
  out.write("RTAR", 8); out.writeUInt16LE(1, 12); out.writeUInt16LE(door, 14);
  out.writeBigUInt64LE(BigInt(seq), 16); out.writeBigUInt64LE(BigInt(epoch), 24);
  out.writeUInt32LE(nameB.length, 32); out.writeUInt32LE(payload.length, 36);
  nameB.copy(out, 40); payload.copy(out, 40 + nameB.length);
  sha256.copy(out, 40 + nameB.length + payload.length);
  return out;
}
