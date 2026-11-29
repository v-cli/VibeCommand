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

### Agent TUI and terminal compatibility

`vc agent` uses a Rust/crossterm alternate-screen interface. It takes inspiration from pi-tui's visual hierarchy without depending on or porting it. A wide terminal shows a sidebar; a narrow terminal hides it. Below 32 columns or 16 rows, the interface switches to a compact prompt that still accepts input. Rendering leaves the final column free to avoid automatic wrapping and uses `\r\n` in Linux raw mode so new lines start at the left margin. The TUI reflows on resize, supports bracketed paste, and truncates at Unicode grapheme boundaries. Terminals without CSI 2026 synchronized updates ignore that sequence. Emoji widths can still vary by terminal; use a Unicode-capable monospace font. Set `VC_UI_COLOR=0` to disable color.

## Quick Start

```bash
# Open the agent TUI (va = vibeagent = vc agent)
va
vibeagent "explain the build steps"

# Browse the offline v-cli directory (vcli = vibecli = v-cli)
vcli                 # same overview as vcli -h: tools, featured commands, and options
vibecli VibeVersion  # look up a project by name
v-cli sync plan      # find a featured command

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
| `vibe_core::ignore` | Unified `.v-cli-ignore` rule engine |
| `vibe_core::i18n` | Common translation keys |

## Configuration

### Project-level

```
.v-cli/vc/config.toml      # Per-project AI profile & settings
```

### Global

```
~/.config/v-cli/vc.toml     # Global AI profiles, language, onboarding state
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

Once published, run `cargo install vibecommand --version 0.2.0-alpha.6 --locked`; the package installs `vc` / `vibecommand`, the `va` / `vibeagent` agent shortcuts, and the `vcli` / `vibecli` / `v-cli` directory. The directory lists representative commands without installing or invoking the other tools; use each tool's `--help` for its full command list. For a local build from the family checkout:

```bash
# Compile and install (or force update) all VibeCommand entry points
cargo --config ../.cargo/local-cores.toml install --path . --force

# Linux: inspect the actual executable before testing a rebuilt TUI
# A ~/.local/bin/vc wrapper may take precedence over ~/.cargo/bin/vc.
type -a vc
readlink -f "$(command -v vc)"

# Windows helper: stop locked installed processes before reinstalling
powershell -ExecutionPolicy Bypass -File .\scripts\install-local.ps1 -StopRunningProcesses
```

If Bash reports `va: command not found` or `vcli: command not found` after installation, run `cargo install --list` and `command -v vcli`. Cargo's install directory must be on `PATH`. For the default install location, `export PATH="$PATH:$HOME/.cargo/bin"` makes the new commands available without taking precedence over existing launchers. Add that line to `~/.bashrc` to keep it for future Bash sessions, or link just the new commands into a directory already on `PATH`.

On Linux, if `vc` resolves to a shell wrapper, inspect that wrapper's `exec` target too: `readlink -f` only resolves the wrapper itself. `cargo install --force` updates `~/.cargo/bin/vc`, not a separate binary selected by a wrapper or an earlier PATH entry. When testing a local build, invoke `./target/release/vc agent` directly, or update the wrapper's target explicitly.

On Windows, `cargo install` cannot overwrite a running `.exe`. If you see `failed to move ... vibecommand.exe` with `Access is denied (os error 5)`, another `vc` or `vibecommand` process is still running. Close it first, or use the helper script above.

## Dependency resolution

The manifest depends on the registry version `vibe-core = "=0.2.0-alpha.6"`. For development before that version is published, run Cargo from within the family checkout: pass `--config ../.cargo/local-cores.toml` from this project's directory to select the sibling source. That override is not part of the published package.

## Uninstallation

```bash
cargo uninstall vibecommand
```



## Local Development

### Prerequisites

- A current stable Rust toolchain
- The family checkout for development against unpublished `vibe-core` changes

### Setup

```bash
# Clone the unified workspace, then enter this module
git clone <repo-url> _v-cli_
cd _v-cli_/VibeCommand

# Explicitly select the local core for pre-release development.

# Build
cargo --config ../.cargo/local-cores.toml build

# Run tests
cargo --config ../.cargo/local-cores.toml test --locked
```


## License

Licensed under the Apache License, Version 2.0. See [LICENSE](LICENSE).


