#!/usr/bin/env python3
# check_cat.py - assert /tmp/rt_lxcore.cat structure and hashes.
# Own code, container only. Parses the PKCS#7/CTL DER by hand,
# recomputes member hashes from the actual INF + /tmp .sys,
# verifies the signer is the /tmp test certificate, the
# messageDigest attribute, and the RSA signature over the
# authenticated attributes. Tamper cases must be detected.
# This is membrane proof only: driver never loaded, no guest,
# TESTSIGNING/PnP start not proven.
import hashlib
import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import make_cat as mc

CHECKS = []


def check(name, ok):
    CHECKS.append((name, bool(ok)))
    if not ok:
        print("FAIL %s" % name)


class Node:
    def __init__(self, tag, content, raw, children):
        self.tag = tag
        self.content = content
        self.raw = raw
        self.children = children


def parse(data, off=0):
    start = off
    tag = data[off]
    off += 1
    length = data[off]
    off += 1
    if length & 0x80:
        n = length & 0x7F
        length = int.from_bytes(data[off:off + n], "big")
        off += n
    content = data[off:off + length]
    children = []
    if tag & 0x20:  # constructed
        pos = 0
        while pos < len(content):
            child, pos = parse(content, pos)
            children.append(child)
    return Node(tag, content, data[start:off + length], children), off + length


def oid_str(node):
    b = node.content
    arcs = [b[0] // 40, b[0] % 40]
    val = 0
    for byte in b[1:]:
        val = (val << 7) | (byte & 0x7F)
        if not byte & 0x80:
            arcs.append(val)
            val = 0
    return ".".join(str(a) for a in arcs)


def find_attr(attrs, oid):
    for attr in attrs:
        if oid_str(attr.children[0]) == oid:
            return attr.children[1].children[0]  # first SET value
    return None


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    cat = open("/tmp/rt_lxcore.cat", "rb").read()
    inf = open(os.path.join(here, "rt_lxcore.inf"), "rb").read()
    sys_bytes = open("/tmp/rt_lxcore.sys", "rb").read()
    root, end = parse(cat)
    check("der consumes whole file", end == len(cat) and root.tag == 0x30)
    check("content type signedData",
          oid_str(root.children[0]) == mc.OID_SIGNED_DATA)
    signed = root.children[1].children[0]
    check("signedData version 1",
          signed.children[0].content == b"\x01")
    digest_algs = signed.children[1]
    check("digestAlgorithms sha256",
          oid_str(digest_algs.children[0].children[0]) == mc.OID_SHA256)
    content_info = signed.children[2]
    check("content type CTL 311.10.1",
          oid_str(content_info.children[0]) == mc.OID_CTL)
    ctl = content_info.children[1].children[0]
    usage, list_id, _when, subj_alg, subjects, extensions = ctl.children
    check("subjectUsage catalog list",
          oid_str(usage.children[0]) == mc.OID_CATALOG_LIST)
    check("listIdentifier rt_lxcore.cat",
          list_id.content == mc.utf16le_nul("rt_lxcore.cat"))
    check("subjectAlgorithm sha256",
          oid_str(subj_alg.children[0]) == mc.OID_SHA256)
    check("two subjects", len(subjects.children) == 2)
    ext_attr = extensions.children[0].children[0]
    check("ctlExtensions OSAttr namevalue",
          oid_str(ext_attr.children[0]) == mc.OID_NAME_VALUE
          and ext_attr.children[1].children[0].children[0].content
          == "OSAttr".encode("utf-16-be"))

    expected = {
        "rt_lxcore.inf": hashlib.sha256(inf).digest(),
        "rt_lxcore.sys": mc.authenticode_sha256(sys_bytes),
    }
    seen = {}
    for subject in subjects.children:
        ident = subject.content and subject.children[0].content
        attrs = subject.children[1].children
        namevalue = find_attr(attrs, mc.OID_NAME_VALUE)
        filename = namevalue.children[2].content.decode(
            "utf-16-le").rstrip("\x00")
        indirect = find_attr(attrs, mc.OID_INDIRECT_DATA)
        digest = indirect.children[1].children[1].content
        seen[filename] = (ident, digest, indirect, attrs)
        check("%s identifier == member hash" % filename,
              ident == expected.get(filename))
        check("%s indirect digest == recomputed hash" % filename,
              digest == expected.get(filename))
        check("%s namevalue tag File flags" % filename,
              namevalue.children[0].content == "File".encode("utf-16-be")
              and int.from_bytes(namevalue.children[1].content, "big")
              == 0x10010001)
        memberinfo = find_attr(attrs, mc.OID_MEMBER_INFO)
        check("%s memberinfo guid+certversion" % filename,
              memberinfo is not None
              and memberinfo.children[0].content
              == mc.SIP_SUBJECT_GUID.encode("utf-16-be")
              and int.from_bytes(memberinfo.children[1].content, "big")
              == 0x200)
    check("subjects are inf+sys",
          set(seen) == {"rt_lxcore.inf", "rt_lxcore.sys"})

    # PE member page hashes.
    indirect = seen["rt_lxcore.sys"][2]
    data_node = indirect.children[0]
    check("sys indirect data type peImageData",
          oid_str(data_node.children[0]) == mc.OID_PE_IMAGE_DATA)
    moniker = data_node.children[1].children[1].children[0]
    check("sys page hash class id",
          moniker.children[0].content == mc.PAGE_HASH_CLASS_ID)
    serialized_der, _ = parse(moniker.children[1].content)
    page_attr = serialized_der.children[0]
    check("sys page hash oid v2",
          oid_str(page_attr.children[0]) == mc.OID_PAGE_HASH_V2)
    serialized = page_attr.children[1].children[0].content
    entries = [(struct.unpack_from("<I", serialized, i)[0],
                serialized[i + 4:i + 36])
               for i in range(0, len(serialized), 36)]
    check("sys page hashes == recomputed",
          entries == mc.pe_page_hashes(sys_bytes))
    check("sys page hash terminator zero",
          entries[-1][1] == b"\x00" * 32)

    # Certificates + signer.
    certs = signed.children[3]
    check("certificates [0] present", certs.tag == 0xA0)
    from cryptography import x509
    from cryptography.hazmat.primitives import hashes
    from cryptography.hazmat.primitives.asymmetric import padding
    test_cert = x509.load_pem_x509_certificate(
        open("/tmp/rt_testsign.crt", "rb").read())
    embedded = [x509.load_der_x509_certificate(c.raw)
                for c in certs.children]
    check("embedded cert is test cert",
          any(c.fingerprint(hashes.SHA256())
              == test_cert.fingerprint(hashes.SHA256())
              for c in embedded))
    signer_infos = signed.children[4]
    check("one signer", len(signer_infos.children) == 1)
    signer = signer_infos.children[0]
    auth_attrs = None
    signature = None
    for child in signer.children:
        if child.tag == 0xA0:
            auth_attrs = child
        if child.tag == 0x04:
            signature = child.content
    check("signer has auth attrs + signature",
          auth_attrs is not None and signature is not None)
    md_attr = find_attr(auth_attrs.children, "1.2.840.113549.1.9.4")
    # MS CTL quirk: messageDigest covers the CTL SEQUENCE
    # content bytes, without its tag/length header.
    check("messageDigest == sha256(CTL content)",
          md_attr.content == hashlib.sha256(ctl.content).digest())
    ct_attr = find_attr(auth_attrs.children, "1.2.840.113549.1.9.3")
    check("auth contentType == CTL", oid_str(ct_attr) == mc.OID_CTL)
    # RSA verify over DER SET OF attributes (tag 0x31, not [0]).
    signed_attrs_der = b"\x31" + auth_attrs.raw[1:]
    try:
        test_cert.public_key().verify(
            signature, signed_attrs_der,
            padding.PKCS1v15(), hashes.SHA256())
        sig_ok = True
    except Exception:
        sig_ok = False
    check("RSA signature verifies with test cert", sig_ok)

    # Tamper cases: flipped member bytes and flipped catalog
    # content must not match.
    tampered_sys = bytearray(sys_bytes)
    tampered_sys[0x500] ^= 0xFF
    check("tamper sys hash mismatch detected",
          mc.authenticode_sha256(bytes(tampered_sys))
          != expected["rt_lxcore.sys"])
    tampered_inf = bytearray(inf)
    tampered_inf[10] ^= 0xFF
    check("tamper inf hash mismatch detected",
          hashlib.sha256(bytes(tampered_inf)).digest()
          != expected["rt_lxcore.inf"])
    tampered_ctl = bytearray(ctl.content)
    tampered_ctl[20] ^= 0xFF
    check("tamper catalog content digest mismatch detected",
          hashlib.sha256(bytes(tampered_ctl)).digest()
          != md_attr.content)

    passed = sum(1 for _n, ok in CHECKS if ok)
    print("check_cat: %d/%d PASS (container only; test-signed "
          "catalog in /tmp, driver never loaded, no guest PnP)"
          % (passed, len(CHECKS)))
    return 0 if passed == len(CHECKS) else 1


if __name__ == "__main__":
    raise SystemExit(main())
