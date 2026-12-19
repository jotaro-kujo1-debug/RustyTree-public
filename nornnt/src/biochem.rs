//! Biochemistry — a small chemical system.
//!
//! In Creatures, chemicals have half-lives and drive behaviour through
//! receptors and emitters. NornNT keeps the shape (chemicals with
//! half-life decay) and drops the receptor/emitter machinery: a subsystem
//! Norn needs a slow-moving internal state (e.g. "stress" that rises on
//! failures and decays), not a full endocrine system.

/// One chemical: id, current level, half-life in ticks.
#[derive(Debug, Clone, PartialEq)]
pub struct Chemical {
    pub id: u8,
    pub level: f32,
    pub half_life_ticks: u32,
}

impl Chemical {
    pub fn new(id: u8, level: f32, half_life_ticks: u32) -> Self {
        Chemical {
            id,
            level,
            half_life_ticks,
        }
    }

    /// One tick of decay: level halves every `half_life_ticks` ticks.
    /// A half-life of 0 means the chemical never decays.
    pub fn tick(&mut self) {
        if self.half_life_ticks == 0 {
            return;
        }
        let factor = 0.5f32.powf(1.0 / self.half_life_ticks as f32);
        self.level *= factor;
    }

    pub fn emit(&mut self, amount: f32) {
        self.level = (self.level + amount).clamp(0.0, 1.0);
    }
}

/// The Norn's chemical set.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Biochemistry {
    pub chemicals: Vec<Chemical>,
}

impl Biochemistry {
    pub fn new(chemicals: Vec<Chemical>) -> Self {
        Biochemistry { chemicals }
    }

    pub fn tick(&mut self) {
        for c in self.chemicals.iter_mut() {
            c.tick();
        }
    }

    pub fn level(&self, id: u8) -> f32 {
        self.chemicals
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.level)
            .unwrap_or(0.0)
    }

    pub fn emit(&mut self, id: u8, amount: f32) {
        if let Some(c) = self.chemicals.iter_mut().find(|c| c.id == id) {
            c.emit(amount);
        }
    }
}
