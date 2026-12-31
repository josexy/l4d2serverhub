import { useEffect, useMemo, useRef, useState } from "react";
import {
  Download,
  ExternalLink,
  Eye,
  EyeOff,
  FolderOpen,
  RefreshCw,
  Save,
  Settings,
  Trash2,
  Upload,
} from "lucide-react";
import { save as saveDialog } from "@tauri-apps/plugin-dialog";

import { useAppPreferences, useI18n } from "@/lib/app-preferences";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import { toast } from "@/components/ui/toast";
import { api, formatCommandError } from "@/lib/api";
import type {
  AppSettings,
  BackupPayload,
  HttpProxyMode,
  LanguagePreference,
  LogLevel,
  ServerDetailsDisplayMode,
  ServerDetailsQueryMode,
  ServerListSource,
  ThemePreference,
} from "@/lib/types";

type SettingsDraft = {
  serverListSource: ServerListSource;
  steamCacheSeconds: string;
  httpTimeoutMs: string;
  a2sTimeoutMs: string;
  serverDetailsQueryMode: ServerDetailsQueryMode;
  serverDetailsDisplayMode: ServerDetailsDisplayMode;
  proxyMode: HttpProxyMode;
  customProxyUrl: string;
  theme: ThemePreference;
  language: LanguagePreference;
  loggingEnabled: boolean;
  loggingLevel: LogLevel;
};

type NumericDraftKey = "httpTimeoutMs" | "a2sTimeoutMs" | "steamCacheSeconds";
type SettingsDraftKey = keyof SettingsDraft;

type SettingsValidation = {
  settings: AppSettings | null;
  errors: Partial<Record<SettingsDraftKey, string>>;
};

const NUMERIC_RULES: Record<
  NumericDraftKey,
  { min: number; max: number }
> = {
  httpTimeoutMs: { min: 250, max: 30000 },
  a2sTimeoutMs: { min: 250, max: 30000 },
  steamCacheSeconds: { min: 1, max: 3600 },
};

function draftFromSettings(settings: AppSettings): SettingsDraft {
  return {
    serverListSource: settings.serverListSource,
    steamCacheSeconds: String(settings.steamCacheSeconds),
    httpTimeoutMs: String(settings.httpTimeoutMs),
    a2sTimeoutMs: String(settings.a2sTimeoutMs),
    serverDetailsQueryMode: settings.serverDetailsQueryMode,
    serverDetailsDisplayMode: settings.serverDetailsDisplayMode,
    proxyMode: settings.httpProxy.mode,
    customProxyUrl: settings.httpProxy.customUrl,
    theme: settings.theme,
    language: settings.language,
    loggingEnabled: settings.logging.enabled,
    loggingLevel: settings.logging.level,
  };
}

type SettingsPageProps = {
  isActive?: boolean;
};

export function SettingsPage({ isActive = true }: SettingsPageProps) {
  const { settings, settingsLoaded, replaceSettings, saveSettings } = useAppPreferences();
  const { locale, messages } = useI18n();
  const [draft, setDraft] = useState<SettingsDraft>(draftFromSettings(settings));
  const steam = messages.settings.steam;
  const steamSelected = draft.serverListSource === "steam";
  const [steamKey, setSteamKey] = useState("");
  const [showKey, setShowKey] = useState(false);
  const [hasSavedKey, setHasSavedKey] = useState<boolean | null>(null);
  const [testing, setTesting] = useState(false);
  const [keyError, setKeyError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [exportDialogOpen, setExportDialogOpen] = useState(false);
  const [exportJson, setExportJson] = useState("");
  const [exporting, setExporting] = useState(false);
  const [importDialogOpen, setImportDialogOpen] = useState(false);
  const [importJson, setImportJson] = useState("");
  const [importing, setImporting] = useState(false);
  const [importReplaceConfirmed, setImportReplaceConfirmed] = useState(false);
  const [loadingSettings, setLoadingSettings] = useState(false);
  const [openingLogFolder, setOpeningLogFolder] = useState(false);
  const [clearingLogs, setClearingLogs] = useState(false);
  const [validationError, setValidationError] = useState<string | null>(null);
  const savingRef = useRef(false);
  const loadingSettingsRef = useRef(false);
  const exportingRef = useRef(false);
  const importingRef = useRef(false);
  const openingLogFolderRef = useRef(false);
  const clearingLogsRef = useRef(false);
  const copyingExportRef = useRef(false);
  const downloadingExportRef = useRef(false);

  useEffect(() => {
    if (!isActive || !steamSelected) {
      setShowKey(false);
      setSteamKey("");
      setKeyError(null);
      return;
    }
    let current = true;
    setHasSavedKey(null);
    void api.hasSteamApiKey().then((saved) => {
      if (current) setHasSavedKey(saved);
    }).catch(() => {
      if (current) setKeyError(steam.errors.steamKeyUnavailable);
    });
    return () => { current = false; };
  }, [isActive, steamSelected, steam.errors.steamKeyUnavailable]);

  useEffect(() => {
    setDraft(draftFromSettings(settings));
    setValidationError(null);
  }, [
    settings.language,
    settings.httpProxy.customUrl,
    settings.httpProxy.mode,
    settings.httpTimeoutMs,
    settings.a2sTimeoutMs,
    settings.serverListSource,
    settings.steamCacheSeconds,
    settings.serverDetailsQueryMode,
    settings.serverDetailsDisplayMode,
    settings.logging.enabled,
    settings.logging.level,
  ]);

  // The sidebar theme shortcut must not discard unrelated, unsaved form edits.
  useEffect(() => {
    setDraft((current) => current.theme === settings.theme
      ? current
      : { ...current, theme: settings.theme });
  }, [settings.theme]);

  const validation = useMemo(() => {
    const errors: SettingsValidation["errors"] = {};
    const parsedValues = {} as Record<NumericDraftKey, number>;
    const numberLabel = (key: NumericDraftKey) => {
      switch (key) {
        case "httpTimeoutMs":
          return messages.settings.labels.httpTimeout;
        case "a2sTimeoutMs":
          return messages.settings.labels.a2sTimeout;
        case "steamCacheSeconds":
          return steam.cache;
      }
    };

    const buildNumberError = (
      label: string,
      reason: "integer" | "range",
      min: number,
      max: number,
    ) => {
      if (locale === "zh-CN") {
        return reason === "integer"
          ? `${label}必须是整数。`
          : `${label}必须在 ${min} 到 ${max} 之间。`;
      }

      return reason === "integer"
        ? `${label} must be a whole number.`
        : `${label} must be between ${min} and ${max}.`;
    };
    const buildProxyError = () =>
      locale === "zh-CN"
        ? "自定义代理地址必须是包含主机名的 http 或 https URL。"
        : "Custom proxy URL must be an http or https URL with a host.";

    for (const [key, rule] of Object.entries(NUMERIC_RULES) as Array<
      [NumericDraftKey, { min: number; max: number }]
    >) {
      const parsed = key === "steamCacheSeconds" && !steamSelected
        ? settings.steamCacheSeconds
        : Number(draft[key]);
      if (!Number.isInteger(parsed)) {
        errors[key] = buildNumberError(
          numberLabel(key),
          "integer",
          rule.min,
          rule.max,
        );
        continue;
      }

      if (parsed < rule.min || parsed > rule.max) {
        errors[key] = buildNumberError(
          numberLabel(key),
          "range",
          rule.min,
          rule.max,
        );
        continue;
      }

      parsedValues[key] = parsed;
    }

    const customProxyUrl = draft.customProxyUrl.trim();
    if (draft.proxyMode === "custom") {
      try {
        const parsedUrl = new URL(customProxyUrl);
        if (
          customProxyUrl.length === 0 ||
          (parsedUrl.protocol !== "http:" && parsedUrl.protocol !== "https:") ||
          parsedUrl.hostname.length === 0
        ) {
          errors.customProxyUrl = buildProxyError();
        }
      } catch {
        errors.customProxyUrl = buildProxyError();
      }
    }

    if (Object.keys(errors).length > 0) {
      return { settings: null, errors };
    }

    return {
      errors,
      settings: {
        ...settings,
        serverListSource: draft.serverListSource,
        steamCacheSeconds: parsedValues.steamCacheSeconds,
        httpTimeoutMs: parsedValues.httpTimeoutMs,
        a2sTimeoutMs: parsedValues.a2sTimeoutMs,
        serverDetailsQueryMode: draft.serverDetailsQueryMode,
        serverDetailsDisplayMode: draft.serverDetailsDisplayMode,
        httpProxy: {
          mode: draft.proxyMode,
          customUrl:
            draft.proxyMode === "custom" ? customProxyUrl : draft.customProxyUrl,
        },
        theme: draft.theme,
        language: draft.language,
        logging: {
          enabled: draft.loggingEnabled,
          level: draft.loggingLevel,
        },
      },
    } satisfies SettingsValidation;
  }, [draft, locale, messages.settings.labels, settings, steam.cache, steamSelected]);

  const updateDraft = <Key extends keyof SettingsDraft>(
    key: Key,
    value: SettingsDraft[Key],
  ) => {
    setDraft((current) => ({ ...current, [key]: value }));
    setValidationError(null);
  };

  const loadSettings = async () => {
    if (loadingSettingsRef.current) {
      return;
    }

    loadingSettingsRef.current = true;
    setLoadingSettings(true);
    try {
      const latest = await api.getSettings();
      replaceSettings(latest);
      setDraft(draftFromSettings(latest));
      setSteamKey("");
      setShowKey(false);
      setKeyError(null);
      setValidationError(null);
      setError(null);
      toast.success(messages.settings.loadSuccess);
    } catch (loadError) {
      const message = formatCommandError(loadError, messages.settings.loadFailed);
      setError(message);
      toast.error(message);
    } finally {
      loadingSettingsRef.current = false;
      setLoadingSettings(false);
    }
  };

  const validateSteamKey = () => {
    if (!steamSelected) return true;
    const key = steamKey.trim();
    const message = key
      ? (/^[0-9a-f]{32}$/i.test(key) ? null : steam.invalid)
      : (hasSavedKey === false ? steam.required : null);
    setKeyError(message);
    return !message;
  };

  const handleTestSteam = async () => {
    if (testing || !validateSteamKey()) return;
    if (!validation.settings) {
      toast.error(Object.values(validation.errors)[0] ?? messages.settings.invalidSettings);
      return;
    }
    setTesting(true);
    try {
      await api.testSteamConnection(validation.settings, steamKey.trim() || undefined);
      toast.success(steam.testOk);
    } catch (testError) {
      setKeyError(formatCommandError(testError, steam.testFailed, steam.errors));
    } finally {
      setTesting(false);
    }
  };

  const handleSave = async () => {
    if (savingRef.current) {
      return;
    }

    const nextSettings = validation.settings;
    if (!validateSteamKey()) return;
    if (!nextSettings) {
      const message =
        Object.values(validation.errors)[0] ?? messages.settings.invalidSettings;
      setValidationError(message);
      toast.error(message);
      return;
    }

    savingRef.current = true;
    setSaving(true);
    try {
      const newKey = steamSelected ? steamKey.trim() || undefined : undefined;
      await saveSettings(nextSettings, newKey);
      if (newKey) setHasSavedKey(true);
      setSteamKey("");
      setShowKey(false);
      toast.success(messages.settings.saveSuccess);
    } catch (saveError) {
      const message = formatCommandError(saveError, messages.settings.saveFailed, steam.errors);
      toast.error(message);
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  };

  const handleExport = async () => {
    if (exportingRef.current) {
      return;
    }

    exportingRef.current = true;
    setExporting(true);
    try {
      const payload = await api.exportData();
      const json = JSON.stringify(payload, null, 2);
      setExportJson(json);
      setExportDialogOpen(true);
      toast.success(messages.settings.exportPrepared);
    } catch (exportError) {
      const message = formatCommandError(exportError, messages.settings.exportFailed);
      toast.error(message);
    } finally {
      exportingRef.current = false;
      setExporting(false);
    }
  };

  const handleCopyExport = async () => {
    if (copyingExportRef.current) {
      return;
    }

    copyingExportRef.current = true;
    try {
      await navigator.clipboard.writeText(exportJson);
      toast.success(messages.settings.exportCopied);
    } catch {
      toast.error(messages.settings.exportCopyFailed);
    } finally {
      copyingExportRef.current = false;
    }
  };

  const handleDownloadExport = async () => {
    if (downloadingExportRef.current) {
      return;
    }

    downloadingExportRef.current = true;
    try {
      const path = await saveDialog({
        defaultPath: "l4d2-server-hub-backup.json",
        filters: [
          {
            name: "JSON",
            extensions: ["json"],
          },
        ],
      });

      if (!path) {
        return;
      }

      await api.writeExportFile(path, exportJson);
      toast.success(messages.settings.exportDownloaded);
    } catch (downloadError) {
      const message = formatCommandError(
        downloadError,
        messages.settings.exportDownloadFailed,
      );
      toast.error(message);
    } finally {
      downloadingExportRef.current = false;
    }
  };

  const handleImport = async () => {
    if (importingRef.current) {
      return;
    }

    if (!importReplaceConfirmed) {
      toast.error(messages.settings.importConfirmError);
      return;
    }

    let payload: BackupPayload;
    try {
      payload = JSON.parse(importJson) as BackupPayload;
    } catch {
      toast.error(messages.settings.importInvalidJson);
      return;
    }

    importingRef.current = true;
    setImporting(true);
    try {
      const imported = await api.importData(payload);
      replaceSettings(imported.settings);
      setDraft(draftFromSettings(imported.settings));
      setSteamKey("");
      setShowKey(false);
      setKeyError(null);
      setImportJson("");
      setImportReplaceConfirmed(false);
      setImportDialogOpen(false);
      toast.success(messages.settings.importCompleted);
    } catch (importError) {
      const message = formatCommandError(importError, messages.settings.importFailed);
      toast.error(message);
    } finally {
      importingRef.current = false;
      setImporting(false);
    }
  };

  const handleOpenLogFolder = async () => {
    if (openingLogFolderRef.current) {
      return;
    }

    openingLogFolderRef.current = true;
    setOpeningLogFolder(true);
    try {
      await api.openLogFolder();
    } catch (openError) {
      const message = formatCommandError(
        openError,
        messages.settings.openLogFolderFailed,
      );
      toast.error(message);
    } finally {
      openingLogFolderRef.current = false;
      setOpeningLogFolder(false);
    }
  };

  const handleClearLogFiles = async () => {
    if (clearingLogsRef.current) {
      return;
    }

    clearingLogsRef.current = true;
    setClearingLogs(true);
    try {
      const cleared = await api.clearLogFiles();
      toast.success(messages.settings.clearLogsSuccess(cleared));
    } catch (clearError) {
      const message = formatCommandError(
        clearError,
        messages.settings.clearLogsFailed,
      );
      toast.error(message);
    } finally {
      clearingLogsRef.current = false;
      setClearingLogs(false);
    }
  };

  return (
    <section className="page-layout">
      <div className="page-heading">
        <div className="page-title">
          <h2>{messages.settings.title}</h2>
        </div>
        <div className="page-actions">
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={!settingsLoaded || loadingSettings}
            onClick={() => void loadSettings()}
          >
            <RefreshCw
              data-icon="inline-start"
              className={loadingSettings ? "animate-spin" : undefined}
            />
            {loadingSettings ? messages.common.refreshing : messages.common.refresh}
          </Button>
          <Button type="button" size="sm" disabled={!settingsLoaded || saving || testing} onClick={() => void handleSave()}>
            <Save data-icon="inline-start" />
            {saving ? messages.common.saving : messages.common.save}
          </Button>
        </div>
      </div>

      <div className="utility-panel overflow-auto p-4">
        <div className="mx-auto flex max-w-4xl flex-col gap-4">
          <section className="rounded-lg border bg-background/40 p-4">
            <div className="mb-4 flex items-center gap-3">
              <div className="empty-state-icon">
                <Settings aria-hidden="true" />
              </div>
              <div>
                <h3 className="text-base font-semibold text-foreground">
                  {messages.settings.sectionTitle}
                </h3>
                <p className="text-sm text-muted-foreground">
                  {messages.settings.sectionDescription}
                </p>
              </div>
            </div>

            {!settingsLoaded ? (
              <div className="grid min-h-40 place-items-center text-sm text-muted-foreground">
                {messages.common.refreshing}...
              </div>
            ) : (
              <form
                className="grid gap-5 md:grid-cols-[220px_minmax(0,1fr)]"
                onSubmit={(event) => event.preventDefault()}
              >
                <div>
                  <label htmlFor="server-list-source" className="text-sm font-medium text-foreground">
                    {steam.source}
                  </label>
                  <p className="text-xs text-muted-foreground">
                    {steamSelected ? steam.directDescription : steam.thirdPartyDescription}
                  </p>
                </div>
                <Select
                  disabled={saving || testing}
                  value={draft.serverListSource}
                  onValueChange={(value) => updateDraft("serverListSource", value as ServerListSource)}
                >
                  <SelectTrigger id="server-list-source" className="w-56">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectGroup>
                      <SelectItem value="thirdParty">{steam.thirdParty}</SelectItem>
                      <SelectItem value="steam">Steam Web API</SelectItem>
                    </SelectGroup>
                  </SelectContent>
                </Select>

                {steamSelected ? (
                  <>
                    <div>
                      <label htmlFor="steam-key" className="text-sm font-medium text-foreground">
                        Steam Web API Key
                      </label>
                      <p id="steam-key-description" className="text-xs text-muted-foreground">
                        {steam.keyDescription}
                      </p>
                    </div>
                    <div className="flex min-w-0 flex-col gap-1.5">
                      <div className="relative w-56 max-w-full">
                        <Input
                          id="steam-key"
                          className="pr-9 [&::-ms-reveal]:hidden"
                          type={showKey ? "text" : "password"}
                          autoComplete="off"
                          autoCapitalize="none"
                          spellCheck={false}
                          aria-describedby="steam-key-description"
                          aria-invalid={!!keyError}
                          disabled={saving || testing}
                          placeholder={hasSavedKey ? steam.savedKey : steam.enterKey}
                          value={steamKey}
                          onChange={(event) => {
                            setSteamKey(event.target.value);
                            setKeyError(null);
                          }}
                        />
                        <Button
                          type="button"
                          size="icon-sm"
                          variant="ghost"
                          className="absolute top-1/2 right-1 -translate-y-1/2"
                          aria-label={showKey ? steam.hideKey : steam.showKey}
                          disabled={!steamKey}
                          onClick={() => setShowKey((shown) => !shown)}
                        >
                          {showKey ? <EyeOff /> : <Eye />}
                        </Button>
                      </div>
                      {keyError ? (
                        <p role="alert" className="text-xs text-destructive">{keyError}</p>
                      ) : null}
                      <div className="flex flex-wrap items-center gap-2">
                        <Button
                          type="button"
                          variant="outline"
                          size="sm"
                          disabled={testing || saving}
                          onClick={() => void handleTestSteam()}
                        >
                          {testing ? <RefreshCw className="animate-spin" /> : null}
                          {testing ? steam.testing : steam.test}
                        </Button>
                        <Button
                          type="button"
                          variant="link"
                          size="sm"
                          onClick={() => void api.openSteamKeyRegistration().catch(() => toast.error(steam.registerError))}
                        >
                          {steam.register}
                          <ExternalLink data-icon="inline-end" />
                        </Button>
                      </div>
                    </div>
                    <div>
                      <label htmlFor="steam-cache" className="text-sm font-medium text-foreground">
                        {steam.cache}
                      </label>
                      <p className="text-xs text-muted-foreground">{steam.cacheDescription}</p>
                    </div>
                    <div className="flex flex-col gap-1">
                      <Input
                        id="steam-cache"
                        className="w-56"
                        type="number"
                        min={NUMERIC_RULES.steamCacheSeconds.min}
                        max={NUMERIC_RULES.steamCacheSeconds.max}
                        value={draft.steamCacheSeconds}
                        onChange={(event) => updateDraft("steamCacheSeconds", event.target.value)}
                      />
                      {validation.errors.steamCacheSeconds ? (
                        <p className="text-xs text-destructive" role="alert">
                          {validation.errors.steamCacheSeconds}
                        </p>
                      ) : null}
                    </div>
                  </>
                ) : null}

                <div>
                  <label htmlFor="http-timeout" className="text-sm font-medium text-foreground">
                    {messages.settings.labels.httpTimeout}
                  </label>
                  <p className="text-xs text-muted-foreground">
                    {messages.settings.labels.httpTimeoutDescription}
                  </p>
                </div>
                <div className="flex flex-col gap-1">
                  <Input
                    id="http-timeout"
                    className="w-56"
                    type="number"
                    min={NUMERIC_RULES.httpTimeoutMs.min}
                    max={NUMERIC_RULES.httpTimeoutMs.max}
                    value={draft.httpTimeoutMs}
                    onChange={(event) => updateDraft("httpTimeoutMs", event.target.value)}
                  />
                  {validation.errors.httpTimeoutMs ? (
                    <p className="text-xs text-destructive" role="alert">
                      {validation.errors.httpTimeoutMs}
                    </p>
                  ) : null}
                </div>

                <div>
                  <label htmlFor="a2s-timeout" className="text-sm font-medium text-foreground">
                    {messages.settings.labels.a2sTimeout}
                  </label>
                  <p className="text-xs text-muted-foreground">
                    {messages.settings.labels.a2sTimeoutDescription}
                  </p>
                </div>
                <div className="flex flex-col gap-1">
                  <Input
                    id="a2s-timeout"
                    className="w-56"
                    type="number"
                    min={NUMERIC_RULES.a2sTimeoutMs.min}
                    max={NUMERIC_RULES.a2sTimeoutMs.max}
                    value={draft.a2sTimeoutMs}
                    onChange={(event) => updateDraft("a2sTimeoutMs", event.target.value)}
                  />
                  {validation.errors.a2sTimeoutMs ? (
                    <p className="text-xs text-destructive" role="alert">
                      {validation.errors.a2sTimeoutMs}
                    </p>
                  ) : null}
                </div>

                <div>
                  <label
                    htmlFor="details-query-mode"
                    className="text-sm font-medium text-foreground"
                  >
                    {messages.settings.labels.detailsQueryMode}
                  </label>
                  <p className="text-xs text-muted-foreground">
                    {steamSelected ? steam.details : messages.settings.labels.detailsQueryModeDescription}
                  </p>
                </div>
                <Select
                  disabled={steamSelected}
                  value={steamSelected ? "a2sUdp" : draft.serverDetailsQueryMode}
                  onValueChange={(value) =>
                    updateDraft(
                      "serverDetailsQueryMode",
                      value as ServerDetailsQueryMode,
                    )
                  }
                >
                  <SelectTrigger id="details-query-mode" className="w-56">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectGroup>
                      <SelectItem value="a2sUdp">
                        {messages.settings.options.detailsQueryA2sUdp}
                      </SelectItem>
                      <SelectItem value="http">
                        {messages.settings.options.detailsQueryHttp}
                      </SelectItem>
                    </SelectGroup>
                  </SelectContent>
                </Select>

                <div>
                  <label
                    htmlFor="details-display-mode"
                    className="text-sm font-medium text-foreground"
                  >
                    {messages.settings.labels.detailsDisplayMode}
                  </label>
                  <p className="text-xs text-muted-foreground">
                    {messages.settings.labels.detailsDisplayModeDescription}
                  </p>
                </div>
                <Select
                  value={draft.serverDetailsDisplayMode}
                  onValueChange={(value) =>
                    updateDraft(
                      "serverDetailsDisplayMode",
                      value as ServerDetailsDisplayMode,
                    )
                  }
                >
                  <SelectTrigger id="details-display-mode" className="w-56">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectGroup>
                      <SelectItem value="sidePanel">
                        {messages.settings.options.detailsDisplaySidePanel}
                      </SelectItem>
                      <SelectItem value="window">
                        {messages.settings.options.detailsDisplayWindow}
                      </SelectItem>
                    </SelectGroup>
                  </SelectContent>
                </Select>

                <div>
                  <label htmlFor="proxy-mode" className="text-sm font-medium text-foreground">
                    {messages.settings.labels.proxy}
                  </label>
                  <p className="text-xs text-muted-foreground">
                    {messages.settings.labels.proxyDescription}
                  </p>
                </div>
                <div className="flex flex-col gap-2">
                  <Select
                    value={draft.proxyMode}
                    onValueChange={(value) => updateDraft("proxyMode", value as HttpProxyMode)}
                  >
                    <SelectTrigger id="proxy-mode" className="w-56">
                      <SelectValue />
                    </SelectTrigger>
                    <SelectContent>
                      <SelectGroup>
                        <SelectItem value="none">
                          {messages.settings.options.proxyNone}
                        </SelectItem>
                        <SelectItem value="system">
                          {messages.settings.options.proxySystem}
                        </SelectItem>
                        <SelectItem value="custom">
                          {messages.settings.options.proxyCustom}
                        </SelectItem>
                      </SelectGroup>
                    </SelectContent>
                  </Select>
                  {draft.proxyMode === "custom" ? (
                    <div className="flex w-56 max-w-full flex-col gap-1">
                      <Input
                        id="custom-proxy-url"
                        type="url"
                        placeholder={messages.settings.placeholders.customProxyUrl}
                        value={draft.customProxyUrl}
                        onChange={(event) =>
                          updateDraft("customProxyUrl", event.target.value)
                        }
                        aria-invalid={validation.errors.customProxyUrl ? true : undefined}
                      />
                      {validation.errors.customProxyUrl ? (
                        <p className="text-xs text-destructive" role="alert">
                          {validation.errors.customProxyUrl}
                        </p>
                      ) : null}
                    </div>
                  ) : null}
                </div>

                <div>
                  <label htmlFor="theme" className="text-sm font-medium text-foreground">
                    {messages.settings.labels.theme}
                  </label>
                  <p className="text-xs text-muted-foreground">
                    {messages.settings.labels.themeDescription}
                  </p>
                </div>
                <Select
                  value={draft.theme}
                  onValueChange={(value) => updateDraft("theme", value as ThemePreference)}
                >
                  <SelectTrigger id="theme" className="w-56">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectGroup>
                      <SelectItem value="system">{messages.settings.options.themeSystem}</SelectItem>
                      <SelectItem value="light">{messages.settings.options.themeLight}</SelectItem>
                      <SelectItem value="dark">{messages.settings.options.themeDark}</SelectItem>
                    </SelectGroup>
                  </SelectContent>
                </Select>

                <div>
                  <label htmlFor="language" className="text-sm font-medium text-foreground">
                    {messages.settings.labels.language}
                  </label>
                  <p className="text-xs text-muted-foreground">
                    {messages.settings.labels.languageDescription}
                  </p>
                </div>
                <Select
                  value={draft.language}
                  onValueChange={(value) =>
                    updateDraft("language", value as LanguagePreference)
                  }
                >
                  <SelectTrigger id="language" className="w-56">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectGroup>
                      <SelectItem value="system">
                        {messages.settings.options.languageSystem}
                      </SelectItem>
                      <SelectItem value="en">
                        {messages.settings.options.languageEnglish}
                      </SelectItem>
                      <SelectItem value="zh-CN">
                        {messages.settings.options.languageChinese}
                      </SelectItem>
                    </SelectGroup>
                  </SelectContent>
                </Select>

                <div className="border-t pt-5 md:col-span-2">
                  <h3 className="text-base font-semibold text-foreground">
                    {messages.settings.loggingSectionTitle}
                  </h3>
                  <p className="text-sm text-muted-foreground">
                    {messages.settings.loggingSectionDescription}
                  </p>
                </div>

                <div>
                  <label htmlFor="logging-enabled" className="text-sm font-medium text-foreground">
                    {messages.settings.labels.loggingEnabled}
                  </label>
                  <p className="text-xs text-muted-foreground">
                    {messages.settings.labels.loggingEnabledDescription}
                  </p>
                </div>
                <label className="flex w-fit items-center gap-2 rounded-md border bg-background/60 px-3 py-2 text-sm">
                  <Checkbox
                    id="logging-enabled"
                    checked={draft.loggingEnabled}
                    onCheckedChange={(checked) =>
                      updateDraft("loggingEnabled", checked === true)
                    }
                  />
                  <span>
                    {draft.loggingEnabled ? messages.common.enabled : messages.common.disabled}
                  </span>
                </label>

                <div>
                  <label htmlFor="logging-level" className="text-sm font-medium text-foreground">
                    {messages.settings.labels.loggingLevel}
                  </label>
                  <p className="text-xs text-muted-foreground">
                    {messages.settings.labels.loggingLevelDescription}
                  </p>
                </div>
                <Select
                  value={draft.loggingLevel}
                  disabled={!draft.loggingEnabled}
                  onValueChange={(value) =>
                    updateDraft("loggingLevel", value as LogLevel)
                  }
                >
                  <SelectTrigger id="logging-level" className="w-56">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectGroup>
                      <SelectItem value="error">{messages.settings.options.logError}</SelectItem>
                      <SelectItem value="warn">{messages.settings.options.logWarn}</SelectItem>
                      <SelectItem value="info">{messages.settings.options.logInfo}</SelectItem>
                      <SelectItem value="debug">{messages.settings.options.logDebug}</SelectItem>
                      <SelectItem value="trace">{messages.settings.options.logTrace}</SelectItem>
                    </SelectGroup>
                  </SelectContent>
                </Select>

                <div className="md:col-start-2">
                  <div className="flex flex-wrap items-center gap-2">
                    <Button
                      type="button"
                      variant="outline"
                      onClick={() => void handleOpenLogFolder()}
                      disabled={openingLogFolder}
                    >
                      <FolderOpen data-icon="inline-start" />
                      {messages.settings.openLogFolder}
                    </Button>
                    <Button
                      type="button"
                      variant="outline"
                      onClick={() => void handleClearLogFiles()}
                      disabled={clearingLogs}
                    >
                      {clearingLogs ? (
                        <RefreshCw data-icon="inline-start" className="animate-spin" />
                      ) : (
                        <Trash2 data-icon="inline-start" />
                      )}
                      {clearingLogs
                        ? messages.settings.clearingLogs
                        : messages.settings.clearLogs}
                    </Button>
                  </div>
                </div>
              </form>
            )}

            {validationError ? (
              <p className="mt-4 text-sm text-destructive" role="alert">
                {validationError}
              </p>
            ) : null}
            {error ? (
              <p className="mt-2 text-sm text-destructive" role="alert">
                {error}
              </p>
            ) : null}
          </section>

          <section className="rounded-lg border bg-background/40 p-4">
            <div className="flex flex-wrap items-center gap-2">
              <Button
                type="button"
                variant="outline"
                onClick={() => void handleExport()}
                disabled={exporting}
              >
                <Download data-icon="inline-start" />
                {messages.common.exportData}
              </Button>
              <Button
                type="button"
                variant="outline"
                onClick={() => setImportDialogOpen(true)}
                disabled={importing}
              >
                <Upload data-icon="inline-start" />
                {messages.common.importData}
              </Button>
            </div>
          </section>
        </div>
      </div>

      <Dialog open={isActive && exportDialogOpen} onOpenChange={setExportDialogOpen}>
        <DialogContent className="max-h-[calc(100vh-2rem)] sm:max-w-3xl">
          <DialogHeader>
            <DialogTitle>{messages.settings.exportTitle}</DialogTitle>
            <DialogDescription>{messages.settings.exportDescription}</DialogDescription>
          </DialogHeader>
          <Textarea
            value={exportJson}
            readOnly
            className="h-[min(60vh,32rem)] min-h-0 resize-none overflow-auto font-mono text-xs [field-sizing:fixed]"
          />
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => void handleDownloadExport()}>
              <Download data-icon="inline-start" />
              {messages.settings.exportDownload}
            </Button>
            <Button type="button" onClick={() => void handleCopyExport()}>
              {messages.common.copy}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog
        open={isActive && importDialogOpen}
        onOpenChange={(open) => {
          setImportDialogOpen(open);
          if (!open) {
            setImportReplaceConfirmed(false);
          }
        }}
      >
        <DialogContent className="max-h-[calc(100vh-2rem)] sm:max-w-3xl">
          <DialogHeader>
            <DialogTitle>{messages.settings.importTitle}</DialogTitle>
            <DialogDescription>{messages.settings.importDescription}</DialogDescription>
          </DialogHeader>
          <Textarea
            value={importJson}
            className="h-[min(52vh,28rem)] min-h-0 resize-none overflow-auto font-mono text-xs [field-sizing:fixed]"
            placeholder={messages.settings.placeholders.importJson}
            onChange={(event) => {
              setImportJson(event.target.value);
              setImportReplaceConfirmed(false);
            }}
          />
          <label className="flex items-start gap-2 rounded-md border border-destructive/30 bg-destructive/5 p-3 text-sm">
            <Checkbox
              checked={importReplaceConfirmed}
              disabled={importing || !importJson.trim()}
              onCheckedChange={(checked) =>
                setImportReplaceConfirmed(checked === true)
              }
            />
            <span className="leading-5">{messages.settings.importConfirm}</span>
          </label>
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={importing}
              onClick={() => setImportDialogOpen(false)}
            >
              {messages.common.cancel}
            </Button>
            <Button
              type="button"
              disabled={importing || !importJson.trim() || !importReplaceConfirmed}
              onClick={() => void handleImport()}
            >
              {importing ? messages.common.saving : messages.common.importJson}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </section>
  );
}
