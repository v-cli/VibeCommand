# VibeCommand (vc)

AI as a bridge to CLI — translate natural language into shell commands with safety analysis and interactive execution.

## Features

- **Natural language → CLI**: Describe what you want, get a working command
- **Safety analysis**: Automatic risk assessment before execution (Low/Medium/High/Critical)
- **Multi-provider AI**: Anthropic, OpenAI, Gemini, OpenRouter support
- **Profile management**: Multiple AI configurations with easy switching
- **Command explanation**: Understand any command with `vc explain`
- **History**: Searchable execution history with re-run support
- **i18n**: English, Simplified Chinese, Traditional Chinese

## Quick Start

```bash
# First run triggers onboarding wizard
vc ask "list all files larger than 100MB"

# Explain a command
vc explain "find . -name '*.rs' -exec wc -l {} +"

# View history
vc history
vc history search "docker"

# Configuration
vc config --show
vc config --ai-setup
```

## Architecture

VibeCommand is part of the **Vibe Ecosystem** and shares core infrastructure with other tools via [`vibe-core`](https://github.com/v-cli/vibe-core):

| Shared Module | Purpose |
|---|---|
| `vibe_core::ui` | Unified terminal UI (CliUi, Tone, spinner, panels) |
| `vibe_core::security` | Risk analysis (RiskLevel, assess_risk) |
| `vibe_core::config::provider` | AI provider defaults (ApiFormat, PROVIDERS) |
| `vibe_core::ignore` | `.vibeignore` rule engine |
| `vibe_core::i18n` | Common translation keys |

## Configuration

### Project-level

```
.vibe/vc/config.toml      # Per-project AI profile & settings
```

### Global

```
~/.config/vibe/vc.toml     # Global AI profiles, language, onboarding state
```

### Environment Variables

| Variable | Purpose |
|---|---|
| `VC_AI_PROFILE` | Override active AI profile |
| `VC_AI_PROVIDER` | Override AI provider |
| `VC_AI_MODEL` | Override AI model |
| `VC_AI_API_KEY` | Override API key |
| `VC_UI_EMOJI` | Enable/disable emoji (1/0) |
| `VC_UI_COLOR` | Enable/disable color (1/0) |

## Installation & Updating

To install or update `vc` locally, you can use Cargo. Because the `vibe-core` dependency might only be available locally during early development, the `Cargo.toml` is configured to use the local path by default.

```bash
# Compile and install (or force update) the `vc` and `vibecommand` commands globally
cargo install --path . --force

# Windows helper: stop locked installed processes before reinstalling
powershell -ExecutionPolicy Bypass -File .\scripts\install-local.ps1 -StopRunningProcesses
```

On Windows, `cargo install` cannot overwrite a running `.exe`. If you see `failed to move ... vibecommand.exe` with `Access is denied (os error 5)`, another `vc` or `vibecommand` process is still running. Close it first, or use the helper script above.

## Local vs. Remote `vibe-core` Configuration

Rust's `cargo install` command ignores local patch files like `.cargo/config.toml` by design. Furthermore, `Cargo.toml` does not allow specifying both a `git` and `path` source simultaneously.

The dependency is therefore managed directly in `Cargo.toml`:

**Option 1: local path (current default for local development)**
While `vibe-core` is developed as a sibling repository, `Cargo.toml` points to the relative path:
```toml
[dependencies]
vibe-core = { path = "../vibe-core" }
```
This keeps local builds and installs working. On Windows, make sure any running `vc.exe` or `vibecommand.exe` process is closed before reinstalling.

**Option 2: remote GitHub tag (for published releases or remote builds)**
After `vibe-core` is pushed and tagged, update `Cargo.toml` to use the remote Git tag:
```toml
[dependencies]
vibe-core = { git = "https://github.com/v-cli/vibe-core", tag = "v0.1.0" }
```

## Uninstallation

```bash
cargo uninstall vc
```



## Local Development

### Prerequisites

- Rust 1.75+
- Clone `vibe-core` adjacent to this repo

### Setup

```bash
# Clone the unified workspace, then enter this module
git clone <repo-url> _v-cli_
cd _v-cli_/VibeCommand

# vibe-core is resolved from the sibling path declared in Cargo.toml:
# vibe-core = { path = "../vibe-core" }

# Build
cargo build

# Run tests
cargo test
```

> **Note**: `.cargo/config.toml` is in `.gitignore` and must never be committed. It enables local development against a checkout of `vibe-core` without changing `Cargo.toml`.

## License

Licensed under the Apache License, Version 2.0. See [LICENSE](LICENSE).


