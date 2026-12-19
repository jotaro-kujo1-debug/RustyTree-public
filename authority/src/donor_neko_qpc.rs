//! NekoNT performance-counter arithmetic, woven into the translator.
//!
//! Adapted from NekoNT `qpc_math.h` (donors/code/nekont/qpc_math.h),
//! Copyright the NekoNT authors, licensed GPL-3.0 (see
//! donors/code/nekont/LICENSE; credited in donors/CREDITS.md).
//! RustyTree is GPL-3.0, so this port keeps that license.
//!
//! The block NekoNT publishes in KUSER_SHARED_DATA: counter (100 ns
//! ticks) = base_qpc + (((tsc - base_tsc) * scale + base_frac) >> 64),
//! valid while tsc - base_tsc <= max_age. No I/O; the live Wine path
//! (nk-om IOCTL 0x222070) holds one block and answers from here, so
//! the counter a Windows program reads never goes backwards across
//! republishes, sleep/resume, or a stale block.

pub const NKQ_MAGIC: u32 = 0x3151_5055;
pub const NKQ_OFFSET: usize = 0xe00;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NkQpc {
    pub magic: u32,
    pub seq: u32, // odd while the block is being written
    pub base_tsc: u64,
    pub base_qpc: u64,
    pub base_frac: u64,
    pub scale: u64,   // ticks per CPU tick, 0.64 fixed point
    pub max_age: u64, // CPU ticks: older than this, nobody computes from the block
    pub floor: u64,   // while the route is off, the counter is never below this
    pub base_mono: u64, // host only: the Linux clock at base_tsc, in ticks
}

impl Default for NkQpc {
    fn default() -> Self {
        Self { magic: 0, seq: 0, base_tsc: 0, base_qpc: 0, base_frac: 0,
               scale: 0, max_age: 0, floor: 0, base_mono: 0 }
    }
}

impl NkQpc {
    pub fn value(&self, tsc: u64) -> (u64, u64) {
        let t = (tsc.wrapping_sub(self.base_tsc) as u128) * self.scale as u128
            + self.base_frac as u128;
        (self.base_qpc.wrapping_add((t >> 64) as u64), t as u64)
    }
    pub fn fresh(&self, tsc: u64) -> bool {
        tsc.wrapping_sub(self.base_tsc) <= self.max_age // unsigned: an earlier tsc is not fresh
    }
    /// The most any reader of this block can compute.
    pub fn cap(&self) -> u64 { self.value(self.base_tsc.wrapping_add(self.max_age)).0 }
    /// What follows a block that is too old, at Linux time `mono`: at or
    /// above anything a reader can have computed from it (see the C
    /// header for the sleep/resume argument).
    pub fn least(&self, mono: u64) -> u64 {
        let d = mono.saturating_sub(self.base_mono);
        let ran = self.base_qpc.wrapping_add(d).wrapping_add(d / 500).wrapping_add(20);
        ran.min(self.cap())
    }
    pub fn off_floor(&self, tsc: u64, mono: u64) -> u64 {
        let v = if self.fresh(tsc) { self.value(tsc).0 } else { self.least(mono) };
        v.wrapping_add(1)
    }
    /// The block that follows `self` at CPU time `tsc`. `was_on`: self was
    /// published with the route on. `mono`/`mono_frac`: Linux clock at tsc
    /// in ticks (0.64 fraction). `rate`: measured ticks per CPU tick.
    /// The counter never goes backwards; a lead over the Linux clock is
    /// removed by running up to 0.1% slow, a lag over 1 ms is stepped over.
    pub fn next(&self, was_on: bool, tsc: u64, mono: u64, mono_frac: u64, rate: u64) -> NkQpc {
        let (base, frac) = if !was_on || !self.fresh(tsc) {
            let least = if was_on { self.least(mono) } else { self.floor };
            if mono >= least { (mono, mono_frac) } else { (least, 0) }
        } else {
            let (v, f) = self.value(tsc);
            if (mono as i64).wrapping_sub(v as i64) > 10000 { (mono, mono_frac) } else { (v, f) }
        };
        let err = (mono as i64).wrapping_sub(base as i64) as i128; // removed over 100 ms
        let lim = (rate / 1000) as i128;
        let adj = (rate as i128 * err / 1_000_000).clamp(-lim, lim);
        NkQpc {
            magic: NKQ_MAGIC, seq: self.seq.wrapping_add(2),
            base_tsc: tsc, base_qpc: base, base_frac: frac, base_mono: mono,
            scale: (rate as i128 + adj) as u64,
            max_age: ((1_000_000u128 << 64) / rate as u128) as u64,
            floor: self.floor.max(base),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // 3 GHz CPU, 10 MHz ticks: rate = 2^64 / 300 in 0.64 fixed point.
    const RATE: u64 = ((1u128 << 64) / 300) as u64;
    fn published() -> NkQpc {
        NkQpc::default().next(false, 1_000_000, 5_000_000, 0, RATE)
    }
    #[test]
    fn value_advances_at_rate() {
        let p = published();
        assert_eq!(p.magic, NKQ_MAGIC);
        assert_eq!(p.value(1_000_000).0, 5_000_000);
        // 300_000 CPU ticks at 1/300 tick each = 1000 counter ticks.
        let d = p.value(1_300_000).0 - 5_000_000;
        assert!((999..=1001).contains(&d), "delta {d}");
        assert!(p.fresh(1_300_000));
        assert!(!p.fresh(999_999), "earlier tsc is not fresh");
    }
    #[test]
    fn never_goes_backwards_across_republish_and_stale() {
        let mut p = published();
        let mut last = 0;
        for i in 0..5u64 {
            let tsc = 1_000_000 + i * 3_000_000; // 1 ms steps, past max_age sometimes
            let mono = 5_000_000 + i * 10_000;
            let seen = if p.fresh(tsc) { p.value(tsc).0 } else { p.least(mono) };
            assert!(seen >= last, "cycle {i}: {seen} < {last}");
            last = seen;
            p = p.next(true, tsc, mono, 0, RATE);
            assert!(p.base_qpc >= last || p.base_qpc + 20 >= last);
            assert!(p.floor >= p.base_qpc);
        }
        // Stale block after sleep: least stays next to Linux clock, below cap.
        let stale = published();
        let after_sleep = stale.least(5_000_000 + 10_000);
        assert!(after_sleep <= stale.cap());
        assert!(after_sleep >= 5_000_000);
        assert_eq!(stale.off_floor(1_000_000, 5_000_000), 5_000_001);
    }
}
