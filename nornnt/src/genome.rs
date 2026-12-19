//! The genome — the heritable, mutable blueprint of a Norn.
//!
//! Modelled on the Creatures genome: a flat binary blob with a small header
//! and a series of genes. The genuine GEN file format starts with the magic
//! cookie `dna3`, then genes delimited by `gene` markers (lisdude.com CDN
//! GEN File Format doc; creatures.wiki). NornNT uses its own magic (`NORN`)
//! and a simpler layout, but keeps the same shape: header + genes, with the
//! moniker as the creature's unique id.
//!
//! The genome is the BLUEPRINT only — it is small (~10 KB target, in
//! practice a few hundred bytes for a subsystem Norn). The live brain state
//! (neuron activations, current dendrite weights, drive levels) is a
//! separate runtime structure saved alongside it (see `brain::BrainState`).
//!
//! Serialization is hand-rolled little-endian (no external crates — this
//! crate has zero dependencies, and the orakernel tree is std-only). This
//! deliberately does NOT use bincode: the format must be readable without
//! any third-party crate, so a future AI can parse a saved Norn with plain
//! code.

use crate::NornError;

/// Current genome format version. Bump when the layout changes; `from_bytes`
/// rejects anything else.
pub const GENOME_VERSION: u32 = 1;

/// Magic bytes at the start of every serialized genome.
pub const GENOME_MAGIC: [u8; 4] = *b"NORN";

/// One brain lobe's gene: topology + the SVRule program for its cells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LobeGene {
    pub id: u8,
    /// Number of cells (neurons) in this lobe.
    pub cell_count: u16,
    /// Which lobe feeds this lobe's dendrites.
    pub dendrite_source: u8,
    /// Minimum connections per cell.
    pub dendrite_min: u8,
    /// Maximum connections per cell.
    pub dendrite_max: u8,
    /// Maximum long-term weight (0-255).
    pub max_ltw: u8,
    /// Minimum base connection strength (0-255).
    pub min_strength: u8,
    /// The SVRule opcode program (3 bytes per entry, up to 16 entries,
    /// mirroring the Creatures SVRule layout). See `svrule`.
    pub sv_rule: Vec<u8>,
}

/// Drive parameters: base levels, per-tick decay, and thresholds, one entry
/// per drive (order: curiosity, competence, sociability, discovery,
/// satisfaction, rest — see `drives`).
#[derive(Debug, Clone, PartialEq)]
pub struct DriveGene {
    pub base: [f32; 6],
    pub decay: [f32; 6],
    pub thresholds: [f32; 6],
}

impl Default for DriveGene {
    fn default() -> Self {
        DriveGene {
            base: [0.5, 0.5, 0.3, 0.5, 0.5, 0.2],
            decay: [0.001, 0.001, 0.001, 0.001, 0.002, 0.001],
            thresholds: [0.8, 0.8, 0.7, 0.8, 0.9, 0.6],
        }
    }
}

/// One chemical's gene: id, half-life in ticks, initial level.
#[derive(Debug, Clone, PartialEq)]
pub struct ChemGene {
    pub id: u8,
    pub half_life_ticks: u32,
    pub initial: f32,
}

/// Biochemistry genes: the chemical set this Norn is born with.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BiochemGene {
    pub chemicals: Vec<ChemGene>,
}

/// Mutation parameters: how much the genome may drift per generation.
#[derive(Debug, Clone, PartialEq)]
pub struct MutationGene {
    pub rate: f32,
    pub strength: f32,
}

impl Default for MutationGene {
    fn default() -> Self {
        MutationGene {
            rate: 0.01,
            strength: 0.1,
        }
    }
}

/// The genome: header + lobe genes + drive genes + biochemistry + mutation.
#[derive(Debug, Clone, PartialEq)]
pub struct Genome {
    pub version: u32,
    /// Unique id, like the Creatures genetic moniker (4 bytes).
    pub moniker: [u8; 4],
    pub generation: u16,
    /// Subsystem id (see `crate::subsystem`).
    pub subsystem: u8,
    pub flags: u8,
    pub lobes: Vec<LobeGene>,
    pub drives: DriveGene,
    pub biochem: BiochemGene,
    pub mutation: MutationGene,
}

impl Genome {
    /// Build a genome for a subsystem with the standard 5-lobe layout.
    /// `cell_counts` is [perception, drive, memory, decision, social].
    pub fn new(subsystem: u8, moniker: [u8; 4], cell_counts: [u16; 5]) -> Self {
        let sources = [
            crate::lobe::PERCEPTION, // perception feeds itself (sensory input)
            crate::lobe::PERCEPTION, // drive reads perception
            crate::lobe::PERCEPTION, // memory reads perception
            crate::lobe::MEMORY,     // decision reads memory
            crate::lobe::DECISION,   // social reads decision
        ];
        let lobes = (0..5u8)
            .map(|i| LobeGene {
                id: i,
                cell_count: cell_counts[i as usize],
                dendrite_source: sources[i as usize],
                dendrite_min: 2,
                dendrite_max: 6,
                max_ltw: 200,
                min_strength: 64,
                sv_rule: crate::svrule::SvRule::default_update().to_bytes(),
            })
            .collect();
        Genome {
            version: GENOME_VERSION,
            moniker,
            generation: 0,
            subsystem,
            flags: 0,
            lobes,
            drives: DriveGene::default(),
            biochem: BiochemGene {
                chemicals: vec![
                    ChemGene { id: 0, half_life_ticks: 100, initial: 0.5 },
                    ChemGene { id: 1, half_life_ticks: 50, initial: 0.2 },
                ],
            },
            mutation: MutationGene::default(),
        }
    }

    /// The Synchronization Norn's default genome: small lobes, because a
    /// sync subsystem has a narrow, well-defined API surface.
    pub fn sync_default(moniker: [u8; 4]) -> Self {
        Genome::new(crate::subsystem::SYNC, moniker, [16, 6, 32, 8, 8])
    }

    /// Serialize to a flat little-endian byte buffer.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&GENOME_MAGIC);
        out.extend_from_slice(&self.version.to_le_bytes());
        out.extend_from_slice(&self.moniker);
        out.extend_from_slice(&self.generation.to_le_bytes());
        out.push(self.subsystem);
        out.push(self.flags);
        out.push(self.lobes.len() as u8);
        for lobe in &self.lobes {
            out.push(lobe.id);
            out.extend_from_slice(&lobe.cell_count.to_le_bytes());
            out.push(lobe.dendrite_source);
            out.push(lobe.dendrite_min);
            out.push(lobe.dendrite_max);
            out.push(lobe.max_ltw);
            out.push(lobe.min_strength);
            out.push(lobe.sv_rule.len() as u8);
            out.extend_from_slice(&lobe.sv_rule);
        }
        for v in self.drives.base {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in self.drives.decay {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in self.drives.thresholds {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.push(self.biochem.chemicals.len() as u8);
        for chem in &self.biochem.chemicals {
            out.push(chem.id);
            out.extend_from_slice(&chem.half_life_ticks.to_le_bytes());
            out.extend_from_slice(&chem.initial.to_le_bytes());
        }
        out.extend_from_slice(&self.mutation.rate.to_le_bytes());
        out.extend_from_slice(&self.mutation.strength.to_le_bytes());
        out
    }

    /// Deserialize. Validates magic + version; rejects anything else.
    pub fn from_bytes(buf: &[u8]) -> Result<Self, NornError> {
        let mut r = Reader::new(buf);
        let magic = r.take(4)?;
        if magic != GENOME_MAGIC {
            return Err(NornError::BadMagic);
        }
        let version = r.u32()?;
        if version != GENOME_VERSION {
            return Err(NornError::VersionMismatch {
                expected: GENOME_VERSION,
                found: version,
            });
        }
        let moniker: [u8; 4] = r.take(4)?.try_into().unwrap();
        let generation = r.u16()?;
        let subsystem = r.u8()?;
        if subsystem > crate::subsystem::GDI {
            return Err(NornError::InvalidSubsystem(subsystem));
        }
        let flags = r.u8()?;
        let lobe_count = r.u8()? as usize;
        let mut lobes = Vec::with_capacity(lobe_count);
        for _ in 0..lobe_count {
            let id = r.u8()?;
            let cell_count = r.u16()?;
            let dendrite_source = r.u8()?;
            let dendrite_min = r.u8()?;
            let dendrite_max = r.u8()?;
            let max_ltw = r.u8()?;
            let min_strength = r.u8()?;
            let rule_len = r.u8()? as usize;
            let sv_rule = r.take(rule_len)?.to_vec();
            lobes.push(LobeGene {
                id,
                cell_count,
                dendrite_source,
                dendrite_min,
                dendrite_max,
                max_ltw,
                min_strength,
                sv_rule,
            });
        }
        let mut base = [0f32; 6];
        let mut decay = [0f32; 6];
        let mut thresholds = [0f32; 6];
        for v in base.iter_mut() {
            *v = r.f32()?;
        }
        for v in decay.iter_mut() {
            *v = r.f32()?;
        }
        for v in thresholds.iter_mut() {
            *v = r.f32()?;
        }
        let chem_count = r.u8()? as usize;
        let mut chemicals = Vec::with_capacity(chem_count);
        for _ in 0..chem_count {
            let id = r.u8()?;
            let half_life_ticks = r.u32()?;
            let initial = r.f32()?;
            chemicals.push(ChemGene {
                id,
                half_life_ticks,
                initial,
            });
        }
        let rate = r.f32()?;
        let strength = r.f32()?;
        Ok(Genome {
            version,
            moniker,
            generation,
            subsystem,
            flags,
            lobes,
            drives: DriveGene {
                base,
                decay,
                thresholds,
            },
            biochem: BiochemGene { chemicals },
            mutation: MutationGene { rate, strength },
        })
    }
}

/// Minimal little-endian reader for genome parsing.
struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Reader { buf, pos: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], NornError> {
        if self.pos + n > self.buf.len() {
            return Err(NornError::CorruptGenome);
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    fn u8(&mut self) -> Result<u8, NornError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, NornError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn u32(&mut self) -> Result<u32, NornError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn f32(&mut self) -> Result<f32, NornError> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
}
