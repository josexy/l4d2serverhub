<p align="center">
  <img src="assets/icons/128x128@2x.png" alt="L4D2 Server Hub 图标" width="96" height="96" />
</p>

<h1 align="center">L4D2 Server Hub</h1>

<p align="center">浏览服务器、管理收藏，快速加入下一场《求生之路 2》游戏。</p>

<p align="center">
  <a href="README.md">English</a> · 简体中文
</p>

<p align="center">
  <a href="https://github.com/josexy/l4d2serverhub/releases/latest">下载安装</a> ·
  <a href="#本地开发">从源码构建</a> ·
  <a href="https://github.com/josexy/l4d2serverhub/issues">反馈问题</a>
</p>

L4D2 Server Hub 是一款使用 Rust 和 GPUI Kit 开发的《求生之路 2》桌面服务器浏览器与启动器。你可以搜索公共服务器，查看地图与在线人数，整理收藏，并通过 Steam 连接游戏。收藏、历史记录与偏好设置使用 SQLite 保存在本地。

## 功能

- **服务器浏览**：按名称搜索，按在线人数、官方／第三方地图和游戏模式筛选，支持排序及自定义 IP／文本黑白名单。
- **服务器详情**：在侧栏或独立窗口中查看服务器信息与玩家列表；保持详情视图打开，可等待空位提醒或自动连接。
- **收藏管理** — 刷新时自动更新服务器名称。支持分组、备注、标签，以及批量移动和删除。
- **历史记录**：快速回到最近连接的服务器，复用之前的搜索词。
- **直接查询**：通过 Source A2S UDP 刷新已知服务器，也可切换为上游 HTTP 查询。
- **外观偏好**：支持英文和简体中文，以及跟随系统、浅色、深色主题；侧栏主题按钮自动保存选择，并与设置页同步。
- **本地备份**：通过 JSON 导入和导出设置、分组、收藏与连接历史。

## 程序截图

以下截图使用示例服务器数据，拍摄于 Windows 125% 缩放环境。

![浅色公开服务器列表，包含人数、地图和模式筛选](docs/screenshots/gpui-servers-light.png)

<details>
<summary>收藏、详情、设置及其他页面</summary>

![深色收藏页，展示分组、模式标签和行内操作](docs/screenshots/gpui-favorites-dark.png)

<img src="docs/screenshots/gpui-detail-dark.png" alt="独立详情窗中的快照、玩家名单与自动重试" width="480" />

![浅色客户端设置页，展示查询、代理、主题、语言和诊断日志](docs/screenshots/gpui-settings-light.png)

[Steam 来源](docs/screenshots/gpui-network-light.png) · [日志和备份](docs/screenshots/gpui-logs-light.png) · [最近连接](docs/screenshots/gpui-history-light.png) · [详情侧栏](docs/screenshots/gpui-sheet-light.png) · [关于](docs/screenshots/gpui-about-light.png)

</details>

## 下载安装

前往 [GitHub Releases](https://github.com/josexy/l4d2serverhub/releases/latest)，下载对应平台的程序包。

| 平台 | 程序包 |
| --- | --- |
| Windows x64 | MSI 安装包、免安装 ZIP |
| macOS，Apple Silicon 与 Intel | 通用版本 DMG、应用 ZIP |
| Linux x64 | AppImage、DEB、RPM |

Windows 包静态链接 MSVC 运行库。macOS 打包脚本采用 ad-hoc 签名，不含 Apple 公证。

连接服务器需要当前系统上可正常运行的 Steam 和《求生之路 2》。程序通过 `steam://connect/host:port` 唤起连接，不包含游戏本体。

## 快速上手

1. 在 **服务器** 中点击搜索框，或按 Ctrl+F（macOS 上按 Cmd+F）展开搜索历史。按 ↑、↓ 选择记录，按 Enter 搜索，按 Esc 收起列表。
2. 点击服务器所在行查看详情，或点击 **连接** 通过 Steam 加入游戏。
3. 点击星标收藏服务器；在 **收藏** 中管理分组、手动添加地址、编辑备注和标签。
4. 在 **历史** 中回到之前连接过的服务器。
5. 在 **设置** 中调整语言、查询方式、超时、代理和备份；**关于** 下方的图标可循环切换跟随系统、浅色和深色主题。

关闭主窗口会将程序隐藏到系统托盘。通过托盘菜单可以重新打开窗口或退出程序。在支持的 Windows 版本上，菜单会跟随应用切换浅色和深色外观。

## 数据与网络

### 本地存储和备份

数据库文件 `l4d2-server-hub.sqlite` 保存在系统的应用数据目录中。Windows 安装版与便携版共用 `%APPDATA%\com.l4d2serverhub.desktop\`，请勿同时运行。

打开已有数据库时，程序会先校验主库和恢复副本，再写入数据。如果没有副本，程序会在同一目录创建 `l4d2-server-hub.backup.sqlite`。这份快照只创建一次。若校验失败，请退出程序并保留完整数据目录，包括其中的 WAL 和 SHM 文件。

如需备份最新数据，请在更换电脑或替换数据前，从 **设置** 导出 JSON 备份。备份中的设置字段必须完整，每个服务器地址最多只能有一条连接历史。导入时会先校验备份内容，通过后再 **替换现有设置、分组、收藏和连接历史**。搜索历史保留在本机。

### 服务器查询

**第三方 API** 是默认来源，使用 [zhrradiant.com](https://zhrradiant.com) 提供的 L4D2 服务器列表服务。无需配置 Key，感谢其维护者为社区提供服务器数据。

如需直连 Steam，在 **设置 → 服务器列表来源** 中选择 **Steam Web API**，填入[个人 Web API Key](https://steamcommunity.com/dev/apikey)，点击 **测试连接**，然后保存。Key 保存在系统凭据库中（Windows 凭据管理器、macOS 钥匙串或 Linux Secret Service），不会写入 SQLite 或导出的 JSON。在另一台电脑上恢复备份后需要重新配置 Key。留空可保留本机已保存的 Key。

- Steam 模式直接向 Steam 请求 L4D2 列表，启动或查询失败时均不会访问第三方列表服务。详情、收藏和历史刷新固定使用 A2S UDP。切回第三方 API 后会恢复原来的详情查询方式。
- 客户端并发查询有人服务器、非战役空服，以及按地图分开的两组战役空服。每次最多同时发送 4 个请求。某组接近单次返回上限时，会将该组再拆分一次。结果按游戏连接地址去重，同一 IP 的不同游戏端口分别保留。服务器状态会变动，Steam 收录的列表也可能不完整。
- 搜索、筛选、排序和分页在本地完成。合并列表默认缓存 60 秒，过期后在下次查询时更新，手动刷新可立即重新获取。同时发起的查询共用一次刷新。部分分组失败或仍达到上限时，客户端会提示结果不完整，并将本次缓存时间缩短至最多 10 秒。未识别的模式标签归入“未知”。

第三方模式下，设置中的查询方式会用于服务器详情以及收藏和历史记录中的服务器刷新。

| 查询方式 | 连接目标 | 代理行为 |
| --- | --- | --- |
| A2S UDP | 直接查询游戏服务器 | 不使用 HTTP 代理 |
| HTTP | 查询上游服务 | 按设置使用无代理、系统代理或自定义代理 |

两种列表来源均使用设置中的 HTTP 代理和 HTTP 超时。直接查询超时时，可检查 UDP 连通性与设置中的 A2S 超时。

## 本地开发

### Windows 开发环境

安装 Rustup、Visual Studio C++ 桌面工具和 Windows SDK。根目录的 `rust-toolchain.toml` 选用 Rust 1.100.0，无需修改全局默认工具链。`crates/desktop` 使用 GPUI Kit 1.2.0 和 GPUI 0.3.0，`crates/hub-core` 负责网络、Steam 地址校验和 SQLite。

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

`--sandbox` 使用内存数据库、离线列表、模拟凭据与模拟连接。可用 `--sandbox-rows=10000` 指定行数。默认关闭主窗口会隐藏到托盘，用托盘菜单或 Ctrl+Q 完全退出。`--no-tray` 让关闭主窗口直接退出。

移除 `--sandbox` 后，程序会使用本地数据、真实网络和系统凭据。连接服务器时会唤起 Steam。

### CI 与打包

[只读测试](.github/workflows/test.yml) 在推送到 `main`、向 `main` 提交拉取请求或手动触发时检查 Windows 和 Linux。[发布工作流](.github/workflows/release.yml) 由推送 `v*` 标签或手动指定已有标签触发。标签必须与根 Cargo 工作区版本加 `v` 前缀完全一致，三个平台使用同一提交构建，发布前复核校验和。含预发布后缀的标签自动标为预发布。

各平台分别在 `target/packages/` 生成程序包与校验清单。

| 平台 | 程序包 | SHA-256 清单 |
| --- | --- | --- |
| Windows x64 | MSI、便携 ZIP | `SHA256SUMS-Windows-x64.txt` |
| macOS 通用 | DMG、应用 ZIP | `SHA256SUMS-macOS-universal.txt` |
| Linux x64 | AppImage、DEB、RPM | `SHA256SUMS-Linux-x64.txt` |

Windows x64 安装 WiX 3.14、PowerShell 7 和 Python 3.10+ 后，运行 `pwsh -File scripts/package/windows.ps1`。脚本会校验安装包标识、文件内容和校验和。MSI 面向整机安装，只升级数字版本更低的程序。切换同一数字版本的构建时，先从托盘退出程序，再从 Windows 设置卸载。

macOS 安装两个 Apple 架构的 Rust 目标后运行 `bash scripts/package/macos.sh`。Linux 按发布工作流安装依赖后，在仓库根目录运行以下命令。

```bash
bash scripts/package/linux/tools.sh
python3 scripts/package/linux.py --nfpm target/tools/nfpm --runtime target/tools/runtime-x86_64
bash scripts/package/linux/verify.sh
```

如使用预编译的 Linux 程序，给 `linux.py` 和 `verify.sh` 传入相同的 `--binary 路径`。校验脚本也可读取 `HUB_LINUX_BINARY`。

## 参与贡献

欢迎提交问题和 Pull Request。[反馈问题](https://github.com/josexy/l4d2serverhub/issues) 时，请附上操作系统、程序版本、复现步骤与相关错误信息。

请遵循仓库的 [开发约定](AGENTS.md)，使用上方 Cargo 命令和隔离数据验证改动。业务改动需补充确定性的 Rust 测试。

## 许可证

本项目采用 [MIT 许可证](LICENSE)。
