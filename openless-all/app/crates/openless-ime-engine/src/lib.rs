//! Shared native IME input backend for Android, HarmonyOS and iOS.
//!
//! This is the Phase 1 foundation crate described in the IME refactor plan
//! (§2 module boundaries, §3 public protocol). It deliberately has zero
//! external dependencies: no Tauri, no network stack and no LLM runtime.
//!
//! Platform adapters (`android-ime-adapter`, `harmony-ime-adapter`,
//! `ios-ime-adapter`) only speak [`protocol`] and never touch lexicons,
//! models or learning stores directly.
#![forbid(unsafe_code)]

pub mod commit;
pub mod context;
pub mod correction;
pub mod eval;
pub mod learning;
pub mod lexicon;
pub mod protocol;
pub mod ranking;
pub mod recall;
pub mod resources;
pub mod segmentation;
pub mod session;
