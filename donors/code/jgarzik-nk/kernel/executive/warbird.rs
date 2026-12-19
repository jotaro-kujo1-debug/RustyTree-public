//! Warbird SPCall decrypt/encrypt, translated from genuine
//! ntoskrnl `ExHandleSPCall2` (RVA 0x689640) disassembly
//! 2026-12-16. Decrypt is checksum-gated: xor-fold of the plain
//! must equal the trailing qword, else `None` and the caller
//! returns the genuine mismatch status 0xC004D501. No policy is
//! fabricated here; this is transport only.
//!
//! Verified offline: 64/64 distinct captured Dropin12 inputs
//! checksum-match, all command 0; 620/620 lifted-routine vectors
//! match genuine guest routine bytes.

#![allow(clippy::all)]


fn rol(x: u32, n: u32) -> u32 { x.rotate_left(n) }
fn ror(x: u32, n: u32) -> u32 { x.rotate_right(n) }

/// Decrypt TLV1 (`enc`, len > 8) with 0xa0-byte program `prog`
/// and 8-byte `seed`. Returns plain (len-8 bytes) only when the
/// xor checksum matches the trailing qword.
pub(crate) fn warbird_decrypt(enc: &[u8], prog: &[u8], seed: u64) -> Option<alloc::vec::Vec<u8>> {
    if enc.len() <= 8 || prog.len() != 0xa0 {
        return None;
    }
    let plain_len = enc.len() - 8;
    let rem = plain_len & 7;
    let mut out = alloc::vec![0u8; plain_len];
    let (mut a, mut b) = (0u32, 0u32);
    let mut ebx = 0u32;
    let mut r12 = 0u32;
    let mut tail = 0u32;
    if rem != 0 {
        for i in 0..rem {
            if i < 4 {
                a |= (enc[i] as u32) << (24 - i * 8);
            } else {
                b |= (enc[i] as u32) << (24 - (i - 4) * 8);
            }
        }
        ebx = 0xffff_ffff;
        let (mut edi, mut rax, mut r15) = (0x1ei32, 0x9eusize, 0x7eusize);
        for _ in 0..16 {
            let c = prog[rax + 1];
            if c < 0x1f {
                ebx ^= warbird_routine(c, (edi + 1) as u32, prog[r15 - 2] as u32, prog[r15 - 1] as u32, prog[r15] as u32, prog[r15 + 1] as u32, seed, r12);
            }
            let c = prog[rax];
            if c < 0x1f {
                r12 ^= warbird_routine(c, edi as u32, prog[r15 - 6] as u32, prog[r15 - 5] as u32, prog[r15 - 4] as u32, prog[r15 - 3] as u32, seed, ebx);
            }
            rax = rax.wrapping_sub(2);
            edi -= 2;
            r15 = r15.wrapping_sub(8);
        }
        r12 ^= a;
        ebx ^= b;
        let (mut eax, mut ecx) = (r12, ebx);
        for i in 0..rem {
            if i < 4 {
                eax = rol(eax, 8);
                out[i] = eax as u8;
            } else {
                ecx = rol(ecx, 8);
                out[i] = ecx as u8;
            }
        }
        if rem > 4 {
            let sh = (8 - rem) * 8;
            tail = (ebx >> sh) << sh;
        } else if rem < 4 {
            let sh = (4 - rem) * 8;
            r12 = (r12 >> sh) << sh;
        }
    } else {
        b = 0xffff_ffff;
    }
    let nblocks = plain_len >> 3;
    if nblocks != 0 {
        let (mut r15, mut edi, mut r14) = (tail, b, a);
        let seed_lo = seed as u32;
        let seed_hi = (seed >> 32) as u32;
        let s0 = (seed & 0xffff) as u32;
        let s1 = ((seed >> 16) & 0xffff) as u32;
        let s2 = ((seed >> 32) & 0xffff) as u32;
        let s3 = ((seed >> 48) & 0xffff) as u32;
        let mut src = rem;
        for blk in 0..nblocks {
            let ecx = u32::from_be_bytes(enc[src..src + 4].try_into().ok()?);
            let edx = u32::from_be_bytes(enc[src + 4..src + 8].try_into().ok()?);
            src += 8;
            r12 ^= ecx;
            r15 ^= edx ^ seed_hi ^ r12 ^ seed_lo;
            let mut c;
            c = (r15 ^ s1).wrapping_mul(s2); c ^= r15 >> 8; r12 ^= c;
            c = ror(seed_hi.wrapping_sub(r12), 11).wrapping_mul(s1); c = c.wrapping_sub(ror(r12, 12)); r15 ^= c;
            c = rol(r15 ^ seed_hi, 8).wrapping_mul(s0); c = c.wrapping_sub(rol(r15, 2)); r12 ^= c;
            c = ror(r12.wrapping_sub(seed_lo), 4).wrapping_mul(s3); c ^= ror(r12, 9); r15 ^= c;
            c = ror(seed_lo.wrapping_sub(r15), 10).wrapping_mul(s2); c = c.wrapping_add(ror(r15, 4)); r12 ^= c;
            c = rol(r12 ^ s3, 4).wrapping_mul(s1); c = c.wrapping_sub(ror(r12, 16)); r15 ^= c;
            c = (r15 ^ s1).wrapping_mul(s0); c = c.wrapping_sub(ror(r15, 7)); r12 ^= c;
            r15 ^= r12.wrapping_sub(s3).wrapping_sub(seed_lo);
            c = ror(seed_lo.wrapping_sub(r15), 9).wrapping_mul(s2); c ^= ror(r15, 11); r12 ^= c;
            c = r12.wrapping_sub(s2).wrapping_mul(s1); c = c.wrapping_sub(r12 >> 13); r15 ^= c;
            c = rol(r15.wrapping_sub(s2), 3).wrapping_mul(s0); c ^= r15 >> 15; r12 ^= c;
            let (mut r13, mut rax, mut rbx) = (0x1ei32, 0x9eusize, 0x7eusize);
            for _ in 0..16 {
                let cc = prog[rax + 1];
                if cc < 0x1f {
                    r15 ^= warbird_routine(cc, (r13 + 1) as u32, prog[rbx - 2] as u32, prog[rbx - 1] as u32, prog[rbx] as u32, prog[rbx + 1] as u32, seed, r12);
                }
                let cc = prog[rax];
                if cc < 0x1f {
                    r12 ^= warbird_routine(cc, r13 as u32, prog[rbx - 6] as u32, prog[rbx - 5] as u32, prog[rbx - 4] as u32, prog[rbx - 3] as u32, seed, r15);
                }
                rax = rax.wrapping_sub(2);
                r13 -= 2;
                rbx = rbx.wrapping_sub(8);
            }
            r12 ^= r14;
            r15 ^= edi;
            out[rem + blk * 8..rem + blk * 8 + 4].copy_from_slice(&r12.to_be_bytes());
            out[rem + blk * 8 + 4..rem + blk * 8 + 8].copy_from_slice(&r15.to_be_bytes());
            r14 = ecx;
            edi = edx;
        }
    }
    let chk = out.iter().fold(0u8, |acc, &x| acc ^ x);
    let trail = u64::from_le_bytes(enc[plain_len..plain_len + 8].try_into().ok()?);
    if chk as u64 != trail {
        return None;
    }
    Some(out)
}

/// Encrypt reply plain: genuine rem path (RVA 0x68c65f) plus
/// exact inversion of the decrypt block path. Output is
/// plain.len()+8 bytes with xor checksum qword appended, the
/// same shape decrypt consumes.
pub(crate) fn warbird_encrypt(plain: &[u8], prog: &[u8], seed: u64) -> Option<alloc::vec::Vec<u8>> {
    if prog.len() != 0xa0 {
        return None;
    }
    let rem = plain.len() & 7;
    let mut out = alloc::vec![0u8; plain.len() + 8];
    // Rem: pack plain, rounds descending with reversed byte
    // groups (genuine encrypt), xor packed plain, BE out.
    let (mut pa, mut pb) = (0u32, 0u32);
    for i in 0..rem {
        if i < 4 {
            pa |= (plain[i] as u32) << (24 - i * 8);
        } else {
            pb |= (plain[i] as u32) << (24 - (i - 4) * 8);
        }
    }
    let (mut esi, mut r15) = (0u32, 0xffff_ffffu32);
    {
        let (mut ebx, mut rax, mut r12) = (0x1ei32, 0x9eusize, 0x7eusize);
        for _ in 0..16 {
            let c = prog[rax + 1];
            if c < 0x1f {
                r15 ^= warbird_routine(c, (ebx + 1) as u32, prog[r12 - 2] as u32, prog[r12 - 1] as u32, prog[r12] as u32, prog[r12 + 1] as u32, seed, esi);
            }
            let c = prog[rax];
            if c < 0x1f {
                esi ^= warbird_routine(c, ebx as u32, prog[r12 - 6] as u32, prog[r12 - 5] as u32, prog[r12 - 4] as u32, prog[r12 - 3] as u32, seed, r15);
            }
            rax = rax.wrapping_sub(2);
            ebx -= 2;
            r12 = r12.wrapping_sub(8);
        }
    }
    esi ^= pa;
    let r8 = r15 ^ pb;
    let (mut eax, mut ecx) = (esi, r8);
    for i in 0..rem {
        if i < 4 {
            eax = rol(eax, 8);
            out[i] = eax as u8;
        } else {
            ecx = rol(ecx, 8);
            out[i] = ecx as u8;
        }
    }
    // Block inversion state from plain rem (decrypt-side state)
    // and packed cipher rem (prev-cipher chaining).
    let be_pack = |bytes: &[u8]| -> u32 {
        let mut v = 0u32;
        for i in 0..4 {
            v = (v << 8) | bytes.get(i).copied().unwrap_or(0) as u32;
        }
        v
    };
    let mut x_prev = if rem == 0 { 0 } else { be_pack(&plain[..rem.min(4)]) };
    if rem != 0 && rem < 4 {
        let sh = (4 - rem) * 8;
        x_prev = (x_prev >> sh) << sh;
    }
    let mut y_prev = 0u32;
    if rem > 4 {
        let v = be_pack(&plain[4..rem]);
        let sh = (8 - rem) * 8;
        y_prev = (v >> sh) << sh;
    }
    let (mut p, mut q) = (0u32, 0u32);
    if rem == 0 {
        q = 0xffff_ffff;
    } else {
        for i in 0..rem {
            if i < 4 {
                p |= (out[i] as u32) << (24 - i * 8);
            } else {
                q |= (out[i] as u32) << (24 - (i - 4) * 8);
            }
        }
    }
    let seed_lo = seed as u32;
    let seed_hi = (seed >> 32) as u32;
    let s0 = (seed & 0xffff) as u32;
    let s1 = ((seed >> 16) & 0xffff) as u32;
    let s2 = ((seed >> 32) & 0xffff) as u32;
    let s3 = ((seed >> 48) & 0xffff) as u32;
    let nblocks = plain.len() >> 3;
    for blk in 0..nblocks {
        let plain0 = u32::from_be_bytes(plain[rem + blk * 8..rem + blk * 8 + 4].try_into().ok()?);
        let plain1 = u32::from_be_bytes(plain[rem + blk * 8 + 4..rem + blk * 8 + 8].try_into().ok()?);
        let (mut x, mut y) = (plain0 ^ p, plain1 ^ q);
        // Invert rounds in reverse order.
        for k in (0..16).rev() {
            let r13 = 0x1e - 2 * k as i32;
            let rax = 0x9e - 2 * k;
            let rbx = 0x7e - 8 * k;
            let c = prog[rax];
            if c < 0x1f {
                x ^= warbird_routine(c, r13 as u32, prog[rbx - 6] as u32, prog[rbx - 5] as u32, prog[rbx - 4] as u32, prog[rbx - 3] as u32, seed, y);
            }
            let c = prog[rax + 1];
            if c < 0x1f {
                y ^= warbird_routine(c, (r13 + 1) as u32, prog[rbx - 2] as u32, prog[rbx - 1] as u32, prog[rbx] as u32, prog[rbx + 1] as u32, seed, x);
            }
        }
        // Invert Feistel arithmetic in reverse order.
        let mut c;
        c = rol(y.wrapping_sub(s2), 3).wrapping_mul(s0); c ^= y >> 15; x ^= c;
        c = x.wrapping_sub(s2).wrapping_mul(s1); c = c.wrapping_sub(x >> 13); y ^= c;
        c = ror(seed_lo.wrapping_sub(y), 9).wrapping_mul(s2); c ^= ror(y, 11); x ^= c;
        y ^= x.wrapping_sub(s3).wrapping_sub(seed_lo);
        c = (y ^ s1).wrapping_mul(s0); c = c.wrapping_sub(ror(y, 7)); x ^= c;
        c = rol(x ^ s3, 4).wrapping_mul(s1); c = c.wrapping_sub(ror(x, 16)); y ^= c;
        c = ror(seed_lo.wrapping_sub(y), 10).wrapping_mul(s2); c = c.wrapping_add(ror(y, 4)); x ^= c;
        c = ror(x.wrapping_sub(seed_lo), 4).wrapping_mul(s3); c ^= ror(x, 9); y ^= c;
        c = rol(y ^ seed_hi, 8).wrapping_mul(s0); c = c.wrapping_sub(rol(y, 2)); x ^= c;
        c = ror(seed_hi.wrapping_sub(x), 11).wrapping_mul(s1); c = c.wrapping_sub(ror(x, 12)); y ^= c;
        c = (y ^ s1).wrapping_mul(s2); c ^= y >> 8; x ^= c;
        let c0 = x ^ x_prev;
        let c1 = y ^ y_prev ^ seed_hi ^ x ^ seed_lo;
        out[rem + blk * 8..rem + blk * 8 + 4].copy_from_slice(&c0.to_be_bytes());
        out[rem + blk * 8 + 4..rem + blk * 8 + 8].copy_from_slice(&c1.to_be_bytes());
        x_prev = plain0;
        y_prev = plain1;
        p = c0;
        q = c1;
    }
    let chk = plain.iter().fold(0u8, |acc, &x| acc ^ x);
    out[plain.len()..plain.len() + 8].copy_from_slice(&(chk as u64).to_le_bytes());
    Some(out)
}

// Warbird decrypt routines lifted from genuine ntoskrnl PAGE
// (31 straight-line arithmetic routines, table RVA 0xd2d530 local
// build; guest build semantics verified identical 2026-12-16).
// Signature: fn(round, b0, b1, b2, b3, seed, state) -> u32.
// Memory model: seed qword at 0x1000, stack args at 0x2000+0x28..
fn read_mem(addr: u64, size: u32, seed: u64, stack: &[u64; 32]) -> u64 {
    let m = match size { 1 => 0xff, 2 => 0xffff, 4 => 0xffffffff, _ => u64::MAX };
    if (0x1000..0x1008).contains(&addr) {
        return (seed >> ((addr - 0x1000) * 8)) & m;
    }
    if (0x2000..0x2100).contains(&addr) {
        let off = (addr - 0x2000) as usize;
        let mut v = 0u64;
        for i in 0..size as usize {
            let byte = (stack[(off + i) / 8] >> (((off + i) % 8) * 8)) & 0xff;
            v |= byte << (i * 8);
        }
        return v & m;
    }
    0
}
fn write_mem(addr: u64, val: u64, size: u32, stack: &mut [u64; 32]) {
    if (0x2000..0x2100).contains(&addr) {
        let off = (addr - 0x2000) as usize;
        for i in 0..size as usize {
            let idx = (off + i) / 8;
            let sh = ((off + i) % 8) * 8;
            stack[idx] = (stack[idx] & !(0xffu64 << sh)) | (((val >> (i * 8)) & 0xff) << sh);
        }
    }
}
pub(crate) fn warbird_routine(idx: u8, round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    match idx {
        0 => routine_0(round, b0, b1, b2, b3, seed, state),
        1 => routine_1(round, b0, b1, b2, b3, seed, state),
        2 => routine_2(round, b0, b1, b2, b3, seed, state),
        3 => routine_3(round, b0, b1, b2, b3, seed, state),
        4 => routine_4(round, b0, b1, b2, b3, seed, state),
        5 => routine_5(round, b0, b1, b2, b3, seed, state),
        6 => routine_6(round, b0, b1, b2, b3, seed, state),
        7 => routine_7(round, b0, b1, b2, b3, seed, state),
        8 => routine_8(round, b0, b1, b2, b3, seed, state),
        9 => routine_9(round, b0, b1, b2, b3, seed, state),
        10 => routine_10(round, b0, b1, b2, b3, seed, state),
        11 => routine_11(round, b0, b1, b2, b3, seed, state),
        12 => routine_12(round, b0, b1, b2, b3, seed, state),
        13 => routine_13(round, b0, b1, b2, b3, seed, state),
        14 => routine_14(round, b0, b1, b2, b3, seed, state),
        15 => routine_15(round, b0, b1, b2, b3, seed, state),
        16 => routine_16(round, b0, b1, b2, b3, seed, state),
        17 => routine_17(round, b0, b1, b2, b3, seed, state),
        18 => routine_18(round, b0, b1, b2, b3, seed, state),
        19 => routine_19(round, b0, b1, b2, b3, seed, state),
        20 => routine_20(round, b0, b1, b2, b3, seed, state),
        21 => routine_21(round, b0, b1, b2, b3, seed, state),
        22 => routine_22(round, b0, b1, b2, b3, seed, state),
        23 => routine_23(round, b0, b1, b2, b3, seed, state),
        24 => routine_24(round, b0, b1, b2, b3, seed, state),
        25 => routine_25(round, b0, b1, b2, b3, seed, state),
        26 => routine_26(round, b0, b1, b2, b3, seed, state),
        27 => routine_27(round, b0, b1, b2, b3, seed, state),
        28 => routine_28(round, b0, b1, b2, b3, seed, state),
        29 => routine_29(round, b0, b1, b2, b3, seed, state),
        30 => routine_30(round, b0, b1, b2, b3, seed, state),
        _ => 0,
    }
}
fn routine_0(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    r10 = rdx;
    r11 = rcx;
    rax = 0x8888888888888889u64;
    r11 = ((r11 & 0xffffffff) & 0x3u64) & 0xffffffff;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rdx = (rdx >> ((0x3u64 & 63) % 64));
    rax = ((rdx & 0xff)) & 0xffffffff;
    r9 = ((rax & 0xffffffff).wrapping_mul(0xfu64)) & 0xffffffff;
    rax = 0xaaaaaaaaaaaaaaabu64;
    { let p = (rax as u128).wrapping_mul(r10 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    r8 = (r8 & !0xffu64) | (((r8 & 0xff).wrapping_sub((r9 & 0xff))) & 0xff);
    r9 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rdx = (rdx >> ((0x1u64 & 63) % 64));
    rdx = rdx.wrapping_add(r11);
    rcx = ((r8.wrapping_add(0x1))) & 0xffffffff;
    r9 = (((r9 & 0xffffffff) >> (((rcx & 0xff) & 63) % 32))) & 0xffffffff;
    rcx = (r10.wrapping_add(0x1));
    rcx = rcx.wrapping_add(rdx);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rcx = ((rcx & 0xffffffff) & 0x3u64) & 0xffffffff;
    rax = (read_mem((rdx.wrapping_add(rcx.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rax = ((rax & 0xffffffff) ^ read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rcx = (read_mem((rdx.wrapping_add(r11.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rax = ((rax & 0xffffffff).wrapping_mul((rcx & 0xffffffff))) & 0xffffffff;
    rax = ((rax & 0xffffffff).wrapping_add((r9 & 0xffffffff))) & 0xffffffff;
    return rax as u32;
}
fn routine_1(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    r11 = rcx;
    r10 = rdx;
    rax = 0x8888888888888889u64;
    r11 = ((r11 & 0xffffffff) & 0x3u64) & 0xffffffff;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rdx = (rdx >> ((0x3u64 & 63) % 64));
    rax = ((rdx & 0xff)) & 0xffffffff;
    r9 = ((rax & 0xffffffff).wrapping_mul(0xfu64)) & 0xffffffff;
    rax = 0xaaaaaaaaaaaaaaabu64;
    { let p = (rax as u128).wrapping_mul(r10 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    r8 = (r8 & !0xffu64) | (((r8 & 0xff).wrapping_sub((r9 & 0xff))) & 0xff);
    r9 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rdx = (rdx >> ((0x1u64 & 63) % 64));
    rdx = rdx.wrapping_add(r11);
    rcx = ((r8.wrapping_add(0x1))) & 0xffffffff;
    r8 = ((r9 & 0xffffffff)) & 0xffffffff;
    r8 = (((r8 & 0xffffffff) >> (((rcx & 0xff) & 63) % 32))) & 0xffffffff;
    rcx = (r10.wrapping_add(0x1));
    rcx = rcx.wrapping_add(rdx);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rcx = ((rcx & 0xffffffff) & 0x3u64) & 0xffffffff;
    rax = (read_mem((rdx.wrapping_add(r11.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rcx = (read_mem((rdx.wrapping_add(rcx.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_sub((rcx & 0xffffffff))) & 0xffffffff;
    rax = ((rax & 0xffffffff).wrapping_mul((r9 & 0xffffffff))) & 0xffffffff;
    rax = ((rax & 0xffffffff).wrapping_sub((r8 & 0xffffffff))) & 0xffffffff;
    return rax as u32;
}
fn routine_2(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    r10 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    r11 = rdx;
    rbx = rcx;
    rax = 0x8888888888888889u64;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rbx = ((rbx & 0xffffffff) & 0x3u64) & 0xffffffff;
    rdx = (rdx >> ((0x3u64 & 63) % 64));
    rax = ((rdx & 0xff)) & 0xffffffff;
    r9 = ((rax & 0xffffffff).wrapping_mul(0xfu64)) & 0xffffffff;
    rax = 0xaaaaaaaaaaaaaaabu64;
    { let p = (rax as u128).wrapping_mul(r11 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    r8 = (r8 & !0xffu64) | (((r8 & 0xff).wrapping_sub((r9 & 0xff))) & 0xff);
    rdx = (rdx >> ((0x1u64 & 63) % 64));
    rdx = rdx.wrapping_add(rbx);
    rcx = ((r8.wrapping_add(0x1))) & 0xffffffff;
    r10 = (((r10 & 0xffffffff) >> (((rcx & 0xff) & 63) % 32))) & 0xffffffff;
    rcx = (r11.wrapping_add(0x1));
    rcx = rcx.wrapping_add(rdx);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rcx = ((rcx & 0xffffffff) & 0x3u64) & 0xffffffff;
    rax = (read_mem((rdx.wrapping_add(rcx.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rax = ((rax & 0xffffffff) ^ read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rcx = (read_mem((rdx.wrapping_add(rbx.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    rax = ((rax & 0xffffffff).wrapping_mul((rcx & 0xffffffff))) & 0xffffffff;
    rax = ((rax & 0xffffffff) ^ (r10 & 0xffffffff)) & 0xffffffff;
    return rax as u32;
}
fn routine_3(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    r9 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    r10 = rdx;
    r11 = rcx;
    rax = 0x8888888888888889u64;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    r11 = ((r11 & 0xffffffff) & 0x3u64) & 0xffffffff;
    rdx = (rdx >> ((0x3u64 & 63) % 64));
    rax = ((rdx & 0xffffffff).wrapping_mul(0xfu64)) & 0xffffffff;
    r8 = ((r8 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = 0xaaaaaaaaaaaaaaabu64;
    { let p = (rax as u128).wrapping_mul(r10 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = ((r8.wrapping_add(0x1))) & 0xffffffff;
    r9 = (((r9 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rcx = (r10.wrapping_add(0x1));
    rdx = (rdx >> ((0x1u64 & 63) % 64));
    rdx = rdx.wrapping_add(r11);
    rcx = rcx.wrapping_add(rdx);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rcx = ((rcx & 0xffffffff) & 0x3u64) & 0xffffffff;
    rax = (read_mem((rdx.wrapping_add(rcx.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rax = ((rax & 0xffffffff) ^ read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rcx = (read_mem((rdx.wrapping_add(r11.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rax = ((rax & 0xffffffff).wrapping_mul((rcx & 0xffffffff))) & 0xffffffff;
    rax = ((rax & 0xffffffff).wrapping_add((r9 & 0xffffffff))) & 0xffffffff;
    return rax as u32;
}
fn routine_4(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    r9 = rdx;
    r10 = rcx;
    rax = 0x8888888888888889u64;
    r10 = ((r10 & 0xffffffff) & 0x3u64) & 0xffffffff;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rdx = (rdx >> ((0x3u64 & 63) % 64));
    rax = ((rdx & 0xffffffff).wrapping_mul(0xfu64)) & 0xffffffff;
    r8 = ((r8 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = 0xaaaaaaaaaaaaaaabu64;
    { let p = (rax as u128).wrapping_mul(r9 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = ((r8.wrapping_add(0x1))) & 0xffffffff;
    r8 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    r8 = (((r8 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rax = (r9.wrapping_add(0x1));
    rcx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rdx = (rdx >> ((0x1u64 & 63) % 64));
    rdx = rdx.wrapping_add(r10);
    rax = rax.wrapping_add(rdx);
    rax = ((rax & 0xffffffff) & 0x3u64) & 0xffffffff;
    rax = (read_mem((rcx.wrapping_add(rax.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rax = ((rax & 0xffffffff) ^ read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rcx = (read_mem((rcx.wrapping_add(r10.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rax = ((rax & 0xffffffff).wrapping_mul((rcx & 0xffffffff))) & 0xffffffff;
    rax = ((rax & 0xffffffff).wrapping_sub((r8 & 0xffffffff))) & 0xffffffff;
    return rax as u32;
}
fn routine_5(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    r10 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    r11 = rdx;
    rbx = rcx;
    rax = 0x8888888888888889u64;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rbx = ((rbx & 0xffffffff) & 0x3u64) & 0xffffffff;
    rdx = (rdx >> ((0x3u64 & 63) % 64));
    rax = ((rdx & 0xffffffff).wrapping_mul(0xfu64)) & 0xffffffff;
    r8 = ((r8 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = 0xaaaaaaaaaaaaaaabu64;
    { let p = (rax as u128).wrapping_mul(r11 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = ((r8.wrapping_add(0x1))) & 0xffffffff;
    r10 = (((r10 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rcx = (r11.wrapping_add(0x1));
    rdx = (rdx >> ((0x1u64 & 63) % 64));
    rdx = rdx.wrapping_add(rbx);
    rcx = rcx.wrapping_add(rdx);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rcx = ((rcx & 0xffffffff) & 0x3u64) & 0xffffffff;
    rax = (read_mem((rdx.wrapping_add(rcx.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rax = ((rax & 0xffffffff) ^ read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rcx = (read_mem((rdx.wrapping_add(rbx.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    rax = ((rax & 0xffffffff).wrapping_mul((rcx & 0xffffffff))) & 0xffffffff;
    rax = ((rax & 0xffffffff) ^ (r10 & 0xffffffff)) & 0xffffffff;
    return rax as u32;
}
fn routine_6(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    write_mem((rsp.wrapping_add(0x10)), rdi, 8, &mut stack);
    r10 = rdx;
    rdi = r9;
    rbx = rcx;
    r11 = r8;
    rbx = ((rbx & 0xffffffff) & 0x3u64) & 0xffffffff;
    rax = 0x2492492492492493u64;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rax = r8;
    r8 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rax = rax.wrapping_sub(rdx);
    rax = (rax >> ((0x1u64 & 63) % 64));
    rax = rax.wrapping_add(rdx);
    rax = (rax >> ((0x2u64 & 63) % 64));
    rax = ((rax & 0xffffffff).wrapping_mul(0x7u64)) & 0xffffffff;
    r11 = ((r11 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = 0xaaaaaaaaaaaaaaabu64;
    { let p = (rax as u128).wrapping_mul(r10 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = ((r11.wrapping_add(0x1))) & 0xffffffff;
    rdx = (rdx >> ((0x1u64 & 63) % 64));
    rax = (r10.wrapping_add(0x1));
    rdx = rdx.wrapping_add(rbx);
    rax = rax.wrapping_add(rdx);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rax = ((rax & 0xffffffff) & 0x3u64) & 0xffffffff;
    r9 = (read_mem((rdx.wrapping_add(rax.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rax = (read_mem((rdx.wrapping_add(rbx.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff) ^ (r8 & 0xffffffff)) & 0xffffffff;
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    r9 = (((r9 & 0xffffffff) as u32).rotate_left(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_mul((rax & 0xffffffff))) & 0xffffffff;
    rax = 0x8888888888888889u64;
    { let p = (rax as u128).wrapping_mul(rdi as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rdx = (rdx >> ((0x3u64 & 63) % 64));
    rcx = ((rdx & 0xff)) & 0xffffffff;
    rdx = ((rcx & 0xffffffff).wrapping_mul(0xfu64)) & 0xffffffff;
    rdi = (rdi & !0xffu64) | (((rdi & 0xff).wrapping_sub((rdx & 0xff))) & 0xff);
    rcx = ((rdi.wrapping_add(0x1))) & 0xffffffff;
    rdi = read_mem((rsp.wrapping_add(0x10)), 8, seed, &stack);
    r8 = (((r8 & 0xffffffff) >> (((rcx & 0xff) & 63) % 32))) & 0xffffffff;
    rax = ((r8.wrapping_add(r9.wrapping_mul(1)))) & 0xffffffff;
    return rax as u32;
}
fn routine_7(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    rbx = r9;
    r11 = rcx;
    r10 = r8;
    rax = 0x2492492492492493u64;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rax = r8;
    r8 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rax = rax.wrapping_sub(rdx);
    rax = (rax >> ((0x1u64 & 63) % 64));
    rax = rax.wrapping_add(rdx);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rax = (rax >> ((0x2u64 & 63) % 64));
    rax = ((rax & 0xffffffff).wrapping_mul(0x7u64)) & 0xffffffff;
    r10 = ((r10 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = r11;
    rax = (rax >> ((0x1u64 & 63) % 64));
    r11 = ((r11 & 0xffffffff) & 0x3u64) & 0xffffffff;
    rax = rax.wrapping_sub(1);
    rax = ((rax & 0xffffffff) & 0x1u64) & 0xffffffff;
    rcx = ((r10.wrapping_add(0x1))) & 0xffffffff;
    r9 = (read_mem((rdx.wrapping_add(rax.wrapping_mul(4))), 4, seed, &stack)) & 0xffffffff;
    rax = (read_mem((rdx.wrapping_add(r11.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff) ^ (r8 & 0xffffffff)) & 0xffffffff;
    r9 = (((r9 & 0xffffffff) as u32).rotate_left(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_mul((rax & 0xffffffff))) & 0xffffffff;
    rax = 0x8888888888888889u64;
    { let p = (rax as u128).wrapping_mul(rbx as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rdx = (rdx >> ((0x3u64 & 63) % 64));
    rcx = ((rdx & 0xff)) & 0xffffffff;
    rdx = ((rcx & 0xffffffff).wrapping_mul(0xfu64)) & 0xffffffff;
    rbx = (rbx & !0xffu64) | (((rbx & 0xff).wrapping_sub((rdx & 0xff))) & 0xff);
    rcx = ((rbx.wrapping_add(0x1))) & 0xffffffff;
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    r8 = (((r8 & 0xffffffff) >> (((rcx & 0xff) & 63) % 32))) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_sub((r8 & 0xffffffff))) & 0xffffffff;
    rax = ((r9 & 0xffffffff)) & 0xffffffff;
    return rax as u32;
}
fn routine_8(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    write_mem((rsp.wrapping_add(0x10)), rdi, 8, &mut stack);
    r10 = rdx;
    rdi = r9;
    rbx = rcx;
    r11 = r8;
    rbx = ((rbx & 0xffffffff) & 0x3u64) & 0xffffffff;
    rax = 0x2492492492492493u64;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rax = r8;
    r8 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rax = rax.wrapping_sub(rdx);
    r9 = ((r8 & 0xffffffff)) & 0xffffffff;
    rax = (rax >> ((0x1u64 & 63) % 64));
    rax = rax.wrapping_add(rdx);
    rax = (rax >> ((0x2u64 & 63) % 64));
    rax = ((rax & 0xffffffff).wrapping_mul(0x7u64)) & 0xffffffff;
    r11 = ((r11 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = 0xaaaaaaaaaaaaaaabu64;
    { let p = (rax as u128).wrapping_mul(r10 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rax = (r10.wrapping_add(0x1));
    r11 = ((r11 & 0xffffffff).wrapping_add(1)) & 0xffffffff;
    rdx = (rdx >> ((0x1u64 & 63) % 64));
    rdx = rdx.wrapping_add(rbx);
    rax = rax.wrapping_add(rdx);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rax = ((rax & 0xffffffff) & 0x3u64) & 0xffffffff;
    rcx = (read_mem((rdx.wrapping_add(rax.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rax = (read_mem((rdx.wrapping_add(rbx.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_sub((rcx & 0xffffffff))) & 0xffffffff;
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    rcx = ((r11 & 0xff)) & 0xffffffff;
    r9 = (((r9 & 0xffffffff) as u32).rotate_left(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_mul((rax & 0xffffffff))) & 0xffffffff;
    rax = 0x8888888888888889u64;
    { let p = (rax as u128).wrapping_mul(rdi as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rdx = (rdx >> ((0x3u64 & 63) % 64));
    rcx = ((rdx & 0xff)) & 0xffffffff;
    rdx = ((rcx & 0xffffffff).wrapping_mul(0xfu64)) & 0xffffffff;
    rdi = (rdi & !0xffu64) | (((rdi & 0xff).wrapping_sub((rdx & 0xff))) & 0xff);
    rcx = ((rdi.wrapping_add(0x1))) & 0xffffffff;
    rdi = read_mem((rsp.wrapping_add(0x10)), 8, seed, &stack);
    r8 = (((r8 & 0xffffffff) >> (((rcx & 0xff) & 63) % 32))) & 0xffffffff;
    r9 = ((r9 & 0xffffffff) ^ (r8 & 0xffffffff)) & 0xffffffff;
    rax = ((r9 & 0xffffffff)) & 0xffffffff;
    return rax as u32;
}
fn routine_9(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    write_mem((rsp.wrapping_add(0x10)), rdi, 8, &mut stack);
    rbx = rcx;
    rdi = r9;
    r10 = rdx;
    r11 = r8;
    rbx = ((rbx & 0xffffffff) & 0x3u64) & 0xffffffff;
    rax = 0x2492492492492493u64;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rax = r8;
    r8 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rax = rax.wrapping_sub(rdx);
    rax = (rax >> ((0x1u64 & 63) % 64));
    rax = rax.wrapping_add(rdx);
    rax = (rax >> ((0x2u64 & 63) % 64));
    rax = ((rax & 0xffffffff).wrapping_mul(0x7u64)) & 0xffffffff;
    r11 = ((r11 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = 0xaaaaaaaaaaaaaaabu64;
    { let p = (rax as u128).wrapping_mul(r10 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = ((r11.wrapping_add(0x1))) & 0xffffffff;
    rdx = (rdx >> ((0x1u64 & 63) % 64));
    rax = (r10.wrapping_add(0x1));
    rdx = rdx.wrapping_add(rbx);
    rax = rax.wrapping_add(rdx);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rax = ((rax & 0xffffffff) & 0x3u64) & 0xffffffff;
    r9 = (read_mem((rdx.wrapping_add(rax.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rax = (read_mem((rdx.wrapping_add(rbx.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff) ^ (r8 & 0xffffffff)) & 0xffffffff;
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    r9 = (((r9 & 0xffffffff) as u32).rotate_left(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rcx = rdi;
    r9 = ((r9 & 0xffffffff).wrapping_mul((rax & 0xffffffff))) & 0xffffffff;
    rax = 0x842108421084211u64;
    { let p = (rax as u128).wrapping_mul(rdi as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = rcx.wrapping_sub(rdx);
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rcx = rcx.wrapping_add(rdx);
    rcx = (rcx >> ((0x4u64 & 63) % 64));
    rcx = ((rcx & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    rdi = ((rdi & 0xffffffff).wrapping_sub((rcx & 0xffffffff))) & 0xffffffff;
    rcx = ((rdi.wrapping_add(0x1))) & 0xffffffff;
    rdi = read_mem((rsp.wrapping_add(0x10)), 8, seed, &stack);
    r8 = (((r8 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rax = ((r8.wrapping_add(r9.wrapping_mul(1)))) & 0xffffffff;
    return rax as u32;
}
fn routine_10(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    write_mem((rsp.wrapping_add(0x10)), rdi, 8, &mut stack);
    rbx = rcx;
    rdi = r9;
    r10 = rdx;
    r11 = r8;
    rbx = ((rbx & 0xffffffff) & 0x3u64) & 0xffffffff;
    rax = 0x2492492492492493u64;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rax = r8;
    r8 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rax = rax.wrapping_sub(rdx);
    rax = (rax >> ((0x1u64 & 63) % 64));
    rax = rax.wrapping_add(rdx);
    rax = (rax >> ((0x2u64 & 63) % 64));
    rax = ((rax & 0xffffffff).wrapping_mul(0x7u64)) & 0xffffffff;
    r11 = ((r11 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = 0xaaaaaaaaaaaaaaabu64;
    { let p = (rax as u128).wrapping_mul(r10 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = ((r11.wrapping_add(0x1))) & 0xffffffff;
    rdx = (rdx >> ((0x1u64 & 63) % 64));
    rax = (r10.wrapping_add(0x1));
    rdx = rdx.wrapping_add(rbx);
    rax = rax.wrapping_add(rdx);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rax = ((rax & 0xffffffff) & 0x3u64) & 0xffffffff;
    r9 = (read_mem((rdx.wrapping_add(rax.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rax = (read_mem((rdx.wrapping_add(rbx.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff) ^ (r8 & 0xffffffff)) & 0xffffffff;
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    r9 = (((r9 & 0xffffffff) as u32).rotate_left(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rcx = rdi;
    r9 = ((r9 & 0xffffffff).wrapping_mul((rax & 0xffffffff))) & 0xffffffff;
    rax = 0x842108421084211u64;
    { let p = (rax as u128).wrapping_mul(rdi as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = rcx.wrapping_sub(rdx);
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rcx = rcx.wrapping_add(rdx);
    rcx = (rcx >> ((0x4u64 & 63) % 64));
    rcx = ((rcx & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    rdi = ((rdi & 0xffffffff).wrapping_sub((rcx & 0xffffffff))) & 0xffffffff;
    rcx = ((rdi.wrapping_add(0x1))) & 0xffffffff;
    rdi = read_mem((rsp.wrapping_add(0x10)), 8, seed, &stack);
    r8 = (((r8 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_sub((r8 & 0xffffffff))) & 0xffffffff;
    rax = ((r9 & 0xffffffff)) & 0xffffffff;
    return rax as u32;
}
fn routine_11(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    write_mem((rsp.wrapping_add(0x10)), rdi, 8, &mut stack);
    rbx = rcx;
    rdi = r9;
    r10 = rdx;
    r11 = r8;
    rbx = ((rbx & 0xffffffff) & 0x3u64) & 0xffffffff;
    rax = 0x2492492492492493u64;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rax = r8;
    r8 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rax = rax.wrapping_sub(rdx);
    rax = (rax >> ((0x1u64 & 63) % 64));
    rax = rax.wrapping_add(rdx);
    rax = (rax >> ((0x2u64 & 63) % 64));
    rax = ((rax & 0xffffffff).wrapping_mul(0x7u64)) & 0xffffffff;
    r11 = ((r11 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = 0xaaaaaaaaaaaaaaabu64;
    { let p = (rax as u128).wrapping_mul(r10 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = ((r11.wrapping_add(0x1))) & 0xffffffff;
    rdx = (rdx >> ((0x1u64 & 63) % 64));
    rax = (r10.wrapping_add(0x1));
    rdx = rdx.wrapping_add(rbx);
    rax = rax.wrapping_add(rdx);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rax = ((rax & 0xffffffff) & 0x3u64) & 0xffffffff;
    r9 = (read_mem((rdx.wrapping_add(rax.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rax = (read_mem((rdx.wrapping_add(rbx.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff) ^ (r8 & 0xffffffff)) & 0xffffffff;
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    r9 = (((r9 & 0xffffffff) as u32).rotate_left(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rcx = rdi;
    r9 = ((r9 & 0xffffffff).wrapping_mul((rax & 0xffffffff))) & 0xffffffff;
    rax = 0x842108421084211u64;
    { let p = (rax as u128).wrapping_mul(rdi as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = rcx.wrapping_sub(rdx);
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rcx = rcx.wrapping_add(rdx);
    rcx = (rcx >> ((0x4u64 & 63) % 64));
    rcx = ((rcx & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    rdi = ((rdi & 0xffffffff).wrapping_sub((rcx & 0xffffffff))) & 0xffffffff;
    rcx = ((rdi.wrapping_add(0x1))) & 0xffffffff;
    rdi = read_mem((rsp.wrapping_add(0x10)), 8, seed, &stack);
    r8 = (((r8 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    r9 = ((r9 & 0xffffffff) ^ (r8 & 0xffffffff)) & 0xffffffff;
    rax = ((r9 & 0xffffffff)) & 0xffffffff;
    return rax as u32;
}
fn routine_12(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    write_mem((rsp.wrapping_add(0x10)), rdi, 8, &mut stack);
    r11 = rcx;
    rbx = r9;
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rdi = 0x842108421084211u64;
    rcx = rcx.wrapping_sub(1);
    r10 = r8;
    rcx = ((rcx & 0xffffffff) & 0x1u64) & 0xffffffff;
    rax = rdi;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rax = r8;
    r11 = ((r11 & 0xffffffff) & 0x3u64) & 0xffffffff;
    r8 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rax = rax.wrapping_sub(rdx);
    rax = (rax >> ((0x1u64 & 63) % 64));
    rax = rax.wrapping_add(rdx);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rax = (rax >> ((0x4u64 & 63) % 64));
    rax = ((rax & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    r9 = (read_mem((rdx.wrapping_add(rcx.wrapping_mul(4))), 4, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_add((r8 & 0xffffffff))) & 0xffffffff;
    r10 = ((r10 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = rdi;
    rdi = read_mem((rsp.wrapping_add(0x10)), 8, seed, &stack);
    r10 = ((r10 & 0xffffffff).wrapping_add(1)) & 0xffffffff;
    rcx = ((r10 & 0xff)) & 0xffffffff;
    r9 = (((r9 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rcx = (read_mem((rdx.wrapping_add(r11.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_mul((rcx & 0xffffffff))) & 0xffffffff;
    rcx = rbx;
    { let p = (rax as u128).wrapping_mul(rbx as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = rcx.wrapping_sub(rdx);
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rcx = rcx.wrapping_add(rdx);
    rcx = (rcx >> ((0x4u64 & 63) % 64));
    rcx = ((rcx & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    rbx = ((rbx & 0xffffffff).wrapping_sub((rcx & 0xffffffff))) & 0xffffffff;
    rcx = ((rbx.wrapping_add(0x1))) & 0xffffffff;
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    r8 = (((r8 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rax = ((r8.wrapping_add(r9.wrapping_mul(1)))) & 0xffffffff;
    return rax as u32;
}
fn routine_13(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    write_mem((rsp.wrapping_add(0x10)), rdi, 8, &mut stack);
    r11 = rcx;
    rbx = r9;
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rdi = 0x842108421084211u64;
    rcx = rcx.wrapping_sub(1);
    r10 = r8;
    rcx = ((rcx & 0xffffffff) & 0x1u64) & 0xffffffff;
    rax = rdi;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rax = r8;
    r11 = ((r11 & 0xffffffff) & 0x3u64) & 0xffffffff;
    r8 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rax = rax.wrapping_sub(rdx);
    rax = (rax >> ((0x1u64 & 63) % 64));
    rax = rax.wrapping_add(rdx);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rax = (rax >> ((0x4u64 & 63) % 64));
    rax = ((rax & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    r9 = (read_mem((rdx.wrapping_add(rcx.wrapping_mul(4))), 4, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_sub((r8 & 0xffffffff))) & 0xffffffff;
    r10 = ((r10 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = rdi;
    rdi = read_mem((rsp.wrapping_add(0x10)), 8, seed, &stack);
    r10 = ((r10 & 0xffffffff).wrapping_add(1)) & 0xffffffff;
    rcx = (rcx & !0xffu64) | (((r10 & 0xff)) & 0xff);
    r9 = (((r9 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rcx = (read_mem((rdx.wrapping_add(r11.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_mul((rcx & 0xffffffff))) & 0xffffffff;
    rcx = rbx;
    { let p = (rax as u128).wrapping_mul(rbx as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = rcx.wrapping_sub(rdx);
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rcx = rcx.wrapping_add(rdx);
    rcx = (rcx >> ((0x4u64 & 63) % 64));
    rcx = ((rcx & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    rbx = ((rbx & 0xffffffff).wrapping_sub((rcx & 0xffffffff))) & 0xffffffff;
    rcx = ((rbx.wrapping_add(0x1))) & 0xffffffff;
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    r8 = (((r8 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rax = ((r8.wrapping_add(r9.wrapping_mul(1)))) & 0xffffffff;
    return rax as u32;
}
fn routine_14(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    write_mem((rsp.wrapping_add(0x10)), rdi, 8, &mut stack);
    r11 = rcx;
    rbx = r9;
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rdi = 0x842108421084211u64;
    rcx = rcx.wrapping_sub(1);
    r10 = r8;
    rcx = ((rcx & 0xffffffff) & 0x1u64) & 0xffffffff;
    rax = rdi;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rax = r8;
    r11 = ((r11 & 0xffffffff) & 0x3u64) & 0xffffffff;
    r8 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rax = rax.wrapping_sub(rdx);
    rax = (rax >> ((0x1u64 & 63) % 64));
    rax = rax.wrapping_add(rdx);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rax = (rax >> ((0x4u64 & 63) % 64));
    rax = ((rax & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    r9 = (read_mem((rdx.wrapping_add(rcx.wrapping_mul(4))), 4, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff) ^ (r8 & 0xffffffff)) & 0xffffffff;
    r10 = ((r10 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = rdi;
    rdi = read_mem((rsp.wrapping_add(0x10)), 8, seed, &stack);
    r10 = ((r10 & 0xffffffff).wrapping_add(1)) & 0xffffffff;
    rcx = ((r10 & 0xff)) & 0xffffffff;
    r9 = (((r9 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rcx = (read_mem((rdx.wrapping_add(r11.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_mul((rcx & 0xffffffff))) & 0xffffffff;
    rcx = rbx;
    { let p = (rax as u128).wrapping_mul(rbx as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = rcx.wrapping_sub(rdx);
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rcx = rcx.wrapping_add(rdx);
    rcx = (rcx >> ((0x4u64 & 63) % 64));
    rcx = ((rcx & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    rbx = ((rbx & 0xffffffff).wrapping_sub((rcx & 0xffffffff))) & 0xffffffff;
    rcx = ((rbx.wrapping_add(0x1))) & 0xffffffff;
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    r8 = (((r8 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rax = ((r8.wrapping_add(r9.wrapping_mul(1)))) & 0xffffffff;
    return rax as u32;
}
fn routine_15(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    write_mem((rsp.wrapping_add(0x10)), rdi, 8, &mut stack);
    r11 = rcx;
    rbx = r9;
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rdi = 0x842108421084211u64;
    rcx = rcx.wrapping_sub(1);
    r10 = r8;
    rcx = ((rcx & 0xffffffff) & 0x1u64) & 0xffffffff;
    rax = rdi;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rax = r8;
    r11 = ((r11 & 0xffffffff) & 0x3u64) & 0xffffffff;
    r8 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rax = rax.wrapping_sub(rdx);
    rax = (rax >> ((0x1u64 & 63) % 64));
    rax = rax.wrapping_add(rdx);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rax = (rax >> ((0x4u64 & 63) % 64));
    rax = ((rax & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    r9 = (read_mem((rdx.wrapping_add(rcx.wrapping_mul(4))), 4, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_add((r8 & 0xffffffff))) & 0xffffffff;
    r10 = ((r10 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = rdi;
    rdi = read_mem((rsp.wrapping_add(0x10)), 8, seed, &stack);
    r10 = ((r10 & 0xffffffff).wrapping_add(1)) & 0xffffffff;
    rcx = ((r10 & 0xff)) & 0xffffffff;
    r9 = (((r9 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rcx = (read_mem((rdx.wrapping_add(r11.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_mul((rcx & 0xffffffff))) & 0xffffffff;
    rcx = rbx;
    { let p = (rax as u128).wrapping_mul(rbx as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = rcx.wrapping_sub(rdx);
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rcx = rcx.wrapping_add(rdx);
    rcx = (rcx >> ((0x4u64 & 63) % 64));
    rcx = ((rcx & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    rbx = ((rbx & 0xffffffff).wrapping_sub((rcx & 0xffffffff))) & 0xffffffff;
    rcx = ((rbx.wrapping_add(0x1))) & 0xffffffff;
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    r8 = (((r8 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_sub((r8 & 0xffffffff))) & 0xffffffff;
    rax = ((r9 & 0xffffffff)) & 0xffffffff;
    return rax as u32;
}
fn routine_16(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    write_mem((rsp.wrapping_add(0x10)), rdi, 8, &mut stack);
    r11 = rcx;
    rbx = r9;
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rdi = 0x842108421084211u64;
    rcx = rcx.wrapping_sub(1);
    r10 = r8;
    rcx = ((rcx & 0xffffffff) & 0x1u64) & 0xffffffff;
    rax = rdi;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rax = r8;
    r11 = ((r11 & 0xffffffff) & 0x3u64) & 0xffffffff;
    r8 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rax = rax.wrapping_sub(rdx);
    rax = (rax >> ((0x1u64 & 63) % 64));
    rax = rax.wrapping_add(rdx);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rax = (rax >> ((0x4u64 & 63) % 64));
    rax = ((rax & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    r9 = (read_mem((rdx.wrapping_add(rcx.wrapping_mul(4))), 4, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_sub((r8 & 0xffffffff))) & 0xffffffff;
    r10 = ((r10 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = rdi;
    rdi = read_mem((rsp.wrapping_add(0x10)), 8, seed, &stack);
    r10 = ((r10 & 0xffffffff).wrapping_add(1)) & 0xffffffff;
    rcx = (rcx & !0xffu64) | (((r10 & 0xff)) & 0xff);
    r9 = (((r9 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rcx = (read_mem((rdx.wrapping_add(r11.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_mul((rcx & 0xffffffff))) & 0xffffffff;
    rcx = rbx;
    { let p = (rax as u128).wrapping_mul(rbx as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = rcx.wrapping_sub(rdx);
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rcx = rcx.wrapping_add(rdx);
    rcx = (rcx >> ((0x4u64 & 63) % 64));
    rcx = ((rcx & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    rbx = ((rbx & 0xffffffff).wrapping_sub((rcx & 0xffffffff))) & 0xffffffff;
    rcx = ((rbx.wrapping_add(0x1))) & 0xffffffff;
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    r8 = (((r8 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_sub((r8 & 0xffffffff))) & 0xffffffff;
    rax = ((r9 & 0xffffffff)) & 0xffffffff;
    return rax as u32;
}
fn routine_17(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    write_mem((rsp.wrapping_add(0x10)), rdi, 8, &mut stack);
    r11 = rcx;
    rbx = r9;
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rdi = 0x842108421084211u64;
    rcx = rcx.wrapping_sub(1);
    r10 = r8;
    rcx = ((rcx & 0xffffffff) & 0x1u64) & 0xffffffff;
    rax = rdi;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rax = r8;
    r11 = ((r11 & 0xffffffff) & 0x3u64) & 0xffffffff;
    r8 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rax = rax.wrapping_sub(rdx);
    rax = (rax >> ((0x1u64 & 63) % 64));
    rax = rax.wrapping_add(rdx);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rax = (rax >> ((0x4u64 & 63) % 64));
    rax = ((rax & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    r9 = (read_mem((rdx.wrapping_add(rcx.wrapping_mul(4))), 4, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff) ^ (r8 & 0xffffffff)) & 0xffffffff;
    r10 = ((r10 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = rdi;
    rdi = read_mem((rsp.wrapping_add(0x10)), 8, seed, &stack);
    r10 = ((r10 & 0xffffffff).wrapping_add(1)) & 0xffffffff;
    rcx = (rcx & !0xffu64) | (((r10 & 0xff)) & 0xff);
    r9 = (((r9 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rcx = (read_mem((rdx.wrapping_add(r11.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_mul((rcx & 0xffffffff))) & 0xffffffff;
    rcx = rbx;
    { let p = (rax as u128).wrapping_mul(rbx as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = rcx.wrapping_sub(rdx);
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rcx = rcx.wrapping_add(rdx);
    rcx = (rcx >> ((0x4u64 & 63) % 64));
    rcx = ((rcx & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    rbx = ((rbx & 0xffffffff).wrapping_sub((rcx & 0xffffffff))) & 0xffffffff;
    rcx = ((rbx.wrapping_add(0x1))) & 0xffffffff;
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    r8 = (((r8 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_sub((r8 & 0xffffffff))) & 0xffffffff;
    rax = ((r9 & 0xffffffff)) & 0xffffffff;
    return rax as u32;
}
fn routine_18(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    write_mem((rsp.wrapping_add(0x10)), rdi, 8, &mut stack);
    r11 = rcx;
    rbx = r9;
    r9 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rdi = 0x842108421084211u64;
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rax = rdi;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = rcx.wrapping_sub(1);
    rax = r8;
    rcx = ((rcx & 0xffffffff) & 0x1u64) & 0xffffffff;
    rax = rax.wrapping_sub(rdx);
    rax = (rax >> ((0x1u64 & 63) % 64));
    r10 = ((r9 & 0xffffffff)) & 0xffffffff;
    rax = rax.wrapping_add(rdx);
    r11 = ((r11 & 0xffffffff) & 0x3u64) & 0xffffffff;
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rax = (rax >> ((0x4u64 & 63) % 64));
    rax = ((rax & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    r10 = ((r10 & 0xffffffff).wrapping_sub(read_mem((rdx.wrapping_add(rcx.wrapping_mul(4))), 4, seed, &stack))) & 0xffffffff;
    r8 = ((r8 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = rdi;
    rdi = read_mem((rsp.wrapping_add(0x10)), 8, seed, &stack);
    r8 = ((r8 & 0xffffffff).wrapping_add(1)) & 0xffffffff;
    rcx = (rcx & !0xffu64) | (((r8 & 0xff)) & 0xff);
    r10 = (((r10 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rcx = (read_mem((rdx.wrapping_add(r11.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r10 = ((r10 & 0xffffffff).wrapping_mul((rcx & 0xffffffff))) & 0xffffffff;
    rcx = rbx;
    { let p = (rax as u128).wrapping_mul(rbx as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = rcx.wrapping_sub(rdx);
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rcx = rcx.wrapping_add(rdx);
    rcx = (rcx >> ((0x4u64 & 63) % 64));
    rcx = ((rcx & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    rbx = ((rbx & 0xffffffff).wrapping_sub((rcx & 0xffffffff))) & 0xffffffff;
    rcx = ((rbx.wrapping_add(0x1))) & 0xffffffff;
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    r9 = (((r9 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    r10 = ((r10 & 0xffffffff) ^ (r9 & 0xffffffff)) & 0xffffffff;
    rax = ((r10 & 0xffffffff)) & 0xffffffff;
    return rax as u32;
}
fn routine_19(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    write_mem((rsp.wrapping_add(0x10)), rdi, 8, &mut stack);
    r11 = rcx;
    rbx = r9;
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rdi = 0x842108421084211u64;
    rcx = rcx.wrapping_sub(1);
    r10 = r8;
    rcx = ((rcx & 0xffffffff) & 0x1u64) & 0xffffffff;
    rax = rdi;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rax = r8;
    r11 = ((r11 & 0xffffffff) & 0x3u64) & 0xffffffff;
    r8 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rax = rax.wrapping_sub(rdx);
    rax = (rax >> ((0x1u64 & 63) % 64));
    rax = rax.wrapping_add(rdx);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rax = (rax >> ((0x4u64 & 63) % 64));
    rax = ((rax & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    r9 = (read_mem((rdx.wrapping_add(rcx.wrapping_mul(4))), 4, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_sub((r8 & 0xffffffff))) & 0xffffffff;
    r10 = ((r10 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = rdi;
    rdi = read_mem((rsp.wrapping_add(0x10)), 8, seed, &stack);
    r10 = ((r10 & 0xffffffff).wrapping_add(1)) & 0xffffffff;
    rcx = (rcx & !0xffu64) | (((r10 & 0xff)) & 0xff);
    r9 = (((r9 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rcx = (read_mem((rdx.wrapping_add(r11.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_mul((rcx & 0xffffffff))) & 0xffffffff;
    rcx = rbx;
    { let p = (rax as u128).wrapping_mul(rbx as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = rcx.wrapping_sub(rdx);
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rcx = rcx.wrapping_add(rdx);
    rcx = (rcx >> ((0x4u64 & 63) % 64));
    rcx = ((rcx & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    rbx = ((rbx & 0xffffffff).wrapping_sub((rcx & 0xffffffff))) & 0xffffffff;
    rcx = ((rbx.wrapping_add(0x1))) & 0xffffffff;
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    r8 = (((r8 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    r9 = ((r9 & 0xffffffff) ^ (r8 & 0xffffffff)) & 0xffffffff;
    rax = ((r9 & 0xffffffff)) & 0xffffffff;
    return rax as u32;
}
fn routine_20(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    write_mem((rsp.wrapping_add(0x10)), rdi, 8, &mut stack);
    r11 = rcx;
    rbx = r9;
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rdi = 0x842108421084211u64;
    rcx = rcx.wrapping_sub(1);
    r10 = r8;
    rcx = ((rcx & 0xffffffff) & 0x1u64) & 0xffffffff;
    rax = rdi;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rax = r8;
    r11 = ((r11 & 0xffffffff) & 0x3u64) & 0xffffffff;
    r8 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rax = rax.wrapping_sub(rdx);
    rax = (rax >> ((0x1u64 & 63) % 64));
    rax = rax.wrapping_add(rdx);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rax = (rax >> ((0x4u64 & 63) % 64));
    rax = ((rax & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    r9 = (read_mem((rdx.wrapping_add(rcx.wrapping_mul(4))), 4, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff) ^ (r8 & 0xffffffff)) & 0xffffffff;
    r10 = ((r10 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = rdi;
    rdi = read_mem((rsp.wrapping_add(0x10)), 8, seed, &stack);
    r10 = ((r10 & 0xffffffff).wrapping_add(1)) & 0xffffffff;
    rcx = ((r10 & 0xff)) & 0xffffffff;
    r9 = (((r9 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rcx = (read_mem((rdx.wrapping_add(r11.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_mul((rcx & 0xffffffff))) & 0xffffffff;
    rcx = rbx;
    { let p = (rax as u128).wrapping_mul(rbx as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = rcx.wrapping_sub(rdx);
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rcx = rcx.wrapping_add(rdx);
    rcx = (rcx >> ((0x4u64 & 63) % 64));
    rcx = ((rcx & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    rbx = ((rbx & 0xffffffff).wrapping_sub((rcx & 0xffffffff))) & 0xffffffff;
    rcx = ((rbx.wrapping_add(0x1))) & 0xffffffff;
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    r8 = (((r8 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    r9 = ((r9 & 0xffffffff) ^ (r8 & 0xffffffff)) & 0xffffffff;
    rax = ((r9 & 0xffffffff)) & 0xffffffff;
    return rax as u32;
}
fn routine_21(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    write_mem((rsp.wrapping_add(0x10)), rdi, 8, &mut stack);
    r11 = rcx;
    rbx = r9;
    r9 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rdi = 0x842108421084211u64;
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    r10 = ((r9 & 0xffffffff)) & 0xffffffff;
    rcx = rcx.wrapping_sub(1);
    rax = rdi;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = ((rcx & 0xffffffff) & 0x1u64) & 0xffffffff;
    rax = r8;
    rax = rax.wrapping_sub(rdx);
    r11 = ((r11 & 0xffffffff) & 0x3u64) & 0xffffffff;
    rax = (rax >> ((0x1u64 & 63) % 64));
    rax = rax.wrapping_add(rdx);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rax = (rax >> ((0x4u64 & 63) % 64));
    rax = ((rax & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    r10 = ((r10 & 0xffffffff).wrapping_sub(read_mem((rdx.wrapping_add(rcx.wrapping_mul(4))), 4, seed, &stack))) & 0xffffffff;
    r8 = ((r8 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = rdi;
    rdi = read_mem((rsp.wrapping_add(0x10)), 8, seed, &stack);
    r8 = ((r8 & 0xffffffff).wrapping_add(1)) & 0xffffffff;
    rcx = (rcx & !0xffu64) | (((r8 & 0xff)) & 0xff);
    r10 = (((r10 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rcx = (read_mem((rdx.wrapping_add(r11.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r10 = ((r10 & 0xffffffff).wrapping_mul((rcx & 0xffffffff))) & 0xffffffff;
    rcx = rbx;
    { let p = (rax as u128).wrapping_mul(rbx as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = rcx.wrapping_sub(rdx);
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rcx = rcx.wrapping_add(rdx);
    rcx = (rcx >> ((0x4u64 & 63) % 64));
    rcx = ((rcx & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    rbx = ((rbx & 0xffffffff).wrapping_sub((rcx & 0xffffffff))) & 0xffffffff;
    rcx = ((rbx.wrapping_add(0x1))) & 0xffffffff;
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    r9 = (((r9 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rax = ((r9.wrapping_add(r10.wrapping_mul(1)))) & 0xffffffff;
    return rax as u32;
}
fn routine_22(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    write_mem((rsp.wrapping_add(0x10)), rdi, 8, &mut stack);
    r11 = rcx;
    rbx = r9;
    r9 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rdi = 0x842108421084211u64;
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rax = rdi;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = rcx.wrapping_sub(1);
    rax = r8;
    rcx = ((rcx & 0xffffffff) & 0x1u64) & 0xffffffff;
    rax = rax.wrapping_sub(rdx);
    rax = (rax >> ((0x1u64 & 63) % 64));
    r10 = ((r9 & 0xffffffff)) & 0xffffffff;
    rax = rax.wrapping_add(rdx);
    r11 = ((r11 & 0xffffffff) & 0x3u64) & 0xffffffff;
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rax = (rax >> ((0x4u64 & 63) % 64));
    rax = ((rax & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    r10 = ((r10 & 0xffffffff).wrapping_sub(read_mem((rdx.wrapping_add(rcx.wrapping_mul(4))), 4, seed, &stack))) & 0xffffffff;
    r8 = ((r8 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = rdi;
    rdi = read_mem((rsp.wrapping_add(0x10)), 8, seed, &stack);
    r8 = ((r8 & 0xffffffff).wrapping_add(1)) & 0xffffffff;
    rcx = ((r8 & 0xff)) & 0xffffffff;
    r10 = (((r10 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rcx = (read_mem((rdx.wrapping_add(r11.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r10 = ((r10 & 0xffffffff).wrapping_mul((rcx & 0xffffffff))) & 0xffffffff;
    rcx = rbx;
    { let p = (rax as u128).wrapping_mul(rbx as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = rcx.wrapping_sub(rdx);
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rcx = rcx.wrapping_add(rdx);
    rcx = (rcx >> ((0x4u64 & 63) % 64));
    rcx = ((rcx & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    rbx = ((rbx & 0xffffffff).wrapping_sub((rcx & 0xffffffff))) & 0xffffffff;
    rcx = ((rbx.wrapping_add(0x1))) & 0xffffffff;
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    r9 = (((r9 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    r10 = ((r10 & 0xffffffff).wrapping_sub((r9 & 0xffffffff))) & 0xffffffff;
    rax = ((r10 & 0xffffffff)) & 0xffffffff;
    return rax as u32;
}
fn routine_23(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    write_mem((rsp.wrapping_add(0x10)), rdi, 8, &mut stack);
    r11 = rcx;
    rbx = r9;
    r9 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rdi = 0x842108421084211u64;
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rax = rdi;
    { let p = (rax as u128).wrapping_mul(r8 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = rcx.wrapping_sub(1);
    rax = r8;
    rcx = ((rcx & 0xffffffff) & 0x1u64) & 0xffffffff;
    rax = rax.wrapping_sub(rdx);
    rax = (rax >> ((0x1u64 & 63) % 64));
    r10 = ((r9 & 0xffffffff)) & 0xffffffff;
    rax = rax.wrapping_add(rdx);
    r11 = ((r11 & 0xffffffff) & 0x3u64) & 0xffffffff;
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rax = (rax >> ((0x4u64 & 63) % 64));
    rax = ((rax & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    r10 = ((r10 & 0xffffffff).wrapping_sub(read_mem((rdx.wrapping_add(rcx.wrapping_mul(4))), 4, seed, &stack))) & 0xffffffff;
    r8 = ((r8 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = rdi;
    rdi = read_mem((rsp.wrapping_add(0x10)), 8, seed, &stack);
    r8 = ((r8 & 0xffffffff).wrapping_add(1)) & 0xffffffff;
    rcx = (rcx & !0xffu64) | (((r8 & 0xff)) & 0xff);
    r10 = (((r10 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rcx = (read_mem((rdx.wrapping_add(r11.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r10 = ((r10 & 0xffffffff).wrapping_mul((rcx & 0xffffffff))) & 0xffffffff;
    rcx = rbx;
    { let p = (rax as u128).wrapping_mul(rbx as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = rcx.wrapping_sub(rdx);
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rcx = rcx.wrapping_add(rdx);
    rcx = (rcx >> ((0x4u64 & 63) % 64));
    rcx = ((rcx & 0xffffffff).wrapping_mul(0x1fu64)) & 0xffffffff;
    rbx = ((rbx & 0xffffffff).wrapping_sub((rcx & 0xffffffff))) & 0xffffffff;
    rcx = ((rbx.wrapping_add(0x1))) & 0xffffffff;
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    r9 = (((r9 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    r10 = ((r10 & 0xffffffff) ^ (r9 & 0xffffffff)) & 0xffffffff;
    rax = ((r10 & 0xffffffff)) & 0xffffffff;
    return rax as u32;
}
fn routine_24(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    write_mem((rsp.wrapping_add(0x8)), rbx, 8, &mut stack);
    r10 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    r9 = rdx;
    r11 = rcx;
    rbx = r8;
    r8 = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rax = 0x8888888888888889u64;
    { let p = (rax as u128).wrapping_mul(rdx as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    r11 = ((r11 & 0xffffffff) & 0x3u64) & 0xffffffff;
    r10 = (!(r10 & 0xffffffff)) & 0xffffffff;
    rdx = (rdx >> ((0x3u64 & 63) % 64));
    rax = ((rdx & 0xffffffff).wrapping_mul(0xfu64)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = 0xaaaaaaaaaaaaaaabu64;
    { let p = (rax as u128).wrapping_mul(rbx as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = ((r9.wrapping_add(0x1))) & 0xffffffff;
    r10 = (((r10 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rcx = (read_mem((r8.wrapping_add(r11.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r10 = ((r10 & 0xffffffff).wrapping_add((rcx & 0xffffffff))) & 0xffffffff;
    rdx = (rdx >> ((0x1u64 & 63) % 64));
    rcx = (rbx.wrapping_add(0x1));
    rdx = rdx.wrapping_add(r11);
    rbx = read_mem((rsp.wrapping_add(0x8)), 8, seed, &stack);
    rcx = rcx.wrapping_add(rdx);
    rcx = ((rcx & 0xffffffff) & 0x3u64) & 0xffffffff;
    rax = (read_mem((r8.wrapping_add(rcx.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rax = ((rax & 0xffffffff).wrapping_mul((r10 & 0xffffffff))) & 0xffffffff;
    return rax as u32;
}
fn routine_25(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    r9 = rdx;
    r10 = rcx;
    r11 = r8;
    rax = 0x8888888888888889u64;
    r8 = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    r10 = ((r10 & 0xffffffff) & 0x3u64) & 0xffffffff;
    { let p = (rax as u128).wrapping_mul(rdx as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rdx = (rdx >> ((0x3u64 & 63) % 64));
    rax = ((rdx & 0xffffffff).wrapping_mul(0xfu64)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = 0xaaaaaaaaaaaaaaabu64;
    { let p = (rax as u128).wrapping_mul(r11 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = ((r9.wrapping_add(0x1))) & 0xffffffff;
    r9 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    r9 = (((r9 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rcx = (read_mem((r8.wrapping_add(r10.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_sub((rcx & 0xffffffff))) & 0xffffffff;
    rdx = (rdx >> ((0x1u64 & 63) % 64));
    rdx = rdx.wrapping_add(r10);
    rcx = (r11.wrapping_add(0x1));
    rcx = rcx.wrapping_add(rdx);
    rcx = ((rcx & 0xffffffff) & 0x3u64) & 0xffffffff;
    rax = (read_mem((r8.wrapping_add(rcx.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rax = ((rax & 0xffffffff).wrapping_mul((r9 & 0xffffffff))) & 0xffffffff;
    return rax as u32;
}
fn routine_26(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    r9 = rdx;
    r10 = rcx;
    r11 = r8;
    rax = 0x8888888888888889u64;
    r8 = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    r10 = ((r10 & 0xffffffff) & 0x3u64) & 0xffffffff;
    { let p = (rax as u128).wrapping_mul(rdx as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rdx = (rdx >> ((0x3u64 & 63) % 64));
    rax = ((rdx & 0xffffffff).wrapping_mul(0xfu64)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff).wrapping_sub((rax & 0xffffffff))) & 0xffffffff;
    rax = 0xaaaaaaaaaaaaaaabu64;
    { let p = (rax as u128).wrapping_mul(r11 as u128); rax = p as u64; rdx = (p >> 64) as u64; }
    rcx = ((r9.wrapping_add(0x1))) & 0xffffffff;
    r9 = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    r9 = (((r9 & 0xffffffff) as u32).rotate_right(((rcx & 0xff) & 31) as u32) as u64) & 0xffffffff;
    rcx = (read_mem((r8.wrapping_add(r10.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    r9 = ((r9 & 0xffffffff) ^ (rcx & 0xffffffff)) & 0xffffffff;
    rdx = (rdx >> ((0x1u64 & 63) % 64));
    rdx = rdx.wrapping_add(r10);
    rcx = (r11.wrapping_add(0x1));
    rcx = rcx.wrapping_add(rdx);
    rcx = ((rcx & 0xffffffff) & 0x3u64) & 0xffffffff;
    rax = (read_mem((r8.wrapping_add(rcx.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rax = ((rax & 0xffffffff).wrapping_mul((r9 & 0xffffffff))) & 0xffffffff;
    return rax as u32;
}
fn routine_27(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rcx = ((rcx & 0xffffffff) & 0x1u64) & 0xffffffff;
    rax = (rcx.wrapping_add(0xffffffffffffffff));
    rax = ((rax & 0xffffffff) & 0x1u64) & 0xffffffff;
    r8 = (read_mem((rdx.wrapping_add(rcx.wrapping_mul(4))), 4, seed, &stack)) & 0xffffffff;
    r8 = ((r8 & 0xffffffff) ^ read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rax = (read_mem((rdx.wrapping_add(rax.wrapping_mul(4))), 4, seed, &stack)) & 0xffffffff;
    rax = ((rax & 0xffffffff).wrapping_sub((r8 & 0xffffffff))) & 0xffffffff;
    return rax as u32;
}
fn routine_28(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    rax = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rcx = ((rcx & 0xffffffff) & 0x1u64) & 0xffffffff;
    rdx = (rcx.wrapping_add(0xffffffffffffffff));
    rcx = (read_mem((rax.wrapping_add(rcx.wrapping_mul(4))), 4, seed, &stack)) & 0xffffffff;
    rdx = ((rdx & 0xffffffff) & 0x1u64) & 0xffffffff;
    rax = (read_mem((rax.wrapping_add(rdx.wrapping_mul(4))), 4, seed, &stack)) & 0xffffffff;
    rax = ((rax & 0xffffffff) ^ (rcx & 0xffffffff)) & 0xffffffff;
    rax = ((rax & 0xffffffff) ^ read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    return rax as u32;
}
fn routine_29(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    r8 = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    rax = rcx;
    rax = ((rax & 0xffffffff) & 0x3u64) & 0xffffffff;
    rcx = (rcx >> ((0x1u64 & 63) % 64));
    rcx = rcx.wrapping_sub(1);
    rcx = ((rcx & 0xffffffff) & 0x1u64) & 0xffffffff;
    rdx = (read_mem((r8.wrapping_add(rax.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rax = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rax = ((rax & 0xffffffff).wrapping_sub((rdx & 0xffffffff))) & 0xffffffff;
    rax = ((rax & 0xffffffff) ^ read_mem((r8.wrapping_add(rcx.wrapping_mul(4))), 4, seed, &stack)) & 0xffffffff;
    return rax as u32;
}
fn routine_30(round: u32, b0: u32, b1: u32, b2: u32, b3: u32, seed: u64, state: u32) -> u32 {
    let (mut rax, mut rbx, mut rcx, mut rdx, mut rdi, mut r8, mut r9, mut r10, mut r11) = (0u64, 0u64, round as u64, b0 as u64, 0u64, b1 as u64, b2 as u64, 0u64, 0u64);
    let mut rsp: u64 = 0x2000; let mut stack = [0u64; 32];
    stack[0x28 / 8] = b3 as u64; stack[0x30 / 8] = 0x1000; stack[0x38 / 8] = state as u64;
    let _ = (&mut rbx, &mut rdi, &mut rsp);
    rdx = read_mem((rsp.wrapping_add(0x30)), 8, seed, &stack);
    r8 = rcx;
    rax = (read_mem((rsp.wrapping_add(0x38)), 4, seed, &stack)) & 0xffffffff;
    rcx = ((rcx & 0xffffffff) & 0x3u64) & 0xffffffff;
    r8 = (r8 >> ((0x1u64 & 63) % 64));
    r8 = r8.wrapping_sub(1);
    r8 = ((r8 & 0xffffffff) & 0x1u64) & 0xffffffff;
    rcx = (read_mem((rdx.wrapping_add(rcx.wrapping_mul(2))), 2, seed, &stack)) & 0xffffffff;
    rax = ((rax & 0xffffffff).wrapping_sub(read_mem((rdx.wrapping_add(r8.wrapping_mul(4))), 4, seed, &stack))) & 0xffffffff;
    rax = ((rax & 0xffffffff).wrapping_sub((rcx & 0xffffffff))) & 0xffffffff;
    return rax as u32;
}
