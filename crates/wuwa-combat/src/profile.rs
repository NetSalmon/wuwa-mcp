use serde::{Deserialize, Serialize};

/// Configurable rotation and timing profile for auto-combat.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CombatProfile {
    pub name: String,
    pub skill_key: String,
    pub liberation_key: String,
    pub echo_key: String,
    pub dodge_key: String,
    pub swap_slots: Vec<char>,
    pub attack_interval_ms: u64,
    pub heavy_every_n_attacks: u32,
    pub heavy_hold_ms: u64,
    pub skill_interval_ms: u64,
    pub liberation_interval_ms: u64,
    pub echo_interval_ms: u64,
    pub dodge_interval_ms: u64,
    pub swap_interval_ms: u64,
    pub lock_on_on_start: bool,
    pub stop_when_out_of_combat: bool,
    pub out_of_combat_grace_ms: u64,
}

impl Default for CombatProfile {
    fn default() -> Self {
        Self::balanced()
    }
}

impl CombatProfile {
    pub fn balanced() -> Self {
        Self {
            name: "balanced".into(),
            skill_key: "e".into(),
            liberation_key: "r".into(),
            echo_key: "q".into(),
            dodge_key: "lshift".into(),
            swap_slots: vec!['1', '2', '3'],
            attack_interval_ms: 170,
            heavy_every_n_attacks: 5,
            heavy_hold_ms: 520,
            skill_interval_ms: 1200,
            liberation_interval_ms: 2400,
            echo_interval_ms: 3000,
            dodge_interval_ms: 3600,
            swap_interval_ms: 4800,
            lock_on_on_start: true,
            stop_when_out_of_combat: false,
            out_of_combat_grace_ms: 6000,
        }
    }

    pub fn quick_swap() -> Self {
        Self {
            name: "quick_swap".into(),
            swap_interval_ms: 2200,
            skill_interval_ms: 900,
            liberation_interval_ms: 1800,
            echo_interval_ms: 2200,
            heavy_every_n_attacks: 4,
            ..Self::balanced()
        }
    }

    pub fn hypercarry() -> Self {
        Self {
            name: "hypercarry".into(),
            swap_interval_ms: 9000,
            attack_interval_ms: 150,
            heavy_every_n_attacks: 4,
            ..Self::balanced()
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "balanced" | "default" => Some(Self::balanced()),
            "quick_swap" | "quickswap" => Some(Self::quick_swap()),
            "hypercarry" | "main_dps" => Some(Self::hypercarry()),
            _ => None,
        }
    }
}
