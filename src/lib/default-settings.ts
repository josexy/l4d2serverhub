import { createDefaultFilters } from "@/lib/filters";
import type { AppSettings } from "@/lib/types";

export function usesA2s(settings: AppSettings) {
  return settings.serverListSource === "steam" || settings.serverDetailsQueryMode === "a2sUdp";
}

export const DEFAULT_APP_SETTINGS = {
  serverListSource: "thirdParty",
  steamCacheSeconds: 60,
  httpTimeoutMs: 10000,
  a2sTimeoutMs: 500,
  serverDetailsQueryMode: "a2sUdp",
  serverDetailsDisplayMode: "sidePanel",
  theme: "dark",
  language: "system",
  httpProxy: {
    mode: "system",
    customUrl: "",
  },
  serverBrowser: {
    filters: createDefaultFilters(),
    sort: "none",
    pageSize: 50,
  },
  logging: {
    enabled: false,
    level: "info",
  },
} as const;
