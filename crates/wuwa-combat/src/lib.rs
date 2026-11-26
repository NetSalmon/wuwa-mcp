//! Lightweight, vision-assisted auto-combat engine for `wuwa-mcp`.
//!
//! Operates purely through the [`wuwa_io::FrameSource`] and [`wuwa_io::InputSink`]
//! abstractions so it works identically on local Windows, local Linux, and
//! dual-machine hard-link / soft-link setups.

pub mod engine;
pub mod profile;

pub use engine::{CombatEngine, CombatStats, CombatTickResult};
pub use profile::CombatProfile;
