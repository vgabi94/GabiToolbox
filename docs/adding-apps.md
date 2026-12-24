# Adding a catalog entry

Copy an existing JSON and its matching PNG in `catalog/`. The core build script discovers the pair automatically on the next build. No GUI, CLI or MCP switch statement needs another branch.

1. Choose a stable lowercase ID, use it for the basename of both files and set `id` to match. Supply a 592 × 256 PNG containing the card illustration, a short name and a one-line summary.
2. Set `repo` to the GitHub repository name under vgabi94. Choose a unique folder and the executable basename without the Windows suffix. The launcher expects a stable release tagged vX.Y.Z with GitHub SHA-256 asset digests.
3. Map each supported Rust OS–architecture pair to the release's platform token in `targets`. Use the exact release filename in `asset`, replacing the plain version with `{version}` and the token with `{platform}`. Include the leading v separately when needed.
4. Supported layouts are ZIP, tar.gz and a standalone Windows executable. Set `prefix` when the archive has a single wrapper directory. Supply `optional.asset` and `optional.file` for a separate companion executable. Omit unsupported targets.
5. Declare only app-owned settings paths in `data`. These can be deleted if the user explicitly opts in. Never include a library or media directory.
6. Build in a temporary location. Check list, status, check, install, update and removal against a test folder. Confirm unrelated files and retained settings survive. Run the tests and verify the app appears in MCP list_apps and in both themes.

For new archive formats, extend the package handling code in the core crate, add fixture tests and keep UI and agent clients independent of package layout.

