//! The brain: live state on top of the genome.
//!
//! The genome is the blueprint; the brain is what runs. Cells hold
//! activations (0-255), dendrites hold the connections with short-term and
//! long-term weights, and the whole thing ticks.
//!
//! Learning rule (simplified Hebbian, after the Creatures dendrite model
//! documented on creatures.wiki — "Brain" page — and in the C1 CBrain
//! serialization, which stores per-dendrite susceptibility, STW, LTW and
//! strength):
//!   stw = ltw + (susceptibility / 255) * reinforcement
//! Reinforcement is a signed amount in -1.0..=1.0 (success = +1.0, failure
//! = -1.0, scaled by the caller). STW decays toward LTW every tick; LTW
//! consolidates slowly toward STW on repeated reinforcement, so a lesson
//! that keeps paying off becomes permanent and a one-off does not.

use crate::genome::{Genome, LobeGene};
use crate::svrule::SvRule;
use crate::NornError;

/// One dendrite (connection). 10 bytes serialized.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dendrite {
    pub source_lobe: u8,
    pub source_cell: u16,
    pub dest_lobe: u8,
    pub dest_cell: u16,
    /// How much reinforcement affects this synapse (0-255).
    pub susceptibility: u8,
    /// Short-term weight (0-255, decays toward LTW).
    pub stw: u8,
    /// Long-term weight (0-255, persistent).
    pub ltw: u8,
    /// Base connection strength (0-255).
    pub strength: u8,
}

impl Dendrite {
    pub fn to_bytes(&self) -> [u8; 10] {
        let mut b = [0u8; 10];
        b[0] = self.source_lobe;
        b[1..3].copy_from_slice(&self.source_cell.to_le_bytes());
        b[3] = self.dest_lobe;
        b[4..6].copy_from_slice(&self.dest_cell.to_le_bytes());
        b[6] = self.susceptibility;
        b[7] = self.stw;
        b[8] = self.ltw;
        b[9] = self.strength;
        b
    }

    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        if b.len() != 10 {
            return None;
        }
        Some(Dendrite {
            source_lobe: b[0],
            source_cell: u16::from_le_bytes([b[1], b[2]]),
            dest_lobe: b[3],
            dest_cell: u16::from_le_bytes([b[4], b[5]]),
            susceptibility: b[6],
            stw: b[7],
            ltw: b[8],
            strength: b[9],
        })
    }
}

/// The live brain state. NOT part of the genome — it is saved alongside it.
#[derive(Debug, Clone, PartialEq)]
pub struct BrainState {
    /// [lobe][cell] -> activation 0-255. Lobe index is the lobe id.
    pub cells: Vec<Vec<u8>>,
    pub dendrites: Vec<Dendrite>,
    /// Current drive levels (see `drives`).
    pub drives: [f32; 6],
    /// Current chemical levels, parallel to the genome's chemical genes.
    pub chemicals: Vec<f32>,
    pub tick_count: u64,
}

/// Tiny deterministic PRNG (LCG) so dendrite wiring is reproducible from
/// the moniker without a `rand` dependency.
struct Lcg(u32);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        self.0
    }
}

impl BrainState {
    /// Build a fresh brain from a genome: cells zeroed, dendrites wired
    /// deterministically from the lobe genes.
    pub fn new_from_genome(genome: &Genome) -> Self {
        let mut cells: Vec<Vec<u8>> = Vec::new();
        for lobe in &genome.lobes {
            cells.push(vec![0u8; lobe.cell_count as usize]);
        }
        // Ensure the cells vector is indexed by lobe id even if the genome
        // lists lobes out of order.
        let max_id = genome.lobes.iter().map(|l| l.id).max().unwrap_or(0) as usize;
        while cells.len() <= max_id {
            cells.push(Vec::new());
        }

        let seed = u32::from_le_bytes(genome.moniker);
        let mut rng = Lcg(seed ^ 0x9E3779B9);
        let mut dendrites = Vec::new();
        for lobe in &genome.lobes {
            let src_cells = genome
                .lobes
                .iter()
                .find(|l| l.id == lobe.dendrite_source)
                .map(|l| l.cell_count)
                .unwrap_or(0);
            if src_cells == 0 || lobe.cell_count == 0 {
                continue;
            }
            for dest in 0..lobe.cell_count {
                let count = lobe.dendrite_min as usize
                    + (rng.next() as usize
                        % ((lobe.dendrite_max - lobe.dendrite_min + 1) as usize).max(1));
                for _ in 0..count {
                    let src = (rng.next() % src_cells as u32) as u16;
                    dendrites.push(Dendrite {
                        source_lobe: lobe.dendrite_source,
                        source_cell: src,
                        dest_lobe: lobe.id,
                        dest_cell: dest,
                        susceptibility: 128,
                        stw: 128,
                        ltw: 128,
                        strength: lobe.min_strength,
                    });
                }
            }
        }

        BrainState {
            cells,
            dendrites,
            drives: genome.drives.base,
            chemicals: genome
                .biochem
                .chemicals
                .iter()
                .map(|c| c.initial)
                .collect(),
            tick_count: 0,
        }
    }

    /// Set the perception lobe's cells from an encoded event (values
    /// 0-255, truncated to the lobe size), then run one spreading-activation
    /// pass: each downstream cell sums its dendrite inputs
    /// (source activation * strength / 255, gated by STW) and applies its
    /// lobe's SVRule program. Returns the decision lobe's activations.
    pub fn activate(&mut self, genome: &Genome, perception: &[u8]) -> Vec<u8> {
        let perc = crate::lobe::PERCEPTION as usize;
        if perc < self.cells.len() {
            for (i, cell) in self.cells[perc].iter_mut().enumerate() {
                *cell = perception.get(i).copied().unwrap_or(0);
            }
        }
        // Process lobes in id order so each lobe reads the fresh activations
        // of the lobe before it.
        let mut order: Vec<&LobeGene> = genome.lobes.iter().collect();
        order.sort_by_key(|l| l.id);
        for lobe in order {
            let id = lobe.id as usize;
            if id == perc || id >= self.cells.len() {
                continue;
            }
            let rule = SvRule::from_bytes(&lobe.sv_rule)
                .unwrap_or_else(SvRule::default_update);
            let mut next = vec![0u8; self.cells[id].len()];
            for (dest_idx, slot) in next.iter_mut().enumerate() {
                let mut input: u32 = 0;
                for d in self
                    .dendrites
                    .iter()
                    .filter(|d| d.dest_lobe as usize == id && d.dest_cell as usize == dest_idx)
                {
                    let src_act = self
                        .cells
                        .get(d.source_lobe as usize)
                        .and_then(|l| l.get(d.source_cell as usize))
                        .copied()
                        .unwrap_or(0) as u32;
                    // The effective weight is the short-term weight; the
                    // base strength gates how much signal can pass at all.
                    // (u32: 255*255*255 overflows u16.)
                    input += src_act * d.stw as u32 * d.strength as u32 / (255 * 255);
                }
                *slot = rule.eval(input.min(255) as u8);
            }
            self.cells[id] = next;
        }
        self.cells
            .get(crate::lobe::DECISION as usize)
            .cloned()
            .unwrap_or_default()
    }

    /// Reinforce (or punish) the brain: `amount` in -1.0..=1.0.
    /// STW moves by (susceptibility/255) * amount * 64; LTW consolidates
    /// one step toward STW. Positive reinforcement strengthens the paths
    /// that were just used; negative reinforcement weakens them.
    pub fn reinforce(&mut self, amount: f32) {
        let amount = amount.clamp(-1.0, 1.0);
        for d in self.dendrites.iter_mut() {
            let delta = (d.susceptibility as f32 / 255.0) * amount * 64.0;
            let stw = (d.stw as f32 + delta).clamp(0.0, 255.0) as u8;
            d.stw = stw;
            // Consolidation: LTW creeps toward STW, 1/16th of the gap.
            let gap = d.stw as i16 - d.ltw as i16;
            d.ltw = (d.ltw as i16 + gap / 16).clamp(0, 255) as u8;
        }
    }

    /// One brain tick: STW decays one step toward LTW, drives decay per
    /// the genome's drive gene, chemicals decay by half-life.
    pub fn tick(&mut self, genome: &Genome) {
        self.tick_count += 1;
        for d in self.dendrites.iter_mut() {
            if d.stw < d.ltw {
                d.stw += 1;
            } else if d.stw > d.ltw {
                d.stw -= 1;
            }
        }
        for i in 0..6 {
            self.drives[i] = (self.drives[i] - genome.drives.decay[i]).max(0.0);
        }
        for (i, chem) in genome.biochem.chemicals.iter().enumerate() {
            if let Some(level) = self.chemicals.get_mut(i) {
                if chem.half_life_ticks > 0 {
                    *level *= 0.5f32.powf(1.0 / chem.half_life_ticks as f32);
                }
            }
        }
    }

    /// Average STW across all dendrites (0-255) — a crude "how confident
    /// is this brain in its current wiring" readout, useful for tests.
    pub fn mean_stw(&self) -> f32 {
        if self.dendrites.is_empty() {
            return 0.0;
        }
        self.dendrites.iter().map(|d| d.stw as f32).sum::<f32>() / self.dendrites.len() as f32
    }

    /// Average LTW across all dendrites.
    pub fn mean_ltw(&self) -> f32 {
        if self.dendrites.is_empty() {
            return 0.0;
        }
        self.dendrites.iter().map(|d| d.ltw as f32).sum::<f32>() / self.dendrites.len() as f32
    }

    /// Serialize the brain state (hand-rolled LE, matching `genome.rs`).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(self.cells.len() as u32).to_le_bytes());
        for lobe in &self.cells {
            out.extend_from_slice(&(lobe.len() as u32).to_le_bytes());
            out.extend_from_slice(lobe);
        }
        out.extend_from_slice(&(self.dendrites.len() as u32).to_le_bytes());
        for d in &self.dendrites {
            out.extend_from_slice(&d.to_bytes());
        }
        for v in self.drives {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&(self.chemicals.len() as u32).to_le_bytes());
        for v in &self.chemicals {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&self.tick_count.to_le_bytes());
        out
    }

    /// Deserialize a brain state produced by `to_bytes`.
    pub fn from_bytes(buf: &[u8]) -> Result<Self, NornError> {
        let mut pos = 0usize;
        let lobe_count = read_u32(buf, &mut pos)? as usize;
        let mut cells = Vec::with_capacity(lobe_count);
        for _ in 0..lobe_count {
            let len = read_u32(buf, &mut pos)? as usize;
            cells.push(read_bytes(buf, &mut pos, len)?.to_vec());
        }
        let dend_count = read_u32(buf, &mut pos)? as usize;
        let mut dendrites = Vec::with_capacity(dend_count);
        for _ in 0..dend_count {
            let raw = read_bytes(buf, &mut pos, 10)?;
            dendrites.push(Dendrite::from_bytes(raw).ok_or(NornError::CorruptGenome)?);
        }
        let mut drives = [0f32; 6];
        for v in drives.iter_mut() {
            *v = read_f32(buf, &mut pos)?;
        }
        let chem_count = read_u32(buf, &mut pos)? as usize;
        let mut chemicals = Vec::with_capacity(chem_count);
        for _ in 0..chem_count {
            chemicals.push(read_f32(buf, &mut pos)?);
        }
        let tick_count = u64::from_le_bytes(read_bytes(buf, &mut pos, 8)?.try_into().unwrap());
        Ok(BrainState {
            cells,
            dendrites,
            drives,
            chemicals,
            tick_count,
        })
    }
}

/// Module-level readers (not closures: a closure borrowing `buf` cannot
/// return slices tied to the outer buffer's lifetime).
fn read_bytes<'a>(buf: &'a [u8], pos: &mut usize, n: usize) -> Result<&'a [u8], NornError> {
    if *pos + n > buf.len() {
        return Err(NornError::CorruptGenome);
    }
    let s = &buf[*pos..*pos + n];
    *pos += n;
    Ok(s)
}

fn read_u32(buf: &[u8], pos: &mut usize) -> Result<u32, NornError> {
    Ok(u32::from_le_bytes(
        read_bytes(buf, pos, 4)?.try_into().unwrap(),
    ))
}

fn read_f32(buf: &[u8], pos: &mut usize) -> Result<f32, NornError> {
    Ok(f32::from_le_bytes(
        read_bytes(buf, pos, 4)?.try_into().unwrap(),
    ))
}
