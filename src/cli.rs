use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(author, version, propagate_version = true, about, long_about = None, before_help = " ")]
pub struct Cli {
    /// Emit a Protocol v1 JSON result.
    #[arg(long, global = true)]
    pub json: bool,

    /// Disable prompts for GUI and automation callers.
    #[arg(long, global = true)]
    pub non_interactive: bool,

    /// Disable ANSI decoration.
    #[arg(long, global = true)]
    pub no_color: bool,

    /// Correlation identifier supplied by the caller.
    #[arg(long, global = true)]
    pub request_id: Option<String>,

    #[command(subcommand)]
    pub command: Option<Commands>,

    /// The natural language description of the command you want to run
    pub ask: Vec<String>,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Describe the Protocol v1 command surface.
    Capabilities,

    /// Diagnose shortcut and shell integration issues
    Doctor {
        #[command(subcommand)]
        action: Option<DoctorCommands>,
    },
    /// Explain what a command does
    Explain { command: Vec<String> },
    /// Manage command history
    History {
        #[arg(short, long, default_value_t = 50)]
        limit: usize,
        #[command(subcommand)]
        action: Option<HistoryCommands>,
    },
    /// View or modify configuration
    Config {
        #[arg(long)]
        show: bool,
        #[arg(short = 'l', long = "list")]
        list_profiles: bool,
        #[arg(long = "ai")]
        configure_ai: bool,
        #[arg(long = "ai-profile")]
        ai_profile: Option<String>,
        #[arg(long = "ai-use")]
        ai_use: Option<String>,
        #[arg(long = "ai-new")]
        ai_new: bool,
        #[arg(long = "ai-provider")]
        ai_provider: Option<String>,
        #[arg(long = "ai-model")]
        ai_model: Option<String>,
        #[arg(long = "ai-key")]
        ai_key: Option<String>,
        #[arg(long = "ai-base-url")]
        ai_base_url: Option<String>,
        #[arg(long)]
        language: Option<String>,
    },
    /// View or switch the interface language
    Lang {
        /// Language code to switch to (e.g. "en", "zh-CN")
        language: Option<String>,
        /// List supported languages
        #[arg(short = 'l', long = "list")]
        list_languages: bool,
    },
    /// Launch interactive agent TUI (also available as va or vibeagent)
    Agent {
        /// Initial task for the agent
        task: Vec<String>,
    },
    /// Rerun onboarding
    Setup,
    /// Initialize VibeCommand (alias for setup)
    Init,
    /// Check VibeCommand releases (read-only; installation is not yet enabled)
    Update {
        /// Explicitly query available versions without installing anything
        #[arg(long)]
        check: bool,
    },
}

#[derive(Subcommand)]
pub enum HistoryCommands {
    /// Search history by keyword
    Search { query: Vec<String> },
    /// Re-run a history item
    Run { id: i64 },
    /// Clear all saved history
    Clear,
}

#[derive(Subcommand)]
pub enum DoctorCommands {
    /// Restore the last shell profile backup created by VibeCommand
    Rollback,
}
