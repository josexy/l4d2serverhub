export type QueryRegion = "asia" | "all";
export type ThemePreference = "system" | "light" | "dark";
export type LanguagePreference = "system" | "en" | "zh-CN";
export type HttpProxyMode = "none" | "system" | "custom";
export type ServerDetailsQueryMode = "a2sUdp" | "http";
export type ServerListSource = "thirdParty" | "steam";
export type ServerDetailsDisplayMode = "sidePanel" | "window";
export type LogLevel = "error" | "warn" | "info" | "debug" | "trace";
export type AutoRetryMode = "none" | "remind" | "autoJoin";
export type CommandErrorKind =
  | "networkTimeout"
  | "steamKeyMissing"
  | "steamKeyRejected"
  | "steamKeyUnavailable"
  | "steamRateLimited"
  | "steamUnavailable"
  | "upstreamUnavailable"
  | "invalidAddress"
  | "launchFailed"
  | "database"
  | "importInvalid"
  | "invalidSettings"
  | "exportFailed"
  | "unexpected";
export type ServerSort = "none" | "playersDesc" | "playersAsc";
export type CustomRulePriority = "whitelist" | "blacklist";

export interface CommandError {
  kind: CommandErrorKind;
  message: string;
}

export interface ServerAddress {
  ip: string;
  port: number;
}

export interface ServerSnapshot {
  serverId: string | null;
  address: string;
  ip: string;
  port: number;
  queryPort?: number;
  name: string;
  map: string;
  modeTags: string[];
  gameDescription: string | null;
  serverType: string | null;
  environment: string | null;
  version: string | null;
  players: number;
  maxPlayers: number;
  bots: number;
  pingMs: number | null;
  vacSecured: boolean;
  lastSeenAt: string;
  lastQueryError: string | null;
}

export interface ServerPlayer {
  name: string;
  score: number;
  durationSec: number;
  durationFormatted: string;
}

export interface ServerDetails {
  snapshot: ServerSnapshot;
  players: ServerPlayer[];
}

export interface Favorite {
  id: string;
  address: string;
  serverId: string | null;
  groupId: string;
  customName: string | null;
  notes: string;
  tags: string[];
  createdAt: string;
  updatedAt: string;
  lastConnectedAt: string | null;
  lastSnapshot: ServerSnapshot | null;
}

export interface FavoriteInput {
  address: string;
  serverId?: string | null;
  groupId: string;
  customName: string | null;
  notes: string;
  tags: string[];
}

export interface FavoriteGroup {
  id: string;
  name: string;
  createdAt: string;
  updatedAt: string;
}

export interface HistoryRecord {
  id: string;
  address: string;
  serverId: string | null;
  serverName: string;
  map: string;
  players: number;
  maxPlayers: number;
  connectedAt: string;
  connectionCount: number;
  lastSnapshot: ServerSnapshot | null;
}

export interface SearchHistoryRecord {
  id: string;
  query: string;
  createdAt: string;
  lastUsedAt: string;
}

export interface AppSettings {
  serverListSource: ServerListSource;
  steamCacheSeconds: number;
  httpTimeoutMs: number;
  a2sTimeoutMs: number;
  serverDetailsQueryMode: ServerDetailsQueryMode;
  serverDetailsDisplayMode: ServerDetailsDisplayMode;
  theme: ThemePreference;
  language: LanguagePreference;
  httpProxy: HttpProxySettings;
  serverBrowser: ServerBrowserSettings;
  logging: LoggingSettings;
}

export interface HttpProxySettings {
  mode: HttpProxyMode;
  customUrl: string;
}

export interface LoggingSettings {
  enabled: boolean;
  level: LogLevel;
}

export interface CustomRuleBlock {
  ip: string;
  text: string;
}

export interface ServerCustomRules {
  priority: CustomRulePriority;
  whitelist: CustomRuleBlock;
  blacklist: CustomRuleBlock;
}

export interface ServerFilters {
  query: string;
  showOnline: boolean;
  showEmpty: boolean;
  showOfficial: boolean;
  showThird: boolean;
  modeSelections: string[];
  customRules: ServerCustomRules;
}

export interface ServerBrowserSettings {
  filters: ServerFilters;
  sort: ServerSort;
  pageSize: number;
}

export interface ServerQueryParams {
  page: number;
  pageSize: number;
  filters: ServerFilters;
  sort: ServerSort;
  addresses?: string[];
}

export interface ServerQueryResult {
  possiblyTruncated?: boolean;
  items: ServerSnapshot[];
  page: number;
  pageSize: number;
  total: number;
  refreshedAt: string | null;
}

export interface SavedServerSnapshotQueryTarget {
  address: string;
  serverId?: string | null;
  fallbackName?: string | null;
  fallbackSnapshot?: ServerSnapshot | null;
}

export type ServerDetailTarget = ServerSnapshot | SavedServerSnapshotQueryTarget;

export interface SavedServerSnapshotQueryParams {
  targets: SavedServerSnapshotQueryTarget[];
  page: number;
  pageSize: number;
  requestId?: string | null;
}

export interface SavedServerSnapshotQueryResult {
  pageResult: ServerQueryResult;
  snapshots: ServerSnapshot[];
}

export interface SavedServerSnapshotProgressEvent {
  requestId: string;
  index: number;
  completed: number;
  total: number;
  page: number;
  pageSize: number;
  refreshedAt: string;
  snapshot: ServerSnapshot;
}

export interface ServerSnapshotUpdatedEvent {
  snapshot: ServerSnapshot;
}

export interface DesktopWindowState {
  maximized: boolean;
  focused: boolean;
}

export interface BackupPayload {
  version: number;
  settings: AppSettings;
  groups: FavoriteGroup[];
  favorites: Favorite[];
  history: HistoryRecord[];
}
