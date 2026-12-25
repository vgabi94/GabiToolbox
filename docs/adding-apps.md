# Adding a catalog entry

Copy an existing JSON and its matching PNG in `catalog/`, edit them and push both to the default branch of `vgabi94/GabiToolbox`. Launchers pick the pair up at their next update check. They need no rebuild or new version. The build also includes the current files as the list for a first start without a connection.

Publish the app's own release before its entry. An entry without a release shows an error at every check.

1. Choose a stable lowercase ID, use it for the basename of both files and set `id` to match. Supply a 592 × 256 PNG containing the card illustration, a short name and a one-line summary.
2. Set `repo` to the GitHub repository name under vgabi94. Choose a unique folder and the executable basename without the Windows suffix. The launcher expects a stable release tagged vX.Y.Z with GitHub SHA-256 asset digests.
3. Map each supported Rust OS–architecture pair to the release's platform token in `targets`. Use the exact release filename in `asset`, replacing the plain version with `{version}` and the token with `{platform}`. Include the leading v separately when needed.
4. Supported layouts are ZIP, tar.gz and a standalone Windows executable. Set `prefix` when the archive has a single wrapper directory. Supply `optional.asset` and `optional.file` for a separate companion executable. Omit unsupported targets.
5. Apps may update themselves, so the launcher reads the installed version from the app. On Windows it reads the version details of the main executable when present. For Linux and macOS (or as a fallback), set `cli` to the command-line program in the package, without a path or suffix; its `--version` must print the version. Without either, the launcher falls back to the version it installed itself.
6. Declare all app-owned user data paths in `data` (e.g. `.usrdata`). Everything else inside the app's folder is replaced on update and removed on uninstall; `data` paths are preserved unless the user explicitly opts into deleting them. Never include a library or media directory.
7. Before pushing, run `cargo test --workspace`, which checks every entry, and build into a temporary location. Check list, status, check, install, update and removal against a test folder. Confirm retained `data` paths survive updates and uninstalls, and that the app appears in MCP list_apps and in both themes. A launcher that has already downloaded a list prefers it over the built-in one, so test with a fresh `.usrdata`.

## Changing or removing an app

- The ID and folder of a published app must not change. Launchers with the app installed refuse a new folder and keep the previous entry.
- Delete both files to remove an app. Where it is installed, it can still be opened and uninstalled, but gets no updates.
- Older launchers skip an entry that has a field they do not know, and keep the last version they understood. Release a new launcher first when the format grows.
- Run `gabi-toolbox-cli check` after pushing. It names skipped entries and the reason. GitHub can serve the old file for a few minutes.

For new archive formats, extend the package handling code in the core crate, add fixture tests and keep UI and agent clients independent of package layout.

