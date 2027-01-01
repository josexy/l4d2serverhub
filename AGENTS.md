# AGENTS.md

Guidance for coding agents working in this repository.

## Workspace

Build and package the GPUI desktop app from the root Cargo workspace. See the [README](README.md#development) for commands. Preserve release tags and keep recovery installers outside the repository and its build directories.

- `crates/hub-core` owns validated models, SQLite, backup compatibility, settings, credentials, logging, A2S and HTTP. Keep it independent of UI frameworks.
- `crates/desktop` owns the GPUI Kit views, shared session, Tokio runtime and platform integration. Use the locked Kit API and embedded `assets/icons`. Bind subscriptions and cancellable operations to their owners.
- Use `cargo run --locked -p desktop -- --sandbox` for isolated desktop work. The normal launch uses the user's database and credentials. The optional `driver` feature forces isolation. Keep tests on temporary stores, loopback services and injected credentials and launchers.
- Keep the database name, application ID and JSON v1 schema stable. Verify existing data and its recovery copy before writing. Never run two instances against the same writable database.
- Run `cargo fmt --all -- --check`, `cargo test --workspace --locked`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo build --release --locked -p desktop` from the root. On Windows, `python scripts/verify/verify-clean.py` rebuilds the native workspace in a temporary directory. Use `python -X utf8 scripts/verify/verify-windows.py --exe target/release/l4d2-server-hub.exe` to exercise the sandbox on an interactive desktop.
- [Tests](.github/workflows/test.yml) run on Windows and Linux with read-only access, the root `rust-toolchain.toml` and the locked workspace. On Windows also run the Clippy and test commands with `--all-features`.
- [Releases](.github/workflows/release.yml) require a tag matching `v` plus `workspace.package.version`. A tag push or manual release run can publish. Use local scripts for verification.
- Build with `pwsh -File scripts/package/windows.ps1` (MSI and portable ZIP), `bash scripts/package/macos.sh` (universal DMG and ZIP), or the Linux tools, `linux.py` and `linux/verify.sh` in `scripts/package/` (AppImage, DEB and RPM). Each host writes its own `SHA256SUMS-*.txt` in `target/packages/`. Keep the MSI UpgradeCode and executable component GUID stable. Track package inspection, installation, upgrade and rollback separately.

## Implementation and tests

- Keep changes focused, follow existing module boundaries and preserve unrelated work. Leave generated build outputs out of commits.
- Use GPUI Kit controls and semantic theme colors. Reuse components from [`crate::ui`](crates/desktop/src/ui.rs) where possible. Keep tables, toolbars and dialogs usable in narrow windows. Keep row actions independent of row selection.
- Treat server addresses, proxy settings, upstream responses, imports and persisted records as untrusted. Validate addresses before networking, storage and launch. Keep `ServerSnapshot` address, IP and port consistent.
- Build Steam URLs only from validated game addresses. Never pass raw input to a shell. Keep credentials in the system credential store and out of backups, URLs, logs and error messages. Do not add server administration features unless explicitly requested.
- Keep public search and pagination in the upstream query layer. Use A2S only for known addresses. Details can request INFO and PLAYER. Saved lists use INFO only. Respect `a2sTimeoutMs` for UDP and `httpTimeoutMs` for HTTP. UDP does not use HTTP proxy settings.
- Preserve challenge retry, split-packet handling, socket reuse and per-address errors. A failed refresh must not delete saved servers. Test networking with loopback services.
- Validate complete backups before replacing data in a single transaction. Test persistence with temporary SQLite databases, including failed writes and rollback. Test launchers with valid and invalid addresses and injected dispatch.
- Include deterministic Rust tests for behavior changes. Use concise commit messages and keep each commit scoped to one coherent change.
