//! VC-specific safety layer.
//!
//! Re-exports `vibe_core::security` as the canonical risk analysis implementation.

pub mod risk_analyzer {
    //! Risk analysis — delegates to vibe_core::security.

    pub use vibe_core::security::RiskAnalysis;
    pub use vibe_core::security::RiskLevel;

    /// Analyze a command and return risk assessment.
    /// Wrapper around `vibe_core::security::assess_risk`.
    pub fn analyze_risk(command: &str) -> RiskAnalysis {
        vibe_core::security::assess_risk(command)
    }
}
