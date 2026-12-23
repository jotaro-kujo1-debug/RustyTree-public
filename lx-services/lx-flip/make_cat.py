#!/usr/bin/env python3
# make_cat.py - RustyTree lx-flip catalog generation + test signing.
# Own code. Container only: cert/key/catalog go to /tmp, never
# committed, driver never loaded, no guest. Gate step (2) in
# README.md test-signing gate; steps (3) TESTSIGNING guest and
# (4) PnP start remain unproven, PC only on Mikal exact go-ahead.
#
# Format facts (researched 2026-12-23, see README sources):
# .cat = PKCS#7 SignedData whose contentInfo type is the MS
# certificate trust list OID 1.3.6.1.4.1.311.10.1 and whose
# content is a CTL: subjectUsage (catalog list OID
# 1.3.6.1.4.1.311.12.1.1), listIdentifier, thisUpdate,
# subjectAlgorithm, trustedSubjects, optional ctlExtensions.
# Each subject: identifier = member hash (v2/SHA-256 catalog),
# attributes SET with a NameValue attribute
# (1.3.6.1.4.1.311.12.2.1: BMPString tag, INTEGER flags,
# OCTET STRING UTF-16LE value) naming the file, and an
# SpcIndirectDataContent attribute (1.3.6.1.4.1.311.2.1.4)
# whose data type is catalog-list-member-v2
# (1.3.6.1.4.1.311.12.1.3) and whose DigestInfo carries the
# member hash. Header OSAttr goes in ctlExtensions as a
# NameValue attribute, per the Microsoft MakeCat CDF example
# (CATATTR1=0x10010001:OSAttr:2:6.0).
# Member hash: flat SHA-256 for the INF; Authenticode SHA-256
# (checksum field and certificate-table entry excluded,
# sections hashed in raw-pointer order) for the PE .sys.
# Signing: osslsigncode re-signs catalog content with the test
# certificate (it cannot generate a catalog; this script is
# the MakeCat equivalent). Fail closed: missing tool = error.
import hashlib
import os
import struct
import subprocess
import sys
from datetime import datetime, timezone

OID_SIGNED_DATA = "1.2.840.113549.1.7.2"
OID_CTL = "1.3.6.1.4.1.311.10.1"
OID_CATALOG_LIST = "1.3.6.1.4.1.311.12.1.1"
OID_CATALOG_MEMBER_V2 = "1.3.6.1.4.1.311.12.1.3"
OID_NAME_VALUE = "1.3.6.1.4.1.311.12.2.1"
OID_MEMBER_INFO = "1.3.6.1.4.1.311.12.2.2"
OID_INDIRECT_DATA = "1.3.6.1.4.1.311.2.1.4"
OID_PE_IMAGE_DATA = "1.3.6.1.4.1.311.2.1.15"
OID_PAGE_HASH_V2 = "1.3.6.1.4.1.311.2.3.2"
# SpcSerializedObject class id for page hashes, and the SIP
# subject-type GUID carried in MemberInfo subguid.
PAGE_HASH_CLASS_ID = bytes.fromhex("a6b586d5b4a12466ae05a217da8e60d6")
SIP_SUBJECT_GUID = "{C689AAB8-8E78-11D0-8C47-00C04FC295EE}"
OID_SHA256 = "2.16.840.1.101.3.4.2.1"


def der_len(n):
    if n < 0x80:
        return bytes([n])
    b = n.to_bytes((n.bit_length() + 7) // 8, "big")
    return bytes([0x80 | len(b)]) + b


def tlv(tag, content):
    return bytes([tag]) + der_len(len(content)) + content


def seq(*parts):
    return tlv(0x30, b"".join(parts))


def der_set(*parts):
    # DER SET OF: sort encodings.
    return tlv(0x31, b"".join(sorted(parts)))


def oid(s):
    arcs = [int(x) for x in s.split(".")]
    out = bytes([40 * arcs[0] + arcs[1]])
    for a in arcs[2:]:
        enc = [a & 0x7F]
        a >>= 7
        while a:
            enc.append(0x80 | (a & 0x7F))
            a >>= 7
        out += bytes(reversed(enc))
    return tlv(0x06, out)


def integer(n):
    b = n.to_bytes(max(1, (n.bit_length() + 8) // 8), "big")
    if b[0] & 0x80:
        b = b"\x00" + b
    return tlv(0x02, b)


def octet(data):
    return tlv(0x04, data)


def bmp(s):
    return tlv(0x1E, s.encode("utf-16-be"))


def utf16le_nul(s):
    return (s + "\x00").encode("utf-16-le")


def utc_time(dt):
    return tlv(0x17, dt.strftime("%y%m%d%H%M%SZ").encode("ascii"))


def alg_sha256():
    return seq(oid(OID_SHA256), tlv(0x05, b""))


def name_value(tag, flags, value_utf16le):
    return seq(bmp(tag), integer(flags), octet(value_utf16le))


def attribute(attr_oid, value_der):
    return seq(oid(attr_oid), der_set(value_der))


def authenticode_sha256(data):
    """Authenticode PE hash: headers minus checksum field and
    certificate-table directory entry, then sections in
    PointerToRawData order, then any extra data past the
    sections excluding the certificate table."""
    if len(data) < 0x40 or data[:2] != b"MZ":
        raise ValueError("not a PE image (no MZ)")
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe:pe + 4] != b"PE\x00\x00":
        raise ValueError("not a PE image (no PE signature)")
    coff = pe + 4
    nsec = struct.unpack_from("<H", data, coff + 2)[0]
    opt_size = struct.unpack_from("<H", data, coff + 16)[0]
    opt = coff + 20
    magic = struct.unpack_from("<H", data, opt)[0]
    if magic == 0x20B:
        num_dirs_off = opt + 108
    elif magic == 0x10B:
        num_dirs_off = opt + 92
    else:
        raise ValueError("unknown optional-header magic %#x" % magic)
    checksum_off = opt + 64
    cert_dir_off = num_dirs_off + 4 + 4 * 8
    cert_addr, cert_size = struct.unpack_from("<II", data, cert_dir_off)
    size_of_headers = struct.unpack_from("<I", data, opt + 60)[0]
    h = hashlib.sha256()
    h.update(data[:checksum_off])
    h.update(data[checksum_off + 4:cert_dir_off])
    h.update(data[cert_dir_off + 8:size_of_headers])
    sections = []
    for i in range(nsec):
        s = opt + opt_size + i * 40
        raw_size, raw_ptr = struct.unpack_from("<II", data, s + 16)
        sections.append((raw_ptr, raw_size))
    # SUM_OF_BYTES_HASHED starts at SizeOfHeaders (Authenticode
    # PE spec steps 8-15), not at the section-table end.
    hashed = size_of_headers
    for raw_ptr, raw_size in sorted(sections):
        if raw_size == 0:
            continue
        h.update(data[raw_ptr:raw_ptr + raw_size])
        hashed += raw_size
    extra = len(data) - cert_size - hashed
    if extra > 0:
        h.update(data[hashed:hashed + extra])
        # Zero-pad the hashed extra data so FILE_SIZE is a
        # multiple of 8 (spec step 15).
        h.update(b"\x00" * ((8 - len(data) % 8) % 8))
    return h.digest()


def pe_page_hashes(data):
    """Page-hash entries (offset, sha256) for a PE image.
    Header page: SizeOfHeaders bytes minus the checksum field
    and certificate-table entry (12 bytes omitted, same
    omissions as the Authenticode hash), zero-padded to
    4096-12. Section pages: each 4096-byte chunk of raw
    section data, zero-padded to 4096 (partial last chunk
    of a section does not include following sections).
    Terminator entry at end of last raw section, all-zero
    hash. Matches osslsigncode -ph page hashes and its
    catalog verification, verified empirically."""
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    coff = pe + 4
    nsec = struct.unpack_from("<H", data, coff + 2)[0]
    opt_size = struct.unpack_from("<H", data, coff + 16)[0]
    opt = coff + 20
    magic = struct.unpack_from("<H", data, opt)[0]
    num_dirs_off = opt + (108 if magic == 0x20B else 92)
    checksum_off = opt + 64
    cert_dir_off = num_dirs_off + 4 + 4 * 8
    size_of_headers = struct.unpack_from("<I", data, opt + 60)[0]
    header = (data[:checksum_off] + data[checksum_off + 4:cert_dir_off]
              + data[cert_dir_off + 8:size_of_headers])
    entries = [(0, hashlib.sha256(
        header.ljust(4096 - 12, b"\x00")).digest())]
    sections = []
    for i in range(nsec):
        s = opt + opt_size + i * 40
        raw_size, raw_ptr = struct.unpack_from("<II", data, s + 16)
        if raw_size:
            sections.append((raw_ptr, raw_size))
    end = 0
    for raw_ptr, raw_size in sorted(sections):
        for off in range(0, raw_size, 4096):
            chunk = data[raw_ptr + off:
                         min(raw_ptr + off + 4096, raw_ptr + raw_size)]
            entries.append((raw_ptr + off, hashlib.sha256(
                chunk.ljust(4096, b"\x00")).digest()))
        end = max(end, raw_ptr + raw_size)
    entries.append((end, b"\x00" * 32))
    return entries


def pe_image_data(data):
    """SpcPeImageData carrying the page-hash serialized object:
    SET { SEQUENCE { OID page-hash-v2, SET { OCTET entries } } },
    each entry u32le offset + 32-byte hash."""
    blob = b"".join(struct.pack("<I", off) + digest
                    for off, digest in pe_page_hashes(data))
    serialized = der_set(seq(oid(OID_PAGE_HASH_V2),
                             der_set(octet(blob))))
    return seq(
        tlv(0x03, b"\x07\x80"),                        # flags BIT STRING
        tlv(0xA0, tlv(0xA1, octet(PAGE_HASH_CLASS_ID)
                      + octet(serialized))),           # file link moniker
    )


def member_subject(filename, digest, pe_data=None):
    if pe_data is not None:
        indirect = seq(
            seq(oid(OID_PE_IMAGE_DATA), pe_image_data(pe_data)),
            seq(alg_sha256(), octet(digest)),
        )
    else:
        indirect = seq(
            seq(oid(OID_CATALOG_MEMBER_V2)),
            seq(alg_sha256(), octet(digest)),
        )
    attrs = der_set(
        attribute(OID_NAME_VALUE,
                  name_value("File", 0x10010001, utf16le_nul(filename))),
        attribute(OID_MEMBER_INFO,
                  seq(bmp(SIP_SUBJECT_GUID), integer(0x200))),
        attribute(OID_INDIRECT_DATA, indirect),
    )
    return seq(octet(digest), attrs)


def build_unsigned_catalog(members, catalog_name, when):
    """members: list of (filename, sha256 digest, pe bytes or None).
    Returns DER
    of an unsigned PKCS#7 SignedData wrapping the CTL."""
    ctl = seq(
        seq(oid(OID_CATALOG_LIST)),                    # subjectUsage
        octet(utf16le_nul(catalog_name)),              # listIdentifier
        utc_time(when),                                # thisUpdate
        alg_sha256(),                                  # subjectAlgorithm
        seq(*[member_subject(n, d, p) for n, d, p in members]),
        tlv(0xA0, seq(attribute(                       # ctlExtensions
            OID_NAME_VALUE,
            name_value("OSAttr", 0x10010001, utf16le_nul("2:6.0"))))),
    )
    signed_data = seq(
        integer(1),                                    # version
        der_set(alg_sha256()),                         # digestAlgorithms
        seq(oid(OID_CTL), tlv(0xA0, ctl)),             # contentInfo
        der_set(),                                     # signerInfos: none yet
    )
    return seq(oid(OID_SIGNED_DATA), tlv(0xA0, signed_data))


def run(cmd):
    r = subprocess.run(cmd, capture_output=True, text=True)
    if r.returncode != 0:
        sys.stderr.write("FAIL: %s\n%s%s" % (" ".join(cmd), r.stdout, r.stderr))
        raise SystemExit(1)
    return r


def main(argv):
    here = os.path.dirname(os.path.abspath(__file__))
    inf = os.path.join(here, "rt_lxcore.inf")
    sys_path = "/tmp/rt_lxcore.sys"
    unsigned = "/tmp/rt_lxcore-unsigned.cat"
    signed = "/tmp/rt_lxcore.cat"
    cert = "/tmp/rt_testsign.crt"
    key = "/tmp/rt_testsign.key"
    for p in (inf, sys_path):
        if not os.path.isfile(p):
            sys.stderr.write("FAIL: missing input %s\n" % p)
            return 1
    with open(inf, "rb") as f:
        inf_digest = hashlib.sha256(f.read()).digest()
    with open(sys_path, "rb") as f:
        sys_bytes = f.read()
    sys_digest = authenticode_sha256(sys_bytes)
    members = [("rt_lxcore.inf", inf_digest, None),
               ("rt_lxcore.sys", sys_digest, sys_bytes)]
    blob = build_unsigned_catalog(
        members, "rt_lxcore.cat", datetime.now(timezone.utc))
    with open(unsigned, "wb") as f:
        f.write(blob)
    # Ephemeral test certificate, /tmp only, regenerated each run.
    run(["openssl", "req", "-x509", "-newkey", "rsa:2048",
         "-keyout", key, "-out", cert, "-days", "365", "-nodes",
         "-subj", "/CN=RustyTree Test Signing (container only)",
         "-addext", "basicConstraints=critical,CA:FALSE",
         "-addext", "keyUsage=critical,digitalSignature",
         "-addext", "extendedKeyUsage=codeSigning"])
    if os.path.exists(signed):  # osslsigncode refuses to overwrite
        os.remove(signed)
    run(["osslsigncode", "sign", "-certs", cert, "-key", key,
         "-h", "sha256", "-in", unsigned, "-out", signed])
    for name, digest, _pe in members:
        print("member %s sha256 %s" % (name, digest.hex()))
    print("make_cat: unsigned %s (%d bytes), signed %s (%d bytes), "
          "test cert %s (/tmp only, never committed, driver not loaded)"
          % (unsigned, len(blob), signed, os.path.getsize(signed), cert))
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
