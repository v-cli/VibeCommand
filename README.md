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

Once published, run `cargo install vibecommand --version 0.2.0-alpha.6 --locked`; the package installs `vc` / `vibecommand`, the `va` / `vibeagent` agent shortcuts, and the `vcli` / `vibecli` / `v-cli` directory. The directory lists representative commands without installing or invoking the other tools; use each tool's `--help` for its full command list. For a standalone build from this repository:

```bash
# Compile and install (or force update) all VibeCommand entry points
cargo install --locked --path . --force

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

### Checking for a newer CLI

`vc update --check` (or `vibecommand update --check`) explicitly queries published GitHub Releases in `v-cli/VibeCommand`. No project, AI configuration, onboarding or token is required. `--json` emits a single Protocol v1 envelope; `--request-id` is preserved. An empty channel is `noEligibleRelease`, not a network error. HTTP errors (including GitHub rate limits), invalid metadata and timeouts exit nonzero. The stable channel ignores prereleases; prerelease builds consider both. Only `v<SemVer>` tags count, and Cargo SemVer precedence, not the date in `VERSION`, determines whether a version is newer.

`VC_UPDATE_MANIFEST_URL` optionally selects a legacy `{ "version": "1.2.3" }` endpoint for discovery only (HTTPS, or HTTP on loopback for tests). No redirects, remote notes or download links are acted on. This is **discovery, not signature verification or installation**. A custom source can never authorize an installation (including with `--yes`). Setting a custom source also disables implicit notices. `VIBE_LANG` can select the language for this config-independent command.

### Installing and switching a managed portable bundle

Linux x86_64 GNU and Windows x64 MSVC candidates contain the seven programs, a small native launcher and the license in a ZIP. Install from a **separately trusted checkout** using Python 3.9+ and a recent trusted `gh` on PATH. Use a trusted shell, a private local filesystem (user-only ACL on Windows) and a new directory under an existing parent. The installer never searches PATH for an existing VC to overwrite, edits a shell profile, or requests elevation. Keep the archive, its `vc-<version>.json` manifest and `provenance.json` together. Get the expected full commit SHA and version independently from the intended tag/run, not the download. Verification uses GitHub Actions/Sigstore provenance for the exact workflow/ref/commit; `gh` may need network access for trust material.

```sh
# Example commands for Bash; use python and <root>\bin\vc.exe in PowerShell.
python3 -I src/commands/managed_install.py install --root "$ROOT" --bundle "$BUNDLE" --version "$VERSION" --commit "$SHA"
"$ROOT/bin/vc" --version
# BUNDLE, NEXT_VERSION and NEXT_SHA now describe the independently selected new tag.
"$ROOT/bin/vc" update --from "$BUNDLE" --to "$NEXT_VERSION" --commit "$NEXT_SHA" --yes
"$ROOT/bin/vc" update --rollback --yes
```

For a **manual Actions rehearsal only**, add `--rehearsal` to each install, upgrade and rollback. Download and unpack the outer `release-candidate` artifact; do not extract the inner ZIPs. `main` produces two synthetic prerelease builds (`.pilot.1` and `.pilot.2` for an alpha), not a published update. A rehearsal receipt or signature cannot be used as a release tag signature. Protect `main`, release tags and workflow changes. No Windows Authenticode signature is implied.

### Upgrading from official GitHub Releases

On a **tag-based managed installation**, run `vc update`. If a newer eligible published release exists, review the version and platform and answer `y` to download and switch all seven entries. Declining is the default. For automation use `vc update --yes --non-interactive --json`; `--json`, CI, pipes and `--non-interactive` never prompt. `vc update --check` **always** stops after discovery, even with `--yes`. If the channel has no newer version, nothing is installed. Cargo, system, manual and rehearsal installations cannot be taken over.

The downloader independently resolves the official release tag to its commit (including annotated tags). It selects only the current target ZIP, version manifest and `provenance.json` from `v-cli/VibeCommand`. It verifies the manifest's tag attestation before downloading the ZIP and verifies its signed size/hash before activation. No release descriptions, returned download URLs, custom mirrors or `target_commitish` are trusted. Failure (including GitHub rate limits, missing assets or a signature mismatch) is nonzero and does not switch the active generation. A rollback still works without fetching a release. Production end-to-end upgrades require two actual published signed versions; manual Actions artifacts are deliberately ineligible.

Only add `<root>/bin` to PATH if you want this installation. Its stable launchers forward arguments to the active generation. Upgrade validates the receipt, checks a private copy of the signed archive, stages and tests every entry, then switches one active-version file. Keep the previous generation for explicit rollback; a failed switch leaves the old activation unchanged. Launchers are not overwritten during upgrades. Close any running tools before uninstalling: remove only this dedicated install root and your PATH entry. No automatic pruning, launcher schema migration or crash/power-loss cleanup is promised. An interrupted first install may leave an incomplete new root; inspect it rather than reusing or forcibly overwriting it. Cargo/system/manual installs are not managed by this installer. Startup notices never download a ZIP or install an update.

### Interactive startup notices

On a human terminal VC, its agent and its catalog aliases read a small **per-user, per-channel** cache. A newer version prompts one line on stderr before the command/TUI; managed release installs suggest `vc update`, other installs suggest the original installer. No prompts to answer. `--help`, `--version`, `capabilities`, explicit `update`, Protocol/JSON, `--non-interactive`, CI and redirected stdio skip this mechanism entirely.

Disable both reminders and background checks persistently with `vc update --reminders off`; use `vc update --reminders on` to restore them. For a single environment set `VCLI_NO_UPDATE_CHECK=1`. Neither affects explicit `vc update --check`. The setting is a marker under the user's OS config directory (`vibecommand/disable-update-notices`), not a project setting.

The first eligible cold/stale launch starts a quiet, short-lived helper and returns without waiting for the network. A fresh result (including no eligible release) lasts 24 hours. Concurrent launches share a lock; failed attempts back off for one hour. Previously verified notices may be shown for up to seven days; missing/corrupt state or an unavailable verifier never fails your command. Cache: `vibecommand/update-notice-v1/{stable,preview}` under the OS user cache directory. A first launch is not guaranteed to show a notice; use the explicit check for an immediate answer.

The helper queries only published official releases, without a token, shell proxies, project arguments or custom feeds. A positive notice requires the same tag/commit, signed manifest and platform asset checks as an upgrade, without requesting the archive. This currently supports the managed Linux/Windows x64 targets. The implicit verifier looks for Python 3.9+ and `gh` in standard installation directories rather than executing programs from shell PATH (Unix `/usr/bin`, `/usr/local/bin`, `/opt/homebrew/bin`; Windows Program Files for GitHub CLI and conventional system/per-user Python 3 installations). Nonstandard tool locations or restricted networks can mean no notice. Explicit discovery and install behavior are unchanged.

## Dependency resolution

The registry requirement remains `vibe-core = "=0.2.0-alpha.6"`. Until that version is published, this checkout patches it to an immutable commit in the official `v-cli/vibe-core` repository; the tracked `Cargo.lock` records that Git source. A first standalone build needs network access to fetch dependencies but does not need sibling repositories. This is a **binary-build bridge**, not crates.io publication. Before publishing the CLI crate, verify the approved core version on crates.io, remove the Git patch, refresh/review the lock (registry source and checksum), and validate the packaged crate in isolation. For joint development only, explicitly pass `--config ../.cargo/local-cores.toml` in a separate working copy; do not commit the resulting path-based lock.

## Uninstallation

```bash
cargo uninstall vibecommand
```



## Local Development

### Prerequisites

- A current stable Rust toolchain
- Git and native build tools (including a C compiler for bundled SQLite)

### Setup

```bash
git clone https://github.com/v-cli/VibeCommand.git
cd VibeCommand
cargo build --locked --release --bins
cargo test --locked
```


## License

Licensed under the Apache License, Version 2.0. See [LICENSE](LICENSE).


