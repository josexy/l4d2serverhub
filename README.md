<p align="center">
  <img src="assets/icons/128x128@2x.png" alt="L4D2 Server Hub logo" width="96" height="96" />
</p>

<h1 align="center">L4D2 Server Hub</h1>

<p align="center">Browse servers, keep your favorites, and join your next Left 4 Dead 2 game.</p>

<p align="center">
  English · <a href="README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  <a href="https://github.com/josexy/l4d2serverhub/releases/latest">Download</a> ·
  <a href="#development">Build from source</a> ·
  <a href="https://github.com/josexy/l4d2serverhub/issues">Report an issue</a>
</p>

L4D2 Server Hub is a desktop server browser and launcher for Left 4 Dead 2, built with Rust and GPUI Kit. Search public servers, check their maps and player counts, organize favorites, and connect through Steam. Favorites, history, and preferences are stored locally in SQLite.

## Features

- **Server browser** — search by name, filter by player activity, official or third-party maps, and game mode; sort results and apply custom IP/text allowlists and blocklists.
- **Server details** — inspect server information and player lists in a side panel or a separate window. Keep the detail view open to receive a free-slot reminder or connect automatically.
- **Favorites** — server names update on refresh. Organize servers into groups, add notes and tags, and move or remove multiple entries at once.
- **History** — revisit recently connected servers and reuse previous searches.
- **Direct queries** — refresh known servers through Source A2S UDP, or use the upstream HTTP query mode.
- **Appearance** — English and Simplified Chinese; system, light, and dark themes. The sidebar theme shortcut saves your choice and stays in sync with Settings.
- **Local data** — export and import JSON backups of settings, groups, favorites, and connection history.

## Screenshots

Screenshots show the app on Windows at 125% scaling with sample servers.

![Public servers in the light theme with player, map and mode filters](docs/screenshots/gpui-servers-light.png)

<details>
<summary>Favorites, details, settings and other views</summary>

![Favorites in the dark theme with groups, mode tags and row actions](docs/screenshots/gpui-favorites-dark.png)

<img src="docs/screenshots/gpui-detail-dark.png" alt="Independent details window with a snapshot, players and auto retry" width="480" />

![Client settings showing query behavior, proxy, theme, language and logging](docs/screenshots/gpui-settings-light.png)

[Steam source](docs/screenshots/gpui-network-light.png) · [Logs and backups](docs/screenshots/gpui-logs-light.png) · [Recent connections](docs/screenshots/gpui-history-light.png) · [Details panel](docs/screenshots/gpui-sheet-light.png) · [About](docs/screenshots/gpui-about-light.png)

</details>

## Download and install

Get the package for your platform from [GitHub Releases](https://github.com/josexy/l4d2serverhub/releases/latest).

| Platform | Packages |
| --- | --- |
| Windows x64 | MSI installer or portable ZIP |
| macOS, Apple Silicon and Intel | Universal DMG or app ZIP |
| Linux x64 | AppImage, DEB, or RPM |

Windows packages include the static MSVC runtime. The macOS packaging script uses ad-hoc signing without notarization.

To connect to a server, you need a working Steam and Left 4 Dead 2 installation on your system. The app opens a `steam://connect/host:port` URL; it does not include the game.

## Quick start

1. Open **Servers** and click the search field or press Ctrl+F (Cmd+F on macOS) to see recent searches. Use ↑ and ↓ to pick one, Enter to search, or Esc to close the list.
2. Click a server row to view its details, or click **Join** to connect through Steam.
3. Click the star to save a server. Use **Favorites** to organize groups, add an address manually, and edit notes or tags.
4. Use **History** to return to previously connected servers.
5. Open **Settings** to configure language, query methods, timeouts, proxy, and backups. The icon below **About** cycles through system, light, and dark themes.

Closing the main window hides the app to the system tray. Use the tray menu to reopen it or quit. On supported Windows versions the menu follows the app’s light or dark appearance.

## Data and networking

### Local storage and backups

The app stores `l4d2-server-hub.sqlite` in the operating system's application data directory. On Windows, the installer and portable ZIP share `%APPDATA%\com.l4d2serverhub.desktop\`. Run only one copy at a time.

When opening an existing database, Server Hub checks it and its recovery copy before writing. If no copy exists, it creates `l4d2-server-hub.backup.sqlite` in the same directory. This snapshot is created once. If a check fails, quit the app and keep the entire data directory intact, including any WAL and SHM files.

For a current backup, export JSON from **Settings** before moving to another computer or replacing data. Import requires complete settings and a single history record per server address. After validation, it **replaces existing settings, groups, favorites, and connection history**. Search history stays on the device.

### Server queries

**Third-party API** is the default source. It uses the L4D2 server list at [zhrradiant.com](https://zhrradiant.com) without requiring a key. Thanks to its maintainers for providing server data to the community.

To connect directly to Steam, select **Settings → Server list source → Steam Web API**, enter your [personal Web API key](https://steamcommunity.com/dev/apikey), select **Test connection**, then save. The key stays in Windows Credential Manager, macOS Keychain, or Linux Secret Service. SQLite and JSON backups exclude it. Enter the key again after restoring on a new computer. Leaving the field blank keeps the existing local key.

- Steam mode skips the third-party service at startup and on errors. Details, favorites, and history always use direct A2S UDP queries. Switching back restores your preferred detail method.
- The client fetches occupied servers, empty servers without a campaign tag, and two map groups of empty campaign servers. It runs up to four requests at once and splits a group once more if it approaches the result limit. Results are deduplicated by game address, so separate game ports on one IP remain distinct. Coverage depends on Steam and can change during a refresh.
- Search, filters, sorting, and pagination run locally. The merged list is cached for 60 seconds by default. The next query after expiration fetches a new list. Manual refresh bypasses the cache. Concurrent queries share one refresh. If a group fails or stays capped, the client flags the partial results and caches them for at most 10 seconds. Unrecognized modes appear as Unknown.

In third-party mode, the configured query method controls server details and favorites and history refreshes.

| Query method | Connection | Proxy |
| --- | --- | --- |
| A2S UDP | Queries the game server directly | Does not use the HTTP proxy |
| HTTP | Queries the upstream service | Uses the configured no-proxy, system-proxy, or custom-proxy mode |

Both list sources use the HTTP proxy and timeout in Settings. If direct queries time out, check UDP connectivity and the A2S timeout.

## Development

### Windows setup

Install Rustup, the Visual Studio C++ desktop tools and the Windows SDK. The root `rust-toolchain.toml` selects Rust 1.100.0 for this project, leaving the global default unchanged. The `crates/desktop` binary uses GPUI Kit 1.2.0 and GPUI 0.3.0. The `crates/hub-core` library handles networking, Steam address validation and SQLite.

```powershell
cargo run --locked -p desktop -- --sandbox
cargo fmt --all -- --check
cargo test --workspace --locked
cargo test --workspace --all-features --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo build --release --locked -p desktop
.\target\release\l4d2-server-hub.exe --sandbox --no-tray
```

`--sandbox` uses in-memory storage, an offline list, simulated credentials and a mock launcher. Use `--sandbox-rows=10000` to change the number of sample servers. Closing the main window normally hides it in the tray. Use the tray menu or Ctrl+Q to quit, or pass `--no-tray` to exit on close.

Without `--sandbox`, the app uses your saved data, network connections and system credentials. Connecting to a server launches Steam.

### CI and packaging

[Read-only tests](.github/workflows/test.yml) run on Windows and Linux for pushes and pull requests to `main` and manual runs. The [release workflow](.github/workflows/release.yml) runs on a `v*` tag push or manual dispatch with an existing tag. It checks the tag against `v` plus the root Cargo workspace version, builds the same commit on all three hosts and verifies checksums before publishing. Tags with a prerelease suffix are marked as prereleases.

Each host writes its packages and a checksum file to `target/packages/`.

| Host | Packages | SHA-256 file |
| --- | --- | --- |
| Windows x64 | MSI and portable ZIP | `SHA256SUMS-Windows-x64.txt` |
| macOS universal | DMG and app ZIP | `SHA256SUMS-macOS-universal.txt` |
| Linux x64 | AppImage, DEB and RPM | `SHA256SUMS-Linux-x64.txt` |

On Windows x64, install WiX 3.14, PowerShell 7 and Python 3.10+, then run `pwsh -File scripts/package/windows.ps1`. The script verifies the installer identity, package contents and checksums. The machine-wide MSI upgrades lower numeric versions only. To switch builds with the same numeric version, quit the app from the tray and uninstall it through Windows Settings first.

On macOS, install both Apple Rust targets and run `bash scripts/package/macos.sh`. On Linux, install the dependencies listed in the release workflow, then run the following from the repository root.

```bash
bash scripts/package/linux/tools.sh
python3 scripts/package/linux.py --nfpm target/tools/nfpm --runtime target/tools/runtime-x86_64
bash scripts/package/linux/verify.sh
```

To package a prebuilt Linux executable, pass the same `--binary PATH` to both `linux.py` and `verify.sh`. The verifier also accepts `HUB_LINUX_BINARY`.

## Contributing

Bug reports and pull requests are welcome. Include your OS, app version, reproduction steps, and relevant errors when [opening an issue](https://github.com/josexy/l4d2serverhub/issues).

Follow the [development guidelines](AGENTS.md). Check changes using the Cargo commands above and isolated fixtures. Include deterministic tests for behavioral changes.

## License

Licensed under the [MIT License](LICENSE).
