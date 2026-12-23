//! Genetics for the Norn learning layer.
//!
//! Design lifted from the Google AI Mode "MORE" rounds relayed
//! 2026-12-21 (nt-norn/src/genetics.rs: digital genome, genes
//! with dominance/mutation/crossover, breeding/mutation of
//! dendrite weights, hex export), re-implemented own Rust,
//! std only, deterministic RNG. Credit:
//! donors/google-ai-inverted-virt.md and
//! google-more-code/genetics.txt. No jealous Clippy --
//! explicitly rejected by Mikal 2026-12-21.
//!
//! Relevance: a genome is the heritable part of a Brain --
//! per-dendrite weights plus trait genes (mutability, decay,
//! curiosity, pain sensitivity). Breeding two manager-layer
//! brains that coped well with real pod telemetry and
//! mutating the offspring is how the Norn layer improves
//! across sessions without touching NK, LiberNT, or NekoNT.
//! The genome touches no hardware; applying it only sets
//! dendrite weights/susceptibility in a Brain.

use crate::{Brain, Rng};

/// Weight clamp, same range Brain dendrites use.
pub const WEIGHT_MIN: f32 = -2.0;
pub const WEIGHT_MAX: f32 = 2.0;

fn clamp01(v: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }
}
fn clamp_weight(v: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v.clamp(WEIGHT_MIN, WEIGHT_MAX) }
}

/// One gene: identity, how readily it mutates, how fast its
/// effect decays, curiosity/pain trait levels, and the
/// dendrite weights it carries. Traits are 0..=1, weights
/// are clamped to WEIGHT_MIN..=WEIGHT_MAX on every path in.
#[derive(Clone, Debug, PartialEq)]
pub struct Gene {
    pub id: u16,
    /// Probability scale for mutation of this gene, 0..=1.
    pub mutability: f32,
    /// Decay rate of this gene's traits/weights, 0..=1.
    pub decay: f32,
    /// Curiosity trait level, 0..=1.
    pub curiosity: f32,
    /// Pain sensitivity trait level, 0..=1.
    pub pain: f32,
    /// Dendrite weights carried by this gene.
    pub weights: Vec<f32>,
}

impl Gene {
    pub fn new(id: u16, mutability: f32, decay: f32, curiosity: f32, pain: f32, weights: Vec<f32>) -> Self {
        Gene {
            id,
            mutability: clamp01(mutability),
            decay: clamp01(decay),
            curiosity: clamp01(curiosity),
            pain: clamp01(pain),
            weights: weights.into_iter().map(clamp_weight).collect(),
        }
    }

    fn clamped(&mut self) {
        self.mutability = clamp01(self.mutability);
        self.decay = clamp01(self.decay);
        self.curiosity = clamp01(self.curiosity);
        self.pain = clamp01(self.pain);
        for w in self.weights.iter_mut() {
            *w = clamp_weight(*w);
        }
    }
}

/// A whole genome: generation counter plus its genes.
#[derive(Clone, Debug, PartialEq)]
pub struct Genome {
    pub generation: u32,
    pub genes: Vec<Gene>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenomeError {
    BadHex,
    BadMagic,
    BadVersion,
    Truncated,
    BadChecksum,
    TrailingBytes,
}

const MAGIC: &[u8; 4] = b"RTNG"; // RustyTree Norn Genome
const VERSION: u8 = 1;

impl Genome {
    pub fn new(generation: u32, genes: Vec<Gene>) -> Self {
        let mut g = Genome { generation, genes };
        for gene in g.genes.iter_mut() {
            gene.clamped();
        }
        g
    }

    /// Capture a Brain's heritable state: one gene per
    /// dendrite, carrying that dendrite's long-term weight,
    /// susceptibility as mutability, and the brain's current
    /// curiosity/pain chemistry as trait levels.
    pub fn from_brain(brain: &Brain, generation: u32) -> Self {
        let curiosity = brain.chemical(crate::Chemical::Curiosity);
        let pain = brain.chemical(crate::Chemical::Pain);
        let genes = brain
            .dendrites
            .iter()
            .enumerate()
            .map(|(i, d)| Gene::new(i as u16, d.susceptibility, 0.05, curiosity, pain, vec![d.ltw]))
            .collect();
        Genome::new(generation, genes)
    }

    /// Apply this genome to a Brain: dendrite i takes gene
    /// i's first weight as both stw and ltw (clamped), and
    /// the gene's mutability as susceptibility. Extra genes
    /// or dendrites are left untouched -- never guessed.
    pub fn apply_to_brain(&self, brain: &mut Brain) {
        for (d, gene) in brain.dendrites.iter_mut().zip(self.genes.iter()) {
            if let Some(w) = gene.weights.first() {
                let w = clamp_weight(*w);
                d.stw = w;
                d.ltw = w;
            }
            d.susceptibility = clamp01(gene.mutability);
        }
    }

    /// All weights flattened in gene order.
    pub fn flat_weights(&self) -> Vec<f32> {
        self.genes.iter().flat_map(|g| g.weights.iter().copied()).collect()
    }

    /// Crossover: single-point over the flattened weight
    /// sequence (weights before the point from `a`, after
    /// from `b`), gene traits picked per-gene from either
    /// parent by the deterministic RNG. Parents with
    /// different shapes: offspring follows `a`'s gene shape,
    /// missing `b` weights fall back to `a`'s. Generation
    /// is max(parents) + 1.
    pub fn crossover(a: &Genome, b: &Genome, rng: &mut Rng) -> Genome {
        let a_flat = a.flat_weights();
        let b_flat = b.flat_weights();
        let total = a_flat.len();
        let point = if total == 0 { 0 } else { (rng.next_u64() % (total as u64 + 1)) as usize };
        let mut idx = 0usize;
        let genes = a
            .genes
            .iter()
            .enumerate()
            .map(|(gi, ga)| {
                let gb = b.genes.get(gi);
                // Trait donor chosen per gene, deterministically.
                let donor = if gb.is_some() && rng.next_f32() < 0.5 { gb.unwrap() } else { ga };
                let weights = ga
                    .weights
                    .iter()
                    .map(|wa| {
                        let w = if idx < point {
                            *wa
                        } else {
                            b_flat.get(idx).copied().unwrap_or(*wa)
                        };
                        idx += 1;
                        clamp_weight(w)
                    })
                    .collect();
                Gene::new(ga.id, donor.mutability, donor.decay, donor.curiosity, donor.pain, weights)
            })
            .collect();
        Genome::new(a.generation.max(b.generation).saturating_add(1), genes)
    }

    /// Mutate in place. Each gene mutates with probability
    /// mutability * rate (rate clamped 0..=1); a mutating
    /// gene's weights and traits move by a deterministic
    /// jitter scaled by mutability, then everything is
    /// clamped: traits 0..=1, weights -2..=2. Rate 0 is a
    /// no-op. Same seed + same genome = same offspring.
    pub fn mutate(&mut self, rng: &mut Rng, rate: f32) {
        let rate = clamp01(rate);
        if rate == 0.0 {
            return;
        }
        for gene in self.genes.iter_mut() {
            if rng.next_f32() < gene.mutability * rate {
                let scale = 0.25 * gene.mutability.max(0.05);
                for w in gene.weights.iter_mut() {
                    *w = clamp_weight(*w + (rng.next_f32() * 2.0 - 1.0) * scale);
                }
                gene.curiosity = clamp01(gene.curiosity + (rng.next_f32() * 2.0 - 1.0) * scale);
                gene.pain = clamp01(gene.pain + (rng.next_f32() * 2.0 - 1.0) * scale);
                gene.decay = clamp01(gene.decay + (rng.next_f32() * 2.0 - 1.0) * scale * 0.5);
                gene.mutability = clamp01(gene.mutability + (rng.next_f32() * 2.0 - 1.0) * scale * 0.5);
            }
        }
    }

    /// Breed two parents into one offspring: crossover then
    /// mutation, all from one deterministic seed.
    pub fn breed(a: &Genome, b: &Genome, seed: u64, mutation_rate: f32) -> Genome {
        let mut rng = Rng::new(seed);
        let mut child = Genome::crossover(a, b, &mut rng);
        child.mutate(&mut rng, mutation_rate);
        child
    }

    /// Export as hex of our own binary format:
    /// "RTNG" | version u8 | generation u32 LE |
    /// gene_count u16 LE | per gene: id u16 LE,
    /// mutability/decay/curiosity/pain u16 LE quantized
    /// 0..=10000, weight_count u16 LE, weights i16 LE
    /// quantized x1000 clamped -2000..=2000 |
    /// FNV-1a u32 LE checksum of all preceding bytes.
    pub fn export_hex(&self) -> String {
        let mut buf: Vec<u8> = Vec::new();
        buf.extend_from_slice(MAGIC);
        buf.push(VERSION);
        buf.extend_from_slice(&self.generation.to_le_bytes());
        buf.extend_from_slice(&(self.genes.len().min(u16::MAX as usize) as u16).to_le_bytes());
        for gene in self.genes.iter().take(u16::MAX as usize) {
            buf.extend_from_slice(&gene.id.to_le_bytes());
            for t in [gene.mutability, gene.decay, gene.curiosity, gene.pain] {
                let q = (clamp01(t) * 10_000.0).round() as u16;
                buf.extend_from_slice(&q.to_le_bytes());
            }
            buf.extend_from_slice(&(gene.weights.len().min(u16::MAX as usize) as u16).to_le_bytes());
            for w in gene.weights.iter().take(u16::MAX as usize) {
                let q = (clamp_weight(*w) * 1_000.0).round() as i16;
                buf.extend_from_slice(&q.to_le_bytes());
            }
        }
        let sum = fnv1a(&buf);
        buf.extend_from_slice(&sum.to_le_bytes());
        buf.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Import a genome exported by `export_hex`. Strict:
    /// bad hex, magic, version, truncation, trailing bytes,
    /// or checksum mismatch are honest errors, never a
    /// partially-guessed genome.
    pub fn import_hex(hex: &str) -> Result<Genome, GenomeError> {
        let bytes = decode_hex(hex.trim())?;
        if bytes.len() < 4 + 1 + 4 + 2 + 4 {
            return Err(GenomeError::Truncated);
        }
        let (body, sum_bytes) = bytes.split_at(bytes.len() - 4);
        let stored = u32::from_le_bytes(sum_bytes.try_into().map_err(|_| GenomeError::Truncated)?);
        if fnv1a(body) != stored {
            return Err(GenomeError::BadChecksum);
        }
        let mut cur = Cursor { bytes: body, pos: 0 };
        if cur.take(4)? != MAGIC.as_slice() {
            return Err(GenomeError::BadMagic);
        }
        if cur.u8()? != VERSION {
            return Err(GenomeError::BadVersion);
        }
        let generation = cur.u32()?;
        let gene_count = cur.u16()? as usize;
        let mut genes = Vec::with_capacity(gene_count);
        for _ in 0..gene_count {
            let id = cur.u16()?;
            let trait_q = |cur: &mut Cursor| -> Result<f32, GenomeError> {
                Ok((cur.u16()? as f32 / 10_000.0).clamp(0.0, 1.0))
            };
            let mutability = trait_q(&mut cur)?;
            let decay = trait_q(&mut cur)?;
            let curiosity = trait_q(&mut cur)?;
            let pain = trait_q(&mut cur)?;
            let weight_count = cur.u16()? as usize;
            let mut weights = Vec::with_capacity(weight_count);
            for _ in 0..weight_count {
                weights.push((cur.i16()? as f32 / 1_000.0).clamp(WEIGHT_MIN, WEIGHT_MAX));
            }
            genes.push(Gene::new(id, mutability, decay, curiosity, pain, weights));
        }
        if cur.pos != body.len() {
            return Err(GenomeError::TrailingBytes);
        }
        Ok(Genome::new(generation, genes))
    }
}

fn fnv1a(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in bytes {
        h ^= *b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

fn decode_hex(hex: &str) -> Result<Vec<u8>, GenomeError> {
    if hex.len() % 2 != 0 {
        return Err(GenomeError::BadHex);
    }
    let nib = |c: u8| -> Result<u8, GenomeError> {
        match c {
            b'0'..=b'9' => Ok(c - b'0'),
            b'a'..=b'f' => Ok(c - b'a' + 10),
            b'A'..=b'F' => Ok(c - b'A' + 10),
            _ => Err(GenomeError::BadHex),
        }
    };
    let raw = hex.as_bytes();
    let mut out = Vec::with_capacity(hex.len() / 2);
    for pair in raw.chunks_exact(2) {
        out.push((nib(pair[0])? << 4) | nib(pair[1])?);
    }
    Ok(out)
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}
impl Cursor<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], GenomeError> {
        let end = self.pos.checked_add(n).ok_or(GenomeError::Truncated)?;
        let slice = self.bytes.get(self.pos..end).ok_or(GenomeError::Truncated)?;
        self.pos = end;
        Ok(slice)
    }
    fn u8(&mut self) -> Result<u8, GenomeError> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, GenomeError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn i16(&mut self) -> Result<i16, GenomeError> {
        Ok(i16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, GenomeError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parent_a() -> Genome {
        Genome::new(3, vec![
            Gene::new(0, 0.9, 0.1, 0.8, 0.2, vec![0.5, -0.5]),
            Gene::new(1, 0.9, 0.2, 0.7, 0.3, vec![1.0, 0.25]),
        ])
    }
    fn parent_b() -> Genome {
        Genome::new(5, vec![
            Gene::new(0, 0.9, 0.4, 0.1, 0.9, vec![-1.0, 1.5]),
            Gene::new(1, 0.9, 0.5, 0.2, 0.8, vec![-0.25, 2.0]),
        ])
    }

    #[test]
    fn gene_construction_clamps() {
        let g = Gene::new(7, 5.0, -1.0, f32::NAN, 2.0, vec![99.0, -99.0, f32::NAN]);
        assert_eq!(g.mutability, 1.0);
        assert_eq!(g.decay, 0.0);
        assert_eq!(g.curiosity, 0.0);
        assert_eq!(g.pain, 1.0);
        assert_eq!(g.weights, vec![2.0, -2.0, 0.0]);
    }

    #[test]
    fn crossover_weights_come_from_parents() {
        let (a, b) = (parent_a(), parent_b());
        let mut rng = Rng::new(42);
        let child = Genome::crossover(&a, &b, &mut rng);
        assert_eq!(child.generation, 6);
        let (af, bf, cf) = (a.flat_weights(), b.flat_weights(), child.flat_weights());
        assert_eq!(cf.len(), af.len());
        for i in 0..cf.len() {
            assert!(cf[i] == af[i] || cf[i] == bf[i], "weight {i}={} from neither parent", cf[i]);
        }
        // Single point: once it switches to b it never switches back.
        let mut seen_b = false;
        for i in 0..cf.len() {
            if cf[i] == bf[i] && cf[i] != af[i] {
                seen_b = true;
            }
            if seen_b {
                assert_eq!(cf[i], bf[i], "crossover switched back at {i}");
            }
        }
    }

    #[test]
    fn breed_deterministic_same_seed() {
        let (a, b) = (parent_a(), parent_b());
        assert_eq!(Genome::breed(&a, &b, 1234, 0.8), Genome::breed(&a, &b, 1234, 0.8));
        assert_ne!(Genome::breed(&a, &b, 1, 1.0), Genome::breed(&a, &b, 2, 1.0));
    }

    #[test]
    fn mutate_clamps_offspring() {
        let mut g = Genome::new(0, vec![Gene::new(0, 1.0, 1.0, 1.0, 1.0, vec![2.0, -2.0, 1.99])]);
        let mut rng = Rng::new(99);
        for _ in 0..200 {
            g.mutate(&mut rng, 1.0);
            for gene in &g.genes {
                for t in [gene.mutability, gene.decay, gene.curiosity, gene.pain] {
                    assert!((0.0..=1.0).contains(&t), "trait {t} out of clamp");
                }
                for w in &gene.weights {
                    assert!((WEIGHT_MIN..=WEIGHT_MAX).contains(w), "weight {w} out of clamp");
                }
            }
        }
        // Rate 0 is a no-op.
        let before = g.clone();
        g.mutate(&mut rng, 0.0);
        assert_eq!(g, before);
    }

    #[test]
    fn hex_roundtrip() {
        let g = parent_a();
        let hex = g.export_hex();
        assert!(hex.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        let back = Genome::import_hex(&hex).expect("roundtrip");
        assert_eq!(back.generation, g.generation);
        assert_eq!(back.genes.len(), g.genes.len());
        for (x, y) in back.genes.iter().zip(g.genes.iter()) {
            assert_eq!(x.id, y.id);
            assert!((x.mutability - y.mutability).abs() < 0.001);
            assert!((x.curiosity - y.curiosity).abs() < 0.001);
            assert!((x.pain - y.pain).abs() < 0.001);
            for (wx, wy) in x.weights.iter().zip(y.weights.iter()) {
                assert!((wx - wy).abs() < 0.001, "{wx} vs {wy}");
            }
        }
        // Uppercase hex imports too.
        assert!(Genome::import_hex(&hex.to_uppercase()).is_ok());
    }

    #[test]
    fn hex_import_rejects_garbage() {
        assert_eq!(Genome::import_hex("zz"), Err(GenomeError::BadHex));
        assert_eq!(Genome::import_hex("abc"), Err(GenomeError::BadHex));
        assert_eq!(Genome::import_hex("00"), Err(GenomeError::Truncated));
        let hex = parent_a().export_hex();
        // Flip a payload nibble: checksum must catch it.
        let mut bad = hex.clone().into_bytes();
        bad[20] = if bad[20] == b'0' { b'1' } else { b'0' };
        assert_eq!(Genome::import_hex(std::str::from_utf8(&bad).unwrap()), Err(GenomeError::BadChecksum));
        // Truncated export must not import.
        assert!(Genome::import_hex(&hex[..hex.len() - 8]).is_err());
    }

    #[test]
    fn genome_from_and_apply_to_brain() {
        let mut brain = Brain::new(7);
        brain.dendrites[0].ltw = 1.25;
        let genome = Genome::from_brain(&brain, 2);
        assert_eq!(genome.genes.len(), brain.dendrites.len());
        assert_eq!(genome.genes[0].weights, vec![1.25]);

        let mut child_brain = Brain::new(8);
        genome.apply_to_brain(&mut child_brain);
        assert_eq!(child_brain.dendrites[0].stw, 1.25);
        assert_eq!(child_brain.dendrites[0].ltw, 1.25);
        assert_eq!(child_brain.dendrites[0].susceptibility, genome.genes[0].mutability);
    }
}
