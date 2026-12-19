//! Simplified SVRule interpreter.
//!
//! In Creatures, an SVRule (State-Variable Rule) is a sequence of 16
//! entries, each 3 bytes: opcode token, operand token, value/chemical/
//! variable token (GEN File Format doc, lisdude.com; creatures.wiki
//! "Brain" page). Each lobe gene carries SVRule programs that compute a
//! neuron's activation from its inputs.
//!
//! NornNT keeps the same 3-byte entry shape and the 16-entry cap, but with
//! a small opcode set that operates on a single u8 activation value
//! (0-255). This is a deliberate simplification: the full Creatures SVRule
//! language references chemicals and state variables that a subsystem Norn
//! does not have. The simplified rule still gives each lobe a heritable,
//! mutable per-cell program — which is the property that matters.

/// One SVRule program: up to 16 entries of 3 bytes each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SvRule {
    pub entries: Vec<[u8; 3]>,
}

/// Opcodes (first byte of each 3-byte entry). The second byte is an operand
/// (currently unused, reserved for future chemical/variable references);
/// the third byte is the value.
pub mod op {
    pub const NOP: u8 = 0;
    /// input += value (saturating).
    pub const ADD: u8 = 1;
    /// input -= value (saturating).
    pub const SUB: u8 = 2;
    /// input = input * value / 100.
    pub const MUL_PCT: u8 = 3;
    /// if input < value { input = 0 }.
    pub const THRESHOLD: u8 = 4;
    /// input = input * (100 - value) / 100 (decay).
    pub const DECAY: u8 = 5;
    /// input = min(input, value).
    pub const CLAMP_MAX: u8 = 6;
    /// if input == 0 { input = value }.
    pub const SET_IF_ZERO: u8 = 7;
}

impl SvRule {
    /// The default update program used by every lobe gene: mild decay,
    /// then a threshold so weak activations die out.
    pub fn default_update() -> Self {
        SvRule {
            entries: vec![[op::DECAY, 0, 10], [op::THRESHOLD, 0, 8], [op::NOP, 0, 0]],
        }
    }

    /// The default init program: a cell starts at a low resting level.
    pub fn default_init() -> Self {
        SvRule {
            entries: vec![[op::SET_IF_ZERO, 0, 16], [op::NOP, 0, 0]],
        }
    }

    /// Serialize as raw 3-byte entries (no length prefix — the genome
    /// stores the length).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.entries.len() * 3);
        for e in &self.entries {
            out.extend_from_slice(e);
        }
        out
    }

    /// Parse raw bytes back into entries. Rejects a length that is not a
    /// multiple of 3 or more than 16 entries.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() % 3 != 0 || bytes.len() > 16 * 3 {
            return None;
        }
        let mut entries = Vec::with_capacity(bytes.len() / 3);
        for chunk in bytes.chunks_exact(3) {
            entries.push([chunk[0], chunk[1], chunk[2]]);
        }
        Some(SvRule { entries })
    }

    /// Evaluate the program against an input activation (0-255).
    pub fn eval(&self, input: u8) -> u8 {
        let mut v: u16 = input as u16;
        for entry in &self.entries {
            let opcode = entry[0];
            let val = entry[2] as u16;
            v = match opcode {
                op::ADD => v.saturating_add(val),
                op::SUB => v.saturating_sub(val),
                op::MUL_PCT => v * val / 100,
                op::THRESHOLD => {
                    if v < val {
                        0
                    } else {
                        v
                    }
                }
                op::DECAY => v * (100u16.saturating_sub(val)) / 100,
                op::CLAMP_MAX => v.min(val),
                op::SET_IF_ZERO => {
                    if v == 0 {
                        val
                    } else {
                        v
                    }
                }
                _ => v, // NOP and unknown opcodes are no-ops.
            };
            if v > 255 {
                v = 255;
            }
        }
        v as u8
    }
}
