# Gabi's Toolbox implementation plan for AI agents

Build a portable Rust launcher for published apps. Treat the adjacent GabiToolbox.figcraft as the visual reference. Frame numbers refer to that file. Work through the phases in order, mark a box only after its checks pass, and record commands and outstanding failures in the handoff. Use temporary folders and local release fixtures for automated tests. Never test uninstall against a user's installed apps.

## 1. Lock down the visual identity

- [x] Use the blue folder in the 40, 80 and 160 px mock components. The face fades from #83D2FF to #3B86F2, with a navy wrench pointing upper left, a violet music note, a document and a mint USB drive.
- [x] Display **Gabi's Toolbox** in the window title, OS metadata, About and CLI help. Omit the Portable badge. Preserve the portable behavior, crate names, executable names and CLI commands. Keep the design filename GabiToolbox.figcraft. For design work, edit live in the user's open GabiToolbox tab through `figcraft-cli mcp`, so they can watch and undo. Check the tab name first and never open, reopen or close FigCraft windows or tabs. If FigCraft refuses to save into spec/, ask the user to press Ctrl+S. Use headless FigCraft only when the file is not open, and never save the design under a temporary name, because FigCraft stores that name in the file.
- [x] Export the vector master and embed the blue app icon in the GUI. Include Windows icon sizes 16, 32, 48, 64, 128 and 256 px.
- [ ] Check icon readability in the OS at small sizes.
- [x] Bundle IBM Plex Sans Regular, Medium, SemiBold and Bold with the SIL OFL notice from ../MusicSpinNano/assets/fonts/. Register them with egui and preserve glyph fallbacks. Use 15 px semibold button labels, about 14 px of horizontal padding and content-sized buttons.
- [ ] Verify font fallback on a separate machine without IBM Plex Sans installed.

## 2. Establish the workspace and executable boundary

- [x] Use a Rust 2024 workspace with resolver 3, Cargo.lock, shared dependencies, eframe/egui 0.38, rfd 0.18, clap, serde, serde_json, Tokio and rmcp. Enable accesskit, clipboard, glow, wayland and x11 with default eframe features off.
- [ ] Include Cargo.lock in the initial commit. Consider schemars and tracing if the MCP schemas or logging grow.
- [x] Create these crates under crates/. Keep dependencies directed toward the core.

| Crate | Responsibility |
| --- | --- |
| gabi-toolbox-core | Catalog, release resolution, paths, storage, downloads, installation and recovery |
| gabi-toolbox-api | Shared typed requests, validation, operations, progress events and errors over core |
| gabi-toolbox-gui | eframe app using the API, binary named gabi-toolbox |
| gabi-toolbox-cli | clap commands over the API, binary named gabi-toolbox-cli, starts MCP |
| gabi-toolbox-mcp | Library adapting API operations to rmcp tools over stdio |

- [x] Set explicit Cargo binary names. Only the GUI uses the Windows GUI subsystem. The CLI must run without a display and without the GUI executable present. Keep the MCP server dependency out of the GUI. No third server executable.
- [x] Build both binaries in target/release with cargo build --workspace --release. Confirm gabi-toolbox.exe and gabi-toolbox-cli.exe on Windows and check that the CLI has no eframe dependency.
- [x] Build the Windows x64 development package in target/portable with both executables, README, GPL text, dependency license index and IBM Plex Sans notice. Verify the packaged CLI lists all three apps.
- [ ] Check non-Windows executable names and platform-specific packaging.

## 3. Define portable state and the catalog

- [x] Resolve the launcher directory from current_exe(), independent of the shell working directory. Default to its `app` subfolder as the single apps root. Frame 02 offers this default or one folder chosen by the user. Store the default as a relative choice so moving the portable folder works. Show the resolved root in the footer. Report unwritable locations and offer the picker.
- [x] Use versioned .usrdata/settings.json, installed.json and mcp.json next to the executable, atomic state replacement and cross-process locks. Test that malformed configuration survives failed edits.
- [ ] Verify storage errors on a read-only launcher volume and provide a recovery UI.
- [x] Give each app its own subfolder under one shared root. Show the read-only installation path in frame 03. Block changing folders while apps are installed.
- [ ] Support confirmed migration of installed apps when changing the root. Check space, conflicts and running processes first. Verify copies before committing the new root, recover from interruption and preserve unrelated files.
- [x] Build a bundled catalog from one manifest per app plus artwork, discovered at build time. Start with MusicSpin, MusicSpinNano and Virtual Volume Organizer (VVO). Verify each upstream repository, release naming and archive layout against real release metadata before encoding rules. Mock versions, sizes and paths are examples.
- [x] Define stable ID, display name, summary, icon, upstream repository, folder slug, platform and architecture selectors, archive format, extraction prefix, executable paths, optional components, checksum source and data paths. Validate unique IDs and folders, safe relative paths and unambiguous asset matching. Support reusable package strategies for differing layouts. Keep app-specific branches out of GUI, CLI and MCP.
- [x] Document the manifest and artwork recipe in docs/adding-apps.md.
- [x] Move apps and kept settings from the earlier default, directly beside the launcher, into `app` at startup. Move all or none, keep using the old place while one is in use, and leave unrelated folders alone. Tested on a copy of a real installation.
- [x] Download the app list from `catalog/` in `vgabi94/GabiToolbox` with every full update check, so apps can be added without a launcher release. Compare Git blob hashes and fetch only changed files, validate each entry, keep the last good version of a broken one, store the list by swapping one folder and fall back to the built-in list. Only repositories under vgabi94 can be named. Keep installed apps manageable after they leave the list, and never let an entry move an installed app's folder.
- [x] Show a changed list in an open window, including changes made by the CLI.
- [ ] Repeat the list download against the real repository once it is public.
- [x] Handle apps that update themselves. Read the installed version from the app and swap whole app folders atomically on update and uninstall while preserving declared `data` paths.
- [x] Prove extensibility with a fourth manifest and icon. Verify it appears in the grid, CLI and MCP and passes install and removal tests.

## 4. Implement one lifecycle for all interfaces

- [x] Resolve supported stable GitHub releases, cache metadata and verify asset sizes and SHA-256 digests. Install the three published Windows x64 apps in an isolated folder, including VVO’s optional CLI.
- [ ] Check offline launch and unsupported platforms. Exercise all shared operations, including cancellation, through the application API.
- [x] Use a cross-process operation lock, stage packages beside their target, require a GitHub SHA-256 digest and reject unsafe archive layouts. Swap whole app folders atomically while preserving declared user `data` paths, and read installed versions from the app binaries on disk.
- [ ] Test missing digests, canceled transfers, missing executables, malicious archive paths and concurrent operations across processes.
- [x] Test whole-folder install/update/uninstall, data retention, purge consent, malformed packages, refusal to overwrite unmanaged folders and self-updated app detection.
- [x] Add durable transaction recovery (`txn.json`) after an interrupted folder swap, ETag conditional caching for GitHub checks, prerelease rejection, approved-version pinning, and quiet offline startup checks.
- [x] Confirm uninstall and preserve data by default. Require --yes on the CLI, explicit confirmation through MCP and separate consent to purge declared data. Verify MusicSpinNano keeps .usrdata through removal and reinstall.

### Launcher self-update

- [x] Check the launcher's own GitHub release with the app updates, on startup when that setting is on and on request. Stay quiet while no release is published (404).
- [x] Never download or install without approval: **Update now** in the GUI (frames 17–21 and Settings, frame 08) or `self-update --yes` in the CLI. Report the version through MCP, but offer no MCP tool that installs it.
- [x] Verify the SHA-256 digest, stage beside the state folder, refuse packages that touch `.usrdata` or an app folder, replace the desktop executable last and roll back on failure. Keep replaced executables until the next start, because Windows cannot delete a running program.
- [x] Test with two real builds (0.1.0-dev to 0.2.0) and a local release server: missing release, wrong digest, cut connection, update during a running GUI and MCP server, restart, cleanup, and untouched app data and settings. The `capture` feature reads releases from `TOOLBOX_HOST`; normal builds ignore it.
- [x] Create the release ZIP in `tools/package.ps1`.
- [ ] Publish `vgabi94/GabiToolbox` and repeat the update with a real GitHub release. Until then the check finds nothing.
- [ ] Recover when the process is killed between two file renames. Package and test Linux and macOS.

## 5. Deliver the CLI and agent integration

- [x] Expose the shared operations through gabi-toolbox-cli with --help, stable exit codes and --json output. Send diagnostics to stderr. Require explicit confirmation for unattended removal. Document commands and machine-readable errors.
- [x] Support gabi-toolbox-cli mcp as the stdio entry point, plus mcp config show and mcp config set. Both the GUI settings editor and CLI must read and write the same .usrdata/mcp.json via the shared API. Proposed initial schema follows.

```json
{
  "schemaVersion": 1,
  "enabled": true,
  "allowedTools": ["list_apps", "app_status", "check_updates"]
}
```

- [x] Let users enable install, update, open and uninstall tools explicitly. Validate IDs against the catalog and enforce permissions on every call. Reject arbitrary commands, URLs and target paths. Apply permission changes to running sessions before the next call. Keep stdout exclusively for protocol traffic during MCP sessions.
- [x] Provide copyable CLI commands and client JSON with the absolute CLI path and ["mcp"] arguments. Bind the enable switch and seven tools to .usrdata/mcp.json. Test stdio initialization, discovery, denied calls, policy reload, and an authorized MusicSpinNano install and uninstall in isolation.
- [ ] Exercise GUI Save and Cancel against a live MCP session.

## 6. Build and verify the desktop UI

- [x] Implement frames 01 and 09 as a responsive card grid with dark and light themes. Use the same card component for every catalog entry. Preserve the app artwork, status, versions, context menu and primary actions. Wrap at narrow widths. Omit the old app-details frame 05.
- [x] Implement frames 02–04, 06–08, 10 and 11. Run package operations off the UI thread, show progress and retry, keep uninstall in the card menu, and include shared location, theme, update and MCP controls.
- [x] Resize the borderless window from every edge and corner, keep the title bar draggable, and cap and center the grid when maximized (frame 15). Draw banner artwork at 296:128 at every card width, never stretched. Keep the scrollbar in its own strip beside the content (frame 16).
- [x] On Windows, turn off winit's undecorated shadow after creating the window. It moves the client area 1 px below the window, so Windows rescales every frame and blurs the text. Rounded corners supply the shadow instead.
- [x] Use semibold sizes 30 (page), 22 (dialog), 19 (card), 17 (title bar and sections), 15 (buttons) and 14 (status and path), with regular text at 14 and 15.
- [x] Bring the dialog controls up to the mock: visible unchecked checkboxes, the switch, the folder choice cards and the CLI & MCP layout.
- [x] Show About and CLI & MCP in the footer as filled buttons, in the app and the mock.
- [ ] Exercise cancellation and CLI-to-GUI refresh while a window is open. Move remaining periodic metadata reads off the UI thread.
- [x] Use 20 px vector icons, rounded strokes, 15 px semibold button labels, compact padding, accessible names and tooltips. Inspect the grid, settings, uninstall, About and MCP dialogs at 125% scale.
- [ ] Verify keyboard navigation, focus, contrast and scaling at 100%, 150% and 200%.
- [x] Add Settings → More projects → View repositories and the About GitHub link, both targeting https://github.com/vgabi94?tab=repositories.
- [ ] Test the URL and opener failure with a mock browser and verify the copy fallback.
- [x] Follow the three-view About pattern in ../MusicSpinNano/crates/musicspin-app/ui/about.slint using egui. Frame 12 shows the blue icon, Gabi's Toolbox, the actual Cargo version, a short description, Copyright © 2026 Gabriel-Eugen Vaduva, GNU General Public License v3.0 and actions for GitHub, License and Third-party notices. The mock version is illustrative. Support copying the version.
- [x] Show the full offline GPL v3 text in frame 13 and the Cargo dependency license index and IBM Plex Sans notice in frame 14. Use GPL-3.0-only in the workspace.
- [ ] Bundle and expose each dependency’s full notice and copyright text. Validate the list against the exact release target.
- [ ] Test Back from License and Third-party notices, Close and Escape, restoring keyboard focus to the calling control, and opening both documents offline.

## 7. Release gate

- [x] Run cargo fmt --all -- --check, cargo clippy --workspace --all-targets -- -D warnings, cargo test --workspace and cargo build --workspace --release.
- [x] Run the binaries in a folder with spaces and a different working directory. Exercise both root choices, moving the portable folder, CLI and MCP configuration, real release downloads and data-preserving uninstall.
- [x] Verify the desktop reads external settings changes and a newly opened MCP editor reflects updated permissions. Test update rollback using a missing staged file.
- [x] Check automated GUI rendering of both themes and dialogs at 100%, 150% and 200% in an offline test harness.
- [ ] Check automatic refresh while an app is installed externally.
- [x] Compare desktop captures of the dark and light grids, first run, Settings, CLI & MCP, About, install and uninstall with the mock. Keep captures under spec/verification/.
- [ ] Review remaining screens and verify all license texts before publishing a release.

## Verification handoff · Windows x64 · 2026-12-24

The first development build is in `target/portable`. Run `tools/package.ps1` to rebuild from Cargo.lock. 

- Passed `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `cargo build --locked --workspace --release`.
- Verified CLI install and uninstall of MusicSpin 1.2.0, MusicSpinNano 1.1.0 and VVO 2.1.1 with the optional CLI in a disposable directory. An authorized MCP session reinstalled and removed Nano without losing the test data. No downloaded app executables were run.
- Verified self-updated apps on Windows and whole-folder swaps (preserving declared `data`, removing obsolete files added by self-updates, and recovering interrupted transactions via `txn.json`). The Linux and macOS route, asking the CLI, was tested on Windows only.
- Added CleanSync 0.1.0 with only a JSON and a PNG. Verified CLI and MCP install and uninstall in a disposable directory with .usrdata kept, explicit data removal, and the card in both themes on Windows.
- Rendered the actual desktop app and compared it with the mock. The command text and dialog clipping found in early captures are fixed. Captures and logs are local under `spec/verification/`.
- Remaining work is tracked above.
