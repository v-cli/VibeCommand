//! VC-specific UI layer.
//!
//! Re-exports `vibe_core::ui` as the canonical UI implementation.
//! Provides vc-specific type aliases and convenience wrappers to maintain
//! backward-compatible call signatures across the vc codebase.

pub mod agent_tui;

// Re-export core types so existing `use crate::ui::{CliUi, Tone}` still works.
pub use vibe_core::ui::CliUi;
pub use vibe_core::ui::Tone;
