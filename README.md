# Gabi's Toolbox

[![CI status](https://github.com/vgabi94/GabiToolbox/actions/workflows/ci.yml/badge.svg)](https://github.com/vgabi94/GabiToolbox/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/vgabi94/GabiToolbox?label=release)](https://github.com/vgabi94/GabiToolbox/releases)
[![License: GPL-3.0-only](https://img.shields.io/badge/license-GPL--3.0--only-blue)](LICENSE)
[![Windows, macOS and Linux](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-555555)](#build--test)

**Gabi's Toolbox** is a portable desktop launcher for installing, updating, and managing my open-source apps, written in Rust with an [egui](https://www.egui.rs) desktop UI (`gabi-toolbox`), a full command-line interface (`gabi-toolbox-cli`), and a built-in stdio [Model Context Protocol (MCP)](https://modelcontextprotocol.io) server (`gabi-toolbox-cli mcp`) for AI agents.

Every interface shares the same local registry, settings, permissions, and verified installer. Install or update an app from the desktop window, your terminal, or an authorized AI agent, and see the same state everywhere.

## Highlights

### App Management & Verified Installs
- **One launcher for every app:** Browse, install, launch, update, and uninstall catalog apps (including optional companion components such as CLI tools) from a single portable folder.
- **Verified packages & atomic updates:** Downloads are checked against GitHub SHA-256 asset digests and extracted into a staging folder before swapping into place, with automatic startup crash recovery. Installed versions are read directly from each app on disk so self-updated apps stay in sync.
- **Data-preserving uninstalls:** App folders belong to their apps, while declared user data (such as `.usrdata` or `settings.json`) is kept by default on update and uninstall unless you explicitly opt into deleting it.
- **Conditional update checks:** Release and catalog checks use HTTP `ETag` / `If-None-Match` conditional requests to skip re-downloading unchanged responses, reject pre-release tags, pin the release version shown before installing, and keep offline startup checks quiet.

### Online App Catalog & Self-Update
- **Live catalog without rebuilds:** Every update check refreshes the app list from the `catalog/` folder of `vgabi94/GabiToolbox`. Push a new JSON manifest and PNG card to publish an app with no launcher rebuild required. The last list is cached for offline use with a built-in fallback for first launch, broken entries are skipped cleanly (`gabi-toolbox-cli check` reports why), and removed apps remain launchable and uninstallable where installed. See [Adding an app](docs/adding-apps.md).
- **Approved self-updates:** The launcher checks for its own releases alongside app updates and shows a button in the title bar and Settings when a newer version is available. Nothing downloads until you choose **Update now** (or run `gabi-toolbox-cli self-update --yes`). Downloads are SHA-256 verified, rolled back automatically on failure, and leave installed apps and `.usrdata` untouched.

### Desktop UI, CLI & MCP Server
- **Desktop GUI:** Borderless responsive card grid with dark and light themes, Settings, CLI & MCP configuration helper, About, offline License, and Third-party notices views.
- **Built-in MCP server:** `gabi-toolbox-cli mcp` exposes 7 permission-gated JSON-RPC tools over stdio (`list_apps`, `app_status`, and `check_updates` enabled by default; `install`, `update`, `open`, and `uninstall` opt-in). Permissions are enforced on every call, `uninstall` requires an app ID and `confirm: true` while always retaining user data, and there is no MCP tool for updating the launcher.

## Workspace Layout

| Crate | Binary / Library | Description |
| --- | --- | --- |
| `crates/gabi-toolbox-core` | `gabi_toolbox_core` | Catalog, GitHub release resolution, portable storage, verified downloads, installer, self-updater, and rollback |
| `crates/gabi-toolbox-api` | `gabi_toolbox_api` | Shared typed requests, validation, operations, progress events, and errors over core |
| `crates/gabi-toolbox-gui` | `gabi-toolbox` | `eframe`/`egui` desktop GUI |
| `crates/gabi-toolbox-cli` | `gabi-toolbox-cli` | CLI and stdio MCP server entry point |
| `crates/gabi-toolbox-mcp` | `gabi_toolbox_mcp` | `rmcp` stdio MCP server adapting shared API operations with per-call policy checks |

## Build & Test

Requires a recent stable Rust toolchain (edition 2024). On Windows, install the MSVC C++ build tools and Windows SDK.

```powershell
# Format, lint, and run the full test suite (release profile only)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --release -- -D warnings
cargo test --workspace --release

# Build optimized release binaries
cargo build --workspace --release

# Shorthand aliases configured in .cargo/config.toml (all use --release):
# cargo b | cargo c | cargo r | cargo t | cargo lint

# Launch the desktop app
.\target\release\gabi-toolbox.exe

# Build a local Windows portable package (output under target/portable) and release ZIP
.\tools\package.ps1

# Regenerate THIRD-PARTY-NOTICES.md after changing dependencies
python tools/notices.py
```

Release binaries are written to:
- `target/release/gabi-toolbox` (`.exe` on Windows)
- `target/release/gabi-toolbox-cli` (`.exe` on Windows)

To publish a launcher release, update the version in `Cargo.toml`, commit, and push a tag `vX.Y.Z` to trigger `.github/workflows/release.yml` (or run `.\tools\package.ps1` locally for Windows). The repository and file pattern are defined in `crates/gabi-toolbox-core/launcher.json`.

## Portable Mode & Directory Layout

Gabi's Toolbox is **portable by default** — keep `gabi-toolbox` and `gabi-toolbox-cli` (`.exe` on Windows) together in a writable directory:

- **Settings & state:** `<exe_dir>/.usrdata/` (`settings.json`, `installed.json`, `mcp.json`) lives beside the executables. Move this directory together with the launcher.
- **Installed apps:** Default to `<exe_dir>/app/<app-folder>/`, or a custom absolute folder selected on first run (or with `gabi-toolbox-cli root`).
- **Legacy migration:** Apps installed directly beside the launcher by an earlier build automatically move into `app/` on the next start once none of them is running.
- **Changing the root:** Changing the apps folder while apps are installed is currently blocked.

## CLI Quick Reference

Run these commands from the folder containing the two executables. Add `--json` to any command for structured JSON output. Exit codes are `0` for success, `1` for operation errors, and `2` for invalid arguments.

```powershell
# Catalog & update checks
.\gabi-toolbox-cli.exe list
.\gabi-toolbox-cli.exe check
.\gabi-toolbox-cli.exe status musicspin-nano --json

# Install, open, update & uninstall
.\gabi-toolbox-cli.exe install musicspin-nano
.\gabi-toolbox-cli.exe install vvo --with-cli
.\gabi-toolbox-cli.exe open musicspin-nano
.\gabi-toolbox-cli.exe update musicspin-nano
.\gabi-toolbox-cli.exe uninstall musicspin-nano --yes

# Launcher self-update
.\gabi-toolbox-cli.exe self-update           # Check only
.\gabi-toolbox-cli.exe self-update --yes     # Download and install

# Apps root folder
.\gabi-toolbox-cli.exe root                  # Print current folder
.\gabi-toolbox-cli.exe root "D:\Apps"        # Select a custom folder
.\gabi-toolbox-cli.exe root --portable       # Reset to default portable app/ folder

# MCP configuration & server
.\gabi-toolbox-cli.exe mcp config show
.\gabi-toolbox-cli.exe mcp config set --enabled true --allow list_apps,app_status,check_updates
.\gabi-toolbox-cli.exe mcp
```

## MCP Configuration for AI Agents

Only `gabi-toolbox-cli` serves MCP. You can copy the ready-to-paste client JSON directly from **CLI & MCP** in the desktop app, or configure any MCP-compatible client with the absolute path to `gabi-toolbox-cli.exe` and the single argument `mcp`:

### Claude Desktop / Cursor (`mcpServers`)

```json
{
  "mcpServers": {
    "gabi-toolbox": {
      "command": "D:\\path\\to\\gabi-toolbox-cli.exe",
      "args": ["mcp"]
    }
  }
}
```

### Claude Code

```bash
claude mcp add gabi-toolbox -- /path/to/gabi-toolbox-cli mcp
```

Both the GUI and CLI edit `.usrdata/mcp.json`. By default `list_apps`, `app_status`, and `check_updates` are allowed; `install`, `update`, `open`, and `uninstall` must be enabled explicitly. `--allow` replaces the previous selection, and permission changes apply immediately on the next tool call. A running MCP server keeps the old launcher binary after a self-update until its client restarts it.

## Development Note

AI coding agents implemented the codebase under human direction. The project author owns the product design, specification, review, and verification.
