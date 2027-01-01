//! Stable message keys for UI text. Each entry requires both languages, so a
//! missing translation is a compile error. Parameterized text lives in format.rs.
use super::Locale;

macro_rules! messages {
    ($($key:ident => ($zh:literal, $en:literal),)*) => {
        #[derive(Clone, Copy, Debug)]
        pub(crate) enum Msg { $($key,)* }

        impl Locale {
            pub(crate) const fn tr(self, key: Msg) -> &'static str {
                match (self, key) {
                    $((Self::Zh, Msg::$key) => $zh,
                      (Self::En, Msg::$key) => $en,)*
                }
            }
        }

        #[test]
        fn translations_are_complete_and_english_does_not_contain_chinese() {
            for key in [$(Msg::$key,)*] {
                for locale in [Locale::Zh, Locale::En] {
                    let label = locale.tr(key);
                    assert!(!label.is_empty() && label == label.trim(), "{locale:?} {key:?}");
                    assert!(!label.contains("..."), "{locale:?} {key:?}");
                }
                assert!(!Locale::En.tr(key).chars().any(|ch| ('一'..='鿿').contains(&ch)), "{key:?}");
            }
        }
    };
}

messages! {

    // Dates and errors
    DateTimeFormat => ("%Y年%-m月%-d日 %H:%M", "%b %-d, %Y, %-I:%M %p"),
    DataInUse => (
        "无法取得应用锁。如果 Server Hub 正在运行，请从系统托盘退出后重试。",
        "Could not acquire the application lock. If Server Hub is running, quit it from the system tray and try again."
    ),
    SavedDataChanged => ("记录已变更，请核对最新内容后重试。", "Records changed. Review the latest entries and try again."),
    NetworkTimeout => ("查询超时，请重试。", "The query timed out. Try again."),
    SteamKeyMissing => ("请先在设置中填写 Steam Web API 密钥。", "Add your Steam Web API key in Settings."),
    SteamKeyRejected => ("Steam 拒绝了密钥，请检查后重试。", "Steam rejected the key. Check it and try again."),
    SteamKeyUnavailable => ("无法访问系统凭据库，请解锁后重试。", "Could not access the credential store. Unlock it and try again."),
    KeySavedSettingsFailed => ("密钥已更新，但设置未保存。请重新保存设置。", "The key was updated. Save your settings again."),
    SteamRateLimited => ("Steam 请求过于频繁，请稍后重试。", "Steam rate limit reached. Try again later."),
    SteamUnavailable => ("无法访问 Steam，请检查网络和代理。", "Could not reach Steam. Check the network and proxy."),
    ServerSessionExpired => ("第三方验证已过期，请重新刷新。", "The server list session expired. Refresh again."),
    InvalidResponse => ("服务器未返回有效数据，请检查网络后重试。", "No valid response. Check the network and retry."),
    InvalidAddress => ("地址或快照不匹配，请检查主机和游戏端口。", "Invalid or mismatched address. Check the host and game port."),
    LaunchFailed => (
        "无法启动 Steam，请检查安装和协议关联。",
        "Could not start Steam. Check the installation and protocol handler."
    ),
    DatabaseMissing => (
        "主数据库缺失。请保留现有文件，恢复 l4d2-server-hub.sqlite 后重启。",
        "Database missing. Keep the remaining files and restore l4d2-server-hub.sqlite before restarting."
    ),
    DatabaseError => (
        "本地数据库操作失败，请检查文件和访问权限。",
        "Could not access the local database. Check the file and permissions."
    ),
    InvalidBackup => ("备份格式或内容无效，请检查文件。", "Invalid backup. Check its format and contents."),
    InvalidSettings => ("设置或筛选规则无效，请检查后重试。", "Check the settings and filter rules."),
    ExportFailed => (
        "无法保存备份，请检查路径和写入权限。",
        "Could not save the backup. Check the folder and write permissions."
    ),
    LogUnavailable => ("无法访问日志文件。", "Could not access the log files."),
    UnexpectedError => ("操作未完成，请重试。", "Could not complete the operation. Try again."),

    // Navigation and about
    Servers => ("服务器", "Servers"),
    Favorites => ("收藏", "Favorites"),
    History => ("历史", "History"),
    Settings => ("设置", "Settings"),
    About => ("关于", "About"),
    UseLightTheme => ("切换到浅色", "Use light theme"),
    UseDarkTheme => ("切换到深色", "Use dark theme"),
    UseSystemTheme => ("跟随系统外观", "Use system theme"),
    Navigation => ("主导航", "Main navigation"),
    AboutDescription => (
        "一个用于浏览并启动求生之路 2 公开服务器的桌面工具。",
        "A desktop browser and launcher for Left 4 Dead 2 public servers."
    ),
    Version => ("版本", "Version"),
    Repository => ("仓库", "Repository"),
    ProjectRepository => ("项目仓库", "Project repository"),

    // Startup and joining
    LocalDataError => ("无法打开本地数据", "Could not open local data"),
    Quit => ("退出", "Quit"),
    MissingSnapshot => ("无法取得服务器快照，请先刷新。", "Could not obtain a server snapshot. Refresh and retry."),
    HistoryWriteFailed => ("连接已派发，但无法写入历史。", "Connection dispatched. Could not save history."),
    SimulatedJoin => ("模拟连接", "Simulated join"),
    JoinSent => ("已向 Steam 发送连接请求", "Connection sent to Steam"),
    Cancel => ("取消", "Cancel"),

    // Server table
    Server => ("服务器", "Server"),
    Address => ("地址", "Address"),
    Map => ("地图", "Map"),
    Players => ("人数", "Players"),
    Ping => ("延迟", "Ping"),
    Tags => ("标签", "Tags"),
    Join => ("连接", "Join"),
    Versus => ("对抗", "Versus"),
    Realism => ("写实", "Realism"),
    Coop => ("战役", "Co-op"),
    Survival => ("生存", "Survival"),
    Scavenge => ("清道夫", "Scavenge"),
    Unknown => ("未知", "Unknown"),
    PublicServers => ("公开服务器", "Public servers"),
    RemoveFavorite => ("取消收藏", "Remove favorite"),
    ChooseFavoriteGroup => ("收藏…", "Add favorite…"),
    QueryFailed => ("查询失败", "Query failed"),
    Refreshing => ("刷新中", "Refreshing"),
    Full => ("满员", "Full"),
    Empty => ("空服", "Empty"),
    Open => ("开放", "Open"),

    // Pagination
    Pagination => ("分页", "Pagination"),
    FirstPage => ("首页", "First page"),
    PreviousPage => ("上一页", "Previous page"),
    MorePages => ("更多页", "More pages"),
    NextPage => ("下一页", "Next page"),
    LastPage => ("末页", "Last page"),

    // Public servers
    SearchServers => ("搜索服务器名称", "Search server names"),
    BrowserSaveFailed => ("浏览偏好保存失败", "Could not save browser preferences"),
    HistoryUpdateFailed => ("搜索历史更新失败", "Could not update recent searches"),
    ServerPageError => ("当前页服务器加载失败。", "Could not load this page of servers."),
    LoadingServers => ("正在加载服务器…", "Loading servers…"),
    WaitingForServers => ("正在获取服务器列表。", "Waiting for the first server list."),
    NoMatchingServers => ("当前筛选下没有服务器。", "No servers matched the current filters."),
    BroadenSearch => ("可以放宽筛选条件或重新刷新当前页。", "Try a broader search or refresh the current page."),
    EmptyPage => ("当前页没有服务器", "No servers on this page"),
    PartialResults => ("部分分组未返回完整结果，请稍后刷新。", "Some groups are incomplete. Refresh to try again."),

    // Search and filters
    CustomRules => ("自定义筛选规则", "Custom filter rules"),
    Refresh => ("刷新", "Refresh"),
    RefreshShortcut => ("刷新 (F5)", "Refresh (F5)"),
    DefaultOrder => ("默认顺序", "Default order"),
    MostPlayers => ("人多在前", "Most players"),
    FewestPlayers => ("人少在前", "Fewest players"),
    Mode => ("模式", "Mode"),
    Filters => ("筛选", "Filters"),
    Occupied => ("在服", "Occupied"),
    Official => ("官图", "Official"),
    Community => ("三方图", "Community"),
    Reset => ("重置", "Reset"),
    ApplyRules => ("应用规则", "Apply rules"),
    AddressRulesHelp => ("IP 和端口范围，每行一条", "IP and port ranges, one per line"),
    NameRulesHelp => ("服务器名称或正则表达式，每行一条", "Server name or regular expression, one per line"),
    AllowlistFirst => ("白名单优先", "Allowlist first"),
    BlocklistFirst => ("黑名单优先", "Blocklist first"),
    Allowlist => ("白名单", "Allowlist"),
    Blocklist => ("黑名单", "Blocklist"),
    ClearRules => ("清空规则", "Clear rules"),
    RecentSearches => ("搜索历史", "Recent searches"),
    NoRecentSearches => ("暂无搜索记录", "No recent searches"),

    // Details and automatic retry
    OpenDetailFailed => ("无法打开详情窗口。", "Could not open the details window."),
    SlotAvailable => ("有空位了", "A slot is available"),
    CloseDetail => ("关闭服务器详情", "Close server details"),
    DetachDetail => ("在独立窗口中打开…", "Open in a separate window…"),
    AddFavorite => ("加入收藏", "Add favorite"),
    CopyAddress => ("复制地址", "Copy address"),
    AddressCopied => ("已复制地址", "Address copied"),
    AutoRetry => ("自动重试", "Auto retry"),
    Secured => ("已保护", "Secured"),
    Unsecured => ("未保护", "Unsecured"),
    Game => ("游戏", "Game"),
    ServerType => ("类型", "Type"),
    OperatingSystem => ("系统", "System"),
    QueryPort => ("查询端口", "Query port"),
    Snapshot => ("快照", "Snapshot"),
    PlayerList => ("玩家", "Players"),
    Loading => ("正在查询…", "Loading…"),
    NoPlayerList => ("玩家列表不可用", "Player list unavailable"),
    NoPlayers => ("暂无玩家数据。", "No player data is currently available."),
    PlayerNamesUnavailable => ("服务器未返回玩家名称", "Player names unavailable"),
    Player => ("玩家", "Player"),
    Score => ("分数", "Score"),
    PlayTime => ("时长", "Time"),
    RetryOff => ("无", "None"),
    RetryRemind => ("提醒", "Remind"),
    RetryJoin => ("自动加入", "Auto join"),

    // Settings validation and credentials
    SavedKeyPlaceholder => ("已保存，可输入新密钥", "Saved. Type to replace."),
    KeyPlaceholder => ("请输入 API 密钥", "Enter your API key"),
    SteamKey => ("Steam Web API 密钥", "Steam Web API key"),
    EnterSteamKey => ("请输入 Steam Web API 密钥。", "Enter your Steam Web API key."),
    InvalidHttpTimeout => (
        "HTTP 超时应为 250 到 30000 毫秒的整数。",
        "HTTP timeout must be a whole number from 250 to 30000 ms."
    ),
    InvalidA2sTimeout => ("A2S 超时应为 250 到 30000 毫秒的整数。", "A2S timeout must be a whole number from 250 to 30000 ms."),
    InvalidCacheDuration => (
        "Steam 缓存时长应为 1 到 3600 秒的整数。",
        "Steam cache duration must be a whole number from 1 to 3600 seconds."
    ),
    InvalidProxyUrl => ("请输入包含主机名的 HTTP 或 HTTPS 代理地址。", "Enter an HTTP or HTTPS proxy URL with a host."),
    InvalidSteamKey => ("Steam 密钥必须是 32 位十六进制字符。", "The Steam key must contain 32 hexadecimal characters."),
    SimulatedKeyTest => ("模拟验证通过，未保存密钥。", "Simulated test passed. Key not saved."),
    SteamTestPassed => ("Steam 连接成功，未保存密钥。", "Connected to Steam. Key not saved."),

    // Settings choices
    ThirdPartySource => ("第三方 API（默认）", "Third-party API (default)"),
    SteamSource => ("Steam Web API", "Steam Web API"),
    QueryUdp => ("A2S UDP", "A2S UDP"),
    QueryHttp => ("HTTP 接口", "HTTP API"),
    SidePanel => ("右侧面板", "Side panel"),
    SeparateWindow => ("新窗口", "New window"),
    ProxyOff => ("无代理", "No proxy"),
    ProxySystem => ("系统代理", "System proxy"),
    ProxyCustom => ("自定义代理", "Custom proxy"),
    FollowSystem => ("跟随系统", "System"),
    Light => ("浅色", "Light"),
    Dark => ("深色", "Dark"),
    English => ("英文", "English"),
    SimplifiedChinese => ("简体中文", "Chinese (Simplified)"),
    LogError => ("错误", "Error"),
    LogWarning => ("警告", "Warn"),
    LogInfo => ("信息", "Info"),
    LogDebug => ("调试", "Debug"),
    LogTrace => ("跟踪", "Trace"),

    // Settings form
    ListSource => ("服务器列表来源", "Server list source"),
    HttpTimeout => ("HTTP 超时", "HTTP timeout"),
    A2sTimeout => ("A2S UDP 超时", "A2S UDP timeout"),
    DetailQuery => ("详情查询方式", "Details query method"),
    DetailDisplay => ("详情显示方式", "Details display"),
    HttpProxy => ("HTTP 代理", "HTTP proxy"),
    SteamSourceHelp => ("仅访问 Steam，失败时不切换来源。", "Fetch the list directly from Steam. No third-party fallback."),
    PublicSourceHelp => ("使用第三方公开服务器列表，无需密钥。", "Use the public server list without a key."),
    CacheDuration => ("列表缓存时间（秒）", "List cache (seconds)"),
    RequestKey => ("申请密钥", "Get a key"),
    Testing => ("正在测试…", "Testing…"),
    TestConnection => ("测试连接", "Test connection"),
    KeyStorageHelp => ("存入系统凭据库，不随备份导出。", "Saved in your system credential store and excluded from backups."),
    CacheHelp => (
        "手动刷新会跳过缓存。",
        "Search and page through cached results. Refresh always requests a new list."
    ),
    HttpTimeoutHelp => ("等待 HTTP 响应的最长时间（毫秒）。", "Milliseconds allowed for upstream HTTP requests."),
    A2sTimeoutHelp => ("等待 A2S UDP 响应的最长时间（毫秒）。", "Milliseconds allowed for direct A2S UDP requests."),
    SteamQueryHelp => ("详情、收藏和历史均使用 A2S UDP。", "Details, favorites and history use direct A2S UDP queries."),
    DetailQueryHelp => (
        "A2S UDP 查询服务器详情更快，且不使用 HTTP 代理。",
        "A2S UDP is faster for server details and does not use the HTTP proxy."
    ),
    DetailDisplayHelp => (
        "在侧栏或新窗口中查看服务器详情。",
        "Choose whether server details open in the side panel or separate windows."
    ),
    ProxyHelp => ("用于上游服务器列表 HTTP 请求的代理。", "Proxy used for upstream server list HTTP requests."),
    ProxyUrl => ("代理地址", "Proxy URL"),
    EnableLogs => ("启用日志", "Enable logs"),
    LogLevel => ("日志级别", "Log level"),
    LogRotationHelp => (
        "将故障排查日志写入应用日志目录。单文件达到 5 MiB 后轮转，保留最近 5 个文件。",
        "Write troubleshooting logs to the app log directory. Files rotate at 5 MiB and keep the latest 5 files."
    ),
    Enabled => ("已启用", "Enabled"),
    Disabled => ("已禁用", "Disabled"),
    OpenLogs => ("打开日志文件夹", "Open log folder"),
    ClearLogs => ("清空日志", "Clear logs"),
    DiagnosticLogs => ("诊断日志", "Diagnostic logging"),
    EnableLogsHelp => ("保存设置后开始记录诊断日志。", "Start recording diagnostic logs when you save settings."),
    LogLevelHelp => ("更详细的级别可能包含更多上游诊断信息。", "Higher detail levels can include larger upstream diagnostics."),
    Theme => ("主题", "Theme"),
    Language => ("语言", "Language"),
    QueryBehavior => ("查询行为", "Query behavior"),
    QueryBehaviorHelp => ("设置服务器来源、网络请求和界面偏好。", "Choose a server source, network settings and appearance."),
    ThemeHelp => ("桌面应用的外观。", "Visual appearance of the desktop app."),
    LanguageHelp => ("界面显示语言。", "Display language for the interface."),
    ExportData => ("导出数据", "Export data"),
    Exporting => ("正在导出…", "Exporting…"),
    ImportData => ("导入数据", "Import data"),
    ClientSettings => ("客户端设置", "Client settings"),
    SettingsReloaded => ("已重新加载设置", "Settings reloaded"),
    SettingsSaved => ("设置已保存", "Settings saved"),
    Reloading => ("正在刷新…", "Refreshing…"),
    Save => ("保存", "Save"),
    Saving => ("正在保存…", "Saving…"),

    // Backups and logs
    BackupHelp => ("查看或下载完整备份内容。", "Review or download a full backup payload."),
    BackupPreview => ("备份预览", "Backup preview"),
    PreviewLimit => (
        "仅预览前 64 KiB，复制和另存均使用完整数据。",
        "Preview limited to 64 KiB. Copy and Save As include the full backup."
    ),
    DownloadExport => ("下载导出", "Download export"),
    Copy => ("复制", "Copy"),
    BackupCopied => ("已复制备份", "Backup copied"),
    BackupSaved => ("备份已保存", "Backup saved"),
    BackupPlaceholder => ("在这里粘贴备份 JSON", "Paste backup JSON here"),
    WaitForOperation => ("请等待其他操作完成。", "Wait for the current operation to finish."),
    DataImported => ("数据已导入", "Data imported"),
    ImportHelp => ("粘贴备份内容以替换当前本地数据。", "Paste a backup payload to replace local data."),
    ReplaceData => ("我已知晓这会替换当前本地数据。", "I understand this will replace the current local data."),
    PasteClipboard => ("从剪贴板粘贴", "Paste from clipboard"),
    ClipboardEmpty => ("剪贴板中没有文本。", "No text on the clipboard."),
    PasteBackup => ("粘贴 JSON v1 备份", "Paste a JSON v1 backup"),
    ImportJson => ("导入 JSON", "Import JSON"),
    ConfirmClearLogs => ("将清空当前日志并移除应用的归档日志。", "Empty the current log and remove this app’s archived logs?"),
    Clear => ("清理", "Clear"),

    // Favorites and history
    DefaultGroup => ("默认分组", "Default"),
    SearchSaved => ("搜索名称、地址或标签", "Search name, address or tags"),
    ConfirmDeleteGroup => ("删除分组…", "Delete group…"),
    Groups => ("分组", "Groups"),
    GroupActions => ("更多分组操作", "More group actions"),
    RenameGroup => ("重命名分组", "Rename group"),
    DeleteGroup => ("删除分组", "Delete group"),
    ToggleGroups => ("显示或隐藏分组", "Toggle groups"),
    RefreshGroup => ("刷新当前分组", "Refresh group"),
    RefreshHistory => ("刷新全部历史", "Refresh history"),
    FavoriteServers => ("收藏服务器", "Favorite servers"),
    RecentConnections => ("最近连接", "Recent connections"),
    HideGroups => ("隐藏分组", "Hide groups"),
    ShowGroups => ("显示分组", "Show groups"),
    NewGroup => ("新建分组", "New group"),
    Group => ("分组", "Group"),
    AddServer => ("添加服务器", "Add server"),
    ClearHistoryShort => ("清空", "Clear"),
    ClearHistory => ("清空历史", "Clear history"),
    DeleteSelected => ("删除所选", "Delete selected"),
    CleanErrors => ("清理错误", "Clean errors"),
    MoveToGroup => ("移动到分组", "Move to group"),
    SearchRecords => ("搜索记录", "Search records"),
    Joins => ("连接次数", "Joins"),

    // Saved server tables
    Connected => ("连接时间", "Connected"),
    JoinCount => ("次数", "Joins"),
    NoMatches => ("没有匹配的记录", "No matching records"),
    TryAnotherSearch => ("请尝试其他名称、地址或标签。", "Try another name, address or tag."),
    NoHistory => ("还没有历史记录", "No history yet"),
    HistoryHelp => ("从服务器列表发起的连接会显示在这里。", "Connections launched from the server list will appear here."),
    NoFavorites => ("还没有收藏", "No favorites yet"),
    FavoritesHelp => ("把常用服务器保存在这里，方便快速访问。", "Save servers here for quick access."),
    EmptyGroup => ("该分组还没有收藏", "No favorites in this group"),
    EmptyGroupHelp => ("添加收藏，或切换到其他分组。", "Add a favorite or choose another group."),
    EditFavoriteAction => ("编辑收藏…", "Edit favorite…"),
    DeleteAction => ("删除…", "Delete…"),
    SelectPage => ("选择当前页", "Select this page"),
    Select => ("选择", "Select"),

    // Saved server dialogs
    NewFavorite => ("添加收藏", "Add favorite"),
    EditFavorite => ("编辑收藏", "Edit favorite"),
    SaveFavorite => ("保存收藏", "Save favorite"),
    MoveFavorites => ("移动收藏", "Move favorites"),
    CreateGroup => ("创建分组", "Create group"),
    DeleteFavorites => ("删除收藏", "Delete favorites"),
    DeleteHistory => ("删除历史记录", "Delete history"),
    RemoveFailedEntries => ("清理查询失败的记录", "Remove failed entries"),
    NetworkWarning => ("网络故障也可能导致查询失败。", "Temporary network issues can cause failures."),
    ChooseGroupHelp => ("选择保存此服务器的分组，或创建一个新分组。", "Choose a group to save this server or create a new one."),
    FavoriteHelp => ("给服务器保存一个分组、备注和标签。", "Save a group, notes and tags for the server."),
    CreateGroupHelp => ("新增一个收藏分组。", "Add a favorite group."),
    Delete => ("删除", "Delete"),
    Move => ("移动", "Move"),
    OptionalName => ("可选名称", "Optional name"),
    ExampleGroup => ("战役车队", "Co-op crew"),
    OptionalNotes => ("可选备注", "Optional notes"),
    DataChanged => ("数据已更改，请关闭后重试。", "Data has changed. Close and try again."),
    DuplicateFavorite => ("此分组已有相同地址。请选择其他分组。", "This group already contains that address. Choose another group."),
    ChooseGroup => ("请选择分组。", "Choose a group."),
    EnterGroupName => ("请输入分组名称。", "Enter a group name."),
    DuplicateGroup => ("分组名称已存在。", "A group with this name already exists."),
    InvalidGameAddress => (
        "请输入有效的主机和端口，例如 127.0.0.1:27015。",
        "Enter a valid host and port, such as 127.0.0.1:27015."
    ),
    MoveConflict => ("目标组有重复地址，所有收藏均未移动。", "The destination contains a duplicate address. Nothing was moved."),
    GroupName => ("分组名称", "Group name"),
    CustomName => ("自定义名称", "Custom name"),
    Notes => ("备注", "Notes"),
    CustomTags => ("自定义标签（以逗号分隔）", "Custom tags (comma-separated)"),
    NoFailedEntries => ("没有需要清理的错误项", "No failed entries to remove"),
    CustomMode => ("自定义…", "Custom…"),

    // Tray
    OpenMainWindow => ("打开主界面", "Open Main Window"),
}
