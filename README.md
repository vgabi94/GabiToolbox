# Gabi's Toolbox

A portable desktop launcher for MusicSpin, MusicSpinNano and Virtual Volume Organizer. The GUI, CLI and MCP tools use the same local registry and installer.

## Run

Build with Rust 2024 and Cargo. On Windows, install the MSVC C++ build tools and Windows SDK.

```powershell
cargo build --workspace --release
.\target\release\gabi-toolbox.exe
```

Keep both binaries together in a writable directory. Apps go in the `app` folder beside the launcher, or in another folder you pick on first run. Each app has its own subfolder. Apps that an earlier build installed directly beside the launcher move into `app` on the next start, once none of them is running. Settings and installation records live in `.usrdata` beside the executables. Move that directory with the launcher. A custom root stays absolute. Changing the root while apps are installed is currently blocked.

Use the card menu to uninstall. Settings and playlists are kept by default. Only files recorded during installation and still matching their installed hashes are removed. A modified file can prevent a subsequent update. Back up personal files before opting into data removal.

## Updating the launcher

The launcher looks for its own new versions together with app updates. When there is one, a button appears in the title bar and in Settings. Nothing is downloaded until you choose **Update now**. The package is checked against GitHub's SHA-256 digest, the launcher's own files are replaced, and you are asked to restart. Installed apps, settings and other files in the folder are left alone, and a failed update puts the old files back. From a terminal, run `gabi-toolbox-cli self-update` to check and add `--yes` to install. A running MCP server keeps the old version until its client restarts it. There is no MCP tool for updating the launcher.

To publish a version, set it in `Cargo.toml`, run `./tools/package.ps1`, and attach `target/gabi-toolbox-vX.Y.Z-windows-x86_64.zip` to a GitHub release tagged `vX.Y.Z` in `vgabi94/GabiToolbox`. Keep the file name. The repository name and file pattern are in `crates/gabi-toolbox-core/launcher.json`.

## App list

The launcher downloads the app list from the `catalog` folder of `vgabi94/GabiToolbox` whenever it checks for updates. To add or change an app, push its JSON and PNG there. No new launcher version is needed. The last list is kept for offline use, and a built-in copy covers the first start. A broken entry is skipped without affecting the others, and `gabi-toolbox-cli check` says why. An app that leaves the list can still be opened and uninstalled where it is installed. See [Adding an app](docs/adding-apps.md).

## CLI

Run these examples from the folder containing the two executables.

```powershell
.\gabi-toolbox-cli.exe list
.\gabi-toolbox-cli.exe check
.\gabi-toolbox-cli.exe status musicspin-nano --json
.\gabi-toolbox-cli.exe install musicspin-nano
.\gabi-toolbox-cli.exe install vvo --with-cli
.\gabi-toolbox-cli.exe open musicspin-nano
.\gabi-toolbox-cli.exe update musicspin-nano
.\gabi-toolbox-cli.exe uninstall musicspin-nano --yes
```

Use `root` to print the location, `root "D:\Apps"` to select one or `root --portable` to reset it. Use `--json` for machine-readable command results. Exit codes are 0 for success, 1 for operation errors and 2 for invalid arguments.

## MCP

Only the CLI serves MCP. Copy the client JSON from **CLI & MCP** or configure a stdio server with the absolute path to `gabi-toolbox-cli.exe` and the single argument `mcp`.

```powershell
.\gabi-toolbox-cli.exe mcp config show
.\gabi-toolbox-cli.exe mcp config set --enabled true --allow list_apps,app_status,check_updates
.\gabi-toolbox-cli.exe mcp
```

The GUI and CLI edit `.usrdata/mcp.json`. The three tools above are allowed by default. The other tools are `install`, `update`, `open` and `uninstall`. The allow list replaces the previous selection. Each call checks current permissions. Uninstall requires an app ID and `confirm: true`, and always retains user data.

## Development

- [Implementation plan](spec/PLAN.md)
- [Adding an app](docs/adding-apps.md)
- Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`.
- Regenerate the dependency index with `python tools/notices.py` after changing dependencies.
- For a local Windows development build run `./tools/package.ps1`. Its output is under `target/portable`.

This is a development build. Windows x64 is the tested target. Automatic folder migration and recovery after forced termination remain open in the plan. Let installation or removal finish before unplugging a drive.

Copyright © 2026 Gabriel-Eugen Vaduva. Licensed under [GNU GPL version 3](LICENSE). See [third-party notices](THIRD-PARTY-NOTICES.md).

