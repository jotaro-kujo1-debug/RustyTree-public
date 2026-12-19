//! Internal drives — borrowed from Creatures.
//!
//! A Norn does not only have assigned objectives; it has drives that push
//! it to act. The six drives are:
//! curiosity (explore unfamiliar functionality), competence (become better
//! at its subsystem), sociability (interact with other Norns), discovery
//! (understand something previously unknown), satisfaction (successfully
//! execute its responsibilities), and rest (return to ordinary simulated
//! life when nothing needs attention). Drives decay every tick and are
//! topped up by reward signals.

/// Drive indices into `DriveSet::levels`.
pub mod drive {
    pub const CURIOSITY: usize = 0;
    pub const COMPETENCE: usize = 1;
    pub const SOCIABILITY: usize = 2;
    pub const DISCOVERY: usize = 3;
    pub const SATISFACTION: usize = 4;
    pub const REST: usize = 5;
}

/// Names for the six drives, in index order.
pub const DRIVE_NAMES: [&str; 6] = [
    "curiosity",
    "competence",
    "sociability",
    "discovery",
    "satisfaction",
    "rest",
];

/// The six drive levels, each 0.0..=1.0.
#[derive(Debug, Clone, PartialEq)]
pub struct DriveSet {
    pub levels: [f32; 6],
}

impl DriveSet {
    pub fn new(base: [f32; 6]) -> Self {
        DriveSet {
            levels: base.map(|v| v.clamp(0.0, 1.0)),
        }
    }

    pub fn get(&self, index: usize) -> f32 {
        self.levels[index]
    }

    /// Adjust a drive by `delta`, clamped to 0.0..=1.0.
    pub fn add(&mut self, index: usize, delta: f32) {
        self.levels[index] = (self.levels[index] + delta).clamp(0.0, 1.0);
    }

    /// Per-tick decay: every drive loses `rates[i]` per tick.
    pub fn decay(&mut self, rates: [f32; 6]) {
        for i in 0..6 {
            self.levels[i] = (self.levels[i] - rates[i]).max(0.0);
        }
    }

    /// The strongest drive right now (index, level).
    pub fn dominant(&self) -> (usize, f32) {
        let mut best = (0, self.levels[0]);
        for i in 1..6 {
            if self.levels[i] > best.1 {
                best = (i, self.levels[i]);
            }
        }
        best
    }
}
