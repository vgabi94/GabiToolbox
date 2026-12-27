# Repository Instructions for AI Agents

## Release-Only Builds (Required)

Always use the **release** profile for every Cargo command in this repository. **Do not run debug/dev builds** (they create multi-gigabyte `target/debug/` artifacts that are not needed here).

- Always pass `--release` to `cargo build`, `cargo check`, `cargo clippy`, `cargo test`, and `cargo run`, **or** use the release-default aliases configured in `.cargo/config.toml`:
  - `cargo b` (`cargo build --release`)
  - `cargo c` (`cargo check --release`)
  - `cargo r` (`cargo run --release`)
  - `cargo t` (`cargo test --release`)
  - `cargo lint` (`cargo clippy --workspace --all-targets --release -- -D warnings`)
- Never invoke plain `cargo build`, `cargo check`, `cargo clippy`, `cargo test`, or `cargo run` without `--release`.

## Standard Verification Commands

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --release -- -D warnings
cargo test --workspace --release
cargo build --workspace --release
```

- Local Windows portable package & release ZIP: `.\tools\package.ps1`
- After changing dependencies, regenerate notices: `python tools/notices.py`
