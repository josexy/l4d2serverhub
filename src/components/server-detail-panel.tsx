import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { startTransition, useEffect, useRef, useState, type RefObject } from "react";
import { Copy, ExternalLink, RefreshCw, Star, Users } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { ScrollArea } from "@/components/ui/scroll-area";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet";
import { toast } from "@/components/ui/toast";
import { useI18n } from "@/lib/app-preferences";
import { api, formatCommandError } from "@/lib/api";
import { getDisplayModeTags, MODE_TAG_CLASS_NAMES } from "@/lib/mode-tags";
import { cn } from "@/lib/utils";
import type {
  AutoRetryMode,
  ServerDetailTarget,
  ServerDetails,
  ServerPlayer,
  ServerSnapshot,
} from "@/lib/types";

const DETAIL_REFRESH_INTERVAL_MS = 10_000;
const AUTO_RETRY_MODES: AutoRetryMode[] = ["none", "remind", "autoJoin"];

type ServerDetailPanelProps = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
} & Omit<ServerDetailContentProps, "active" | "variant" | "sheetRef">;

export type ServerDetailContentProps = {
  active: boolean;
  variant?: "sheet" | "window";
  sheetRef?: RefObject<HTMLDivElement | null>;
  server: ServerDetailTarget | null;
  onConnect: (server: ServerSnapshot) => Promise<void> | void;
  onToggleFavorite: (server: ServerSnapshot) => Promise<void> | void;
  onUpdateServer: (server: ServerSnapshot) => void;
  connectPending: boolean;
  favoritePending: boolean;
  isFavorite: boolean;
};

function formatPing(pingMs: number | null, unknownLabel: string): string {
  return pingMs === null ? unknownLabel : `${pingMs} ms`;
}

function formatDuration(seconds: number): string {
  const totalSeconds =
    Number.isFinite(seconds) && seconds > 0 ? Math.floor(seconds) : 0;
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const remainder = totalSeconds % 60;
  const parts = [];

  if (hours > 0) {
    parts.push(`${hours}h`);
  }
  if (minutes > 0) {
    parts.push(`${minutes}m`);
  }
  if (remainder > 0 || parts.length === 0) {
    parts.push(`${remainder}s`);
  }

  return parts.join("");
}

function DetailRow({ label, value }: { label: string; value: string }) {
  return (
    <div className="grid grid-cols-[88px_minmax(0,1fr)] gap-2 text-sm">
      <dt className="text-muted-foreground">{label}</dt>
      <dd className="min-w-0 truncate font-medium">{value}</dd>
    </div>
  );
}

function ServerModeTags({
  tags,
  modeLabels,
}: {
  tags: string[];
  modeLabels: Record<string, string>;
}) {
  const displayTags = getDisplayModeTags(tags);

  return (
    <div className="flex flex-wrap gap-1">
      {displayTags.map((tag) => (
        <Badge
          key={tag}
          variant="outline"
          className={cn("max-w-28 truncate", MODE_TAG_CLASS_NAMES[tag])}
        >
          {modeLabels[tag] ?? tag}
        </Badge>
      ))}
    </div>
  );
}

function fallbackCopyText(value: string): boolean {
  if (typeof document === "undefined" || !document.body) {
    return false;
  }

  const textarea = document.createElement("textarea");
  textarea.value = value;
  textarea.setAttribute("readonly", "");
  textarea.style.position = "fixed";
  textarea.style.left = "-9999px";
  textarea.style.top = "0";
  document.body.appendChild(textarea);
  textarea.select();

  try {
    return document.execCommand("copy");
  } finally {
    document.body.removeChild(textarea);
  }
}

function PlayerList({
  players,
  emptyLabel,
  nameLabel,
  scoreLabel,
  durationLabel,
}: {
  players: ServerPlayer[];
  emptyLabel: string;
  nameLabel: string;
  scoreLabel: string;
  durationLabel: string;
}) {
  if (players.length === 0) {
    return <p className="text-sm text-muted-foreground">{emptyLabel}</p>;
  }

  return (
    <div className="flex flex-col gap-1">
      <div className="grid grid-cols-[minmax(0,1fr)_64px_72px] gap-2 px-2 text-xs font-medium text-muted-foreground">
        <span>{nameLabel}</span>
        <span className="text-right">{scoreLabel}</span>
        <span className="text-right">{durationLabel}</span>
      </div>
      {players.map((player, index) => (
        <div
          key={`${player.name}-${index}`}
          className="grid grid-cols-[minmax(0,1fr)_64px_72px] gap-2 rounded-md border px-2 py-1.5 text-sm"
        >
          <span className="truncate font-medium">{player.name}</span>
          <span className="text-right tabular-nums text-muted-foreground">
            {player.score}
          </span>
          <span className="text-right tabular-nums text-muted-foreground">
            {player.durationFormatted || formatDuration(player.durationSec)}
          </span>
        </div>
      ))}
    </div>
  );
}

function createPlaceholderPlayers(
  count: number,
  getName: (index: number) => string,
): ServerPlayer[] {
  return Array.from({ length: count }, (_, index) => ({
    name: getName(index + 1),
    score: 0,
    durationSec: 0,
    durationFormatted: "0s",
  }));
}

function hasAvailablePlayerSlot(details: ServerDetails): boolean {
  return (
    details.snapshot.maxPlayers > 0 &&
    !details.snapshot.lastQueryError &&
    details.players.length < details.snapshot.maxPlayers
  );
}

async function focusCurrentWindow() {
  const currentWindow = getCurrentWebviewWindow();
  await currentWindow.show();
  await currentWindow.unminimize();
  await currentWindow.setFocus();
}

export function ServerDetailContent({
  active,
  variant = "window",
  sheetRef,
  server,
  onConnect,
  onToggleFavorite,
  onUpdateServer,
  connectPending,
  favoritePending,
  isFavorite,
}: ServerDetailContentProps) {
  const { messages } = useI18n();
  const activeAddressRef = useRef<string | null>(null);
  const requestIdRef = useRef(0);
  const refreshInFlightRef = useRef(false);
  const autoRetryModeRef = useRef<AutoRetryMode>("none");
  const refreshDetailsRef = useRef<
    (options: { showToast: boolean; checkAutoRetry: boolean }) => Promise<void>
  >(async () => {});
  const runAutoRetryRef = useRef<
    (details: ServerDetails, mode?: AutoRetryMode) => Promise<void>
  >(async () => {});
  const [rawDetails, setRawDetails] = useState<ServerDetails | null>(null);
  const [loading, setLoading] = useState(active && Boolean(server?.address));
  const [error, setError] = useState<string | null>(null);
  const [autoRetryMode, setAutoRetryMode] = useState<AutoRetryMode>("none");

  useEffect(() => {
    autoRetryModeRef.current = autoRetryMode;
  }, [autoRetryMode]);

  const savedSnapshot =
    server && "name" in server ? server : server?.fallbackSnapshot;
  const fallbackName =
    server && "fallbackName" in server ? server.fallbackName : savedSnapshot?.name;
  const snapshot = rawDetails?.snapshot ?? savedSnapshot;
  const title =
    snapshot?.name || fallbackName || server?.address || messages.serverDetail.titleFallback;
  const address =
    snapshot?.address ?? server?.address ?? messages.serverDetail.descriptionFallback;
  const { metadataLabels, playerColumns } = messages.serverDetail;
  const displayPlayers =
    rawDetails && rawDetails.players.length === 0 && rawDetails.snapshot.players > 0
      ? createPlaceholderPlayers(
          rawDetails.snapshot.players,
          messages.serverDetail.placeholderPlayerName,
        )
      : rawDetails?.players ?? [];

  const runAutoRetry = async (
    details: ServerDetails,
    mode = autoRetryModeRef.current,
  ) => {
    if (mode === "none" || !hasAvailablePlayerSlot(details)) {
      return;
    }

    const serverLabel = details.snapshot.name.trim() || details.snapshot.address;
    if (mode === "remind") {
      try {
        await focusCurrentWindow();
      } catch {
        // Ignore focus failures and still surface the reminder.
      }
      toast.info(messages.serverDetail.autoRetry.toasts.remind(serverLabel));
      return;
    }

    if (connectPending) {
      return;
    }

    autoRetryModeRef.current = "none";
    setAutoRetryMode("none");
    toast.info(messages.serverDetail.autoRetry.toasts.autoJoin(serverLabel));
    await Promise.resolve(onConnect(details.snapshot));
  };
  runAutoRetryRef.current = runAutoRetry;

  const refreshDetails = async ({
    showToast,
    checkAutoRetry,
  }: {
    showToast: boolean;
    checkAutoRetry: boolean;
  }) => {
    if (!active || !server?.address) {
      setError(messages.serverDetail.snapshotUnavailable);
      return;
    }

    if (refreshInFlightRef.current) {
      return;
    }

    const requestAddress = server.address;
    const requestId = requestIdRef.current + 1;
    requestIdRef.current = requestId;
    activeAddressRef.current = requestAddress;
    refreshInFlightRef.current = true;
    setLoading(true);
    setError(null);

    try {
      const nextDetails = await api.getServerDetails({
        address: requestAddress,
        queryPort: savedSnapshot?.queryPort,
        serverId: server.serverId,
        fallbackName,
      });

      // Fetch during the slide, but keep player layout and snapshot writes out of it.
      const sheet = sheetRef?.current;
      if (sheet?.dataset.state === "open" && !rawDetails) {
        const animations = sheet.getAnimations?.() ?? [];
        await Promise.allSettled(
          animations
            .filter((animation) => animation.playState === "running")
            .map((animation) => animation.finished),
        );
      }

      if (
        activeAddressRef.current !== requestAddress ||
        requestIdRef.current !== requestId
      ) {
        return;
      }

      startTransition(() => {
        setRawDetails(nextDetails);
        onUpdateServer(nextDetails.snapshot);
      });

      if (checkAutoRetry) {
        await runAutoRetryRef.current(nextDetails);
      }
    } catch (loadError) {
      if (
        activeAddressRef.current !== requestAddress ||
        requestIdRef.current !== requestId
      ) {
        return;
      }

      const message = formatCommandError(
        loadError,
        messages.serverDetail.snapshotUnavailable,
      );
      setError(message);
      if (savedSnapshot) {
        onUpdateServer({ ...savedSnapshot, lastQueryError: message });
      }
      if (showToast) {
        toast.error(message);
      }
    } finally {
      if (
        activeAddressRef.current === requestAddress &&
        requestIdRef.current === requestId
      ) {
        refreshInFlightRef.current = false;
        startTransition(() => setLoading(false));
      }
    }
  };
  refreshDetailsRef.current = refreshDetails;

  const handleRefresh = () => {
    void refreshDetails({ showToast: true, checkAutoRetry: true });
  };

  useEffect(() => {
    if (!active || !server?.address) {
      return;
    }

    autoRetryModeRef.current = "none";
    setRawDetails(null);
    setLoading(true);
    setError(null);
    setAutoRetryMode("none");

    const refresh = () => {
      void refreshDetailsRef.current({
        showToast: false,
        checkAutoRetry: true,
      });
    };

    // A cancelled mount (including Strict Mode's first pass) must not issue a query.
    const frameId = window.requestAnimationFrame(refresh);
    const intervalId = window.setInterval(refresh, DETAIL_REFRESH_INTERVAL_MS);

    return () => {
      window.cancelAnimationFrame(frameId);
      window.clearInterval(intervalId);
      activeAddressRef.current = null;
      requestIdRef.current += 1;
      refreshInFlightRef.current = false;
    };
  }, [active, server?.address]);

  const handleAutoRetryModeChange = (nextMode: AutoRetryMode) => {
    autoRetryModeRef.current = nextMode;
    setAutoRetryMode(nextMode);
    if (nextMode !== "none" && rawDetails) {
      void runAutoRetryRef.current(rawDetails, nextMode);
    }
  };

  const handleConnect = () => {
    if (!snapshot) {
      return;
    }

    autoRetryModeRef.current = "none";
    setAutoRetryMode("none");
    void onConnect(snapshot);
  };

  const copyAddress = async () => {
    if (!snapshot) {
      return;
    }

    try {
      if (typeof navigator !== "undefined" && navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(snapshot.address);
      } else if (!fallbackCopyText(snapshot.address)) {
        throw new Error(messages.serverDetail.copyFailed);
      }
      toast.success(messages.serverDetail.copySuccess);
    } catch (copyError) {
      if (fallbackCopyText(snapshot.address)) {
        toast.success(messages.serverDetail.copySuccess);
        return;
      }

      const message = formatCommandError(copyError, messages.serverDetail.copyFailed);
      toast.error(message);
    }
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      {variant === "sheet" ? (
        <SheetHeader className="shrink-0 pr-12">
          <SheetTitle className="truncate">{title}</SheetTitle>
          <SheetDescription className="truncate">{address}</SheetDescription>
        </SheetHeader>
      ) : (
        <header className="flex shrink-0 flex-col gap-1 px-4 py-4">
          <h1 className="truncate text-base font-semibold text-foreground">
            {title}
          </h1>
          <p className="truncate text-sm text-muted-foreground">
            {address}
          </p>
        </header>
      )}

      {snapshot ? (
        <>
          <div className="flex shrink-0 flex-wrap gap-2 border-b px-4 pb-4">
            <Button
              type="button"
              size="sm"
              disabled={connectPending}
              onClick={handleConnect}
            >
              {connectPending ? (
                <RefreshCw data-icon="inline-start" />
              ) : (
                <ExternalLink data-icon="inline-start" />
              )}
              {messages.serverDetail.connect}
            </Button>
            <Button
              type="button"
              size="sm"
              variant="secondary"
              disabled={favoritePending}
              onClick={() => void onToggleFavorite(snapshot)}
            >
              {favoritePending ? (
                <RefreshCw data-icon="inline-start" />
              ) : (
                <Star
                  data-icon="inline-start"
                  className={cn(isFavorite && "fill-current")}
                />
              )}
              {isFavorite
                ? messages.serverDetail.removeFavorite
                : messages.serverDetail.addFavorite}
            </Button>
            <Button
              type="button"
              size="sm"
              variant="outline"
              onClick={copyAddress}
            >
              <Copy data-icon="inline-start" />
              {messages.serverDetail.copyAddress}
            </Button>
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={loading || !server?.address}
              onClick={handleRefresh}
            >
              <RefreshCw data-icon="inline-start" />
              {messages.common.refresh}
            </Button>
          </div>

          <ScrollArea className="h-0 min-h-0 flex-1 px-4 py-4">
            <div className="flex flex-col gap-5 pb-2">
              <section className="flex flex-col gap-2">
                <h3 className="text-sm font-semibold">
                  {messages.serverDetail.snapshotSection}
                </h3>
                <dl className="flex flex-col gap-1.5 rounded-lg border p-3">
                  <DetailRow
                    label={messages.serverDetail.labels.map}
                    value={snapshot.map || "-"}
                  />
                  <DetailRow
                    label={messages.serverDetail.labels.players}
                    value={`${snapshot.players}/${snapshot.maxPlayers} (${messages.serverDetail.values.bots(snapshot.bots)})`}
                  />
                  <DetailRow
                    label={messages.serverDetail.labels.ping}
                    value={formatPing(snapshot.pingMs, messages.serverDetail.pingUnknown)}
                  />
                  <DetailRow
                    label={messages.serverDetail.labels.vac}
                    value={
                      snapshot.vacSecured
                        ? messages.serverDetail.values.vacSecured
                        : messages.serverDetail.values.vacUnsecured
                    }
                  />
                  {snapshot.gameDescription ? (
                    <DetailRow
                      label={metadataLabels.game}
                      value={snapshot.gameDescription}
                    />
                  ) : null}
                  {snapshot.serverType ? (
                    <DetailRow
                      label={metadataLabels.serverType}
                      value={snapshot.serverType}
                    />
                  ) : null}
                  {snapshot.environment ? (
                    <DetailRow
                      label={metadataLabels.environment}
                      value={snapshot.environment}
                    />
                  ) : null}
                  {snapshot.version ? (
                    <DetailRow
                      label={metadataLabels.version}
                      value={snapshot.version}
                    />
                  ) : null}
                </dl>

                <ServerModeTags
                  tags={snapshot.modeTags}
                  modeLabels={messages.serverDetail.modeLabels}
                />

                {snapshot.lastQueryError ? (
                  <p className="rounded-lg border border-destructive/40 p-2 text-sm text-destructive">
                    {snapshot.lastQueryError}
                  </p>
                ) : null}
              </section>

              <section className="flex flex-col gap-2">
                <div className="flex items-center justify-between gap-2">
                  <h3 className="text-sm font-semibold">
                    {messages.serverDetail.playersSection} ({displayPlayers.length})
                  </h3>
                  {loading ? (
                    <span className="inline-flex items-center gap-1 text-xs text-muted-foreground">
                      <RefreshCw className="size-3.5 animate-spin" />
                      {messages.common.refreshing}
                    </span>
                  ) : (
                    <Users className="size-4 text-muted-foreground" />
                  )}
                </div>
                {error ? (
                  <p className="text-sm text-destructive">{error}</p>
                ) : loading && !rawDetails ? null : (
                  <PlayerList
                    players={displayPlayers}
                    emptyLabel={messages.serverDetail.noPlayers}
                    nameLabel={playerColumns.name}
                    scoreLabel={playerColumns.score}
                    durationLabel={playerColumns.duration}
                  />
                )}
              </section>
            </div>
          </ScrollArea>
          <section className="flex shrink-0 items-center justify-between gap-3 border-t bg-background px-4 py-4">
            <h3 className="text-sm font-semibold">
              {messages.serverDetail.autoRetry.label}
            </h3>
            <Select
              value={autoRetryMode}
              onValueChange={(value) =>
                handleAutoRetryModeChange(value as AutoRetryMode)
              }
            >
              <SelectTrigger
                size="sm"
                className="w-36 shrink-0"
                aria-label={messages.serverDetail.autoRetry.label}
              >
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectGroup>
                  {AUTO_RETRY_MODES.map((mode) => (
                    <SelectItem key={mode} value={mode}>
                      {messages.serverDetail.autoRetry.options[mode]}
                    </SelectItem>
                  ))}
                </SelectGroup>
              </SelectContent>
            </Select>
          </section>
        </>
      ) : server?.address ? (
        <div
          className="flex items-center gap-2 px-4 text-sm text-muted-foreground"
          role="status"
        >
          {error ? (
            <>
              <span className="text-destructive">{error}</span>
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={loading}
                onClick={handleRefresh}
              >
                <RefreshCw />
                {messages.common.refresh}
              </Button>
            </>
          ) : (
            <>
              <RefreshCw className="size-4 animate-spin" />
              {messages.common.refreshing}
            </>
          )}
        </div>
      ) : (
        <div className="px-4 text-sm text-muted-foreground">{messages.serverDetail.empty}</div>
      )}
    </div>
  );
}

export function ServerDetailPanel({
  open,
  server,
  onOpenChange,
  onConnect,
  onToggleFavorite,
  onUpdateServer,
  connectPending,
  favoritePending,
  isFavorite,
}: ServerDetailPanelProps) {
  const sheetRef = useRef<HTMLDivElement>(null);

  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent
        ref={sheetRef}
        className="w-[560px] gap-0 overflow-hidden sm:max-w-[560px]"
      >
        <ServerDetailContent
          active={open}
          variant="sheet"
          sheetRef={sheetRef}
          server={server}
          onConnect={onConnect}
          onToggleFavorite={onToggleFavorite}
          onUpdateServer={onUpdateServer}
          connectPending={connectPending}
          favoritePending={favoritePending}
          isFavorite={isFavorite}
        />
      </SheetContent>
    </Sheet>
  );
}
