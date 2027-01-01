/** Subscribes to global Tauri progress/lifecycle events and derives active TaskProgressDock items. */
import { useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  FASyncStatus,
  MaintenanceProgress,
  PoolInfo,
  PoolSyncProgress,
  TwitterSyncStatus,
  UpdateDownloadProgress,
  ZipExportProgress,
} from "../types";
import type { ActiveProgressTask } from "../components/TaskProgressDock";

export function useBackendEvents(opts: {
  safeMode: boolean;
  poolsRef: React.MutableRefObject<PoolInfo[]>;
  setPools: React.Dispatch<React.SetStateAction<PoolInfo[]>>;
  setZipProgress: React.Dispatch<React.SetStateAction<ZipExportProgress | null>>;
  setAutoPoolProgress: React.Dispatch<React.SetStateAction<PoolSyncProgress | null>>;
  setPendingCloseTasks: React.Dispatch<React.SetStateAction<string[] | null>>;
  setThumbBackfillProgress: React.Dispatch<React.SetStateAction<MaintenanceProgress | null>>;
  setHealthRepairProgress: React.Dispatch<React.SetStateAction<MaintenanceProgress | null>>;
  reloadLibrary: () => Promise<void>;
}) {
  const {
    safeMode,
    poolsRef,
    setPools,
    setZipProgress,
    setAutoPoolProgress,
    setPendingCloseTasks,
    setThumbBackfillProgress,
    setHealthRepairProgress,
    reloadLibrary,
  } = opts;

  const safeModeRef = useRef(safeMode);
  safeModeRef.current = safeMode;
  const prevHealthRepairRunningRef = useRef(false);
  const reloadRef = useRef(reloadLibrary);
  reloadRef.current = reloadLibrary;

  useEffect(() => {
    let active = true;
    const unlisteners: (() => void)[] = [];
    const sub = <T,>(event: string, cb: (payload: T) => void) => {
      listen<T>(event, (e) => {
        if (active) cb(e.payload);
      })
        .then((fn) => {
          if (active) unlisteners.push(fn);
          else fn();
        })
        .catch(() => {});
    };

    sub<ZipExportProgress>("zip-export-progress", setZipProgress);
    sub<PoolSyncProgress>("pool-sync-progress", (p) => setAutoPoolProgress(p.running ? p : null));
    sub<PoolInfo[]>("pools-updated", () => {
      invoke<PoolInfo[]>("load_pools_cache", { safeMode: safeModeRef.current })
        .then((p) => {
          if (active && Array.isArray(p)) {
            poolsRef.current = p;
            setPools(p);
          }
        })
        .catch(() => {});
    });
    sub<string[]>("app-close-requested", (p) => {
      if (Array.isArray(p) && p.length > 0) setPendingCloseTasks(p);
    });
    sub<MaintenanceProgress>("thumb-backfill-progress", setThumbBackfillProgress);
    sub<MaintenanceProgress>("health-repair-progress", (p) => {
      const wasRunning = prevHealthRepairRunningRef.current;
      prevHealthRepairRunningRef.current = p.running;
      setHealthRepairProgress(p);
      if (wasRunning && !p.running) reloadRef.current();
    });

    return () => {
      active = false;
      unlisteners.forEach((fn) => fn());
    };
  }, [
    poolsRef,
    setPools,
    setZipProgress,
    setAutoPoolProgress,
    setPendingCloseTasks,
    setThumbBackfillProgress,
    setHealthRepairProgress,
  ]);
}

export function buildActiveDockTasks(opts: {
  hideInFullscreen: boolean;
  exportingZip: boolean;
  zipProgress: ZipExportProgress | null;
  autoPoolProgress: PoolSyncProgress | null;
  downloadingUpdate: boolean;
  updateDownloadProgress: UpdateDownloadProgress | null;
  thumbBackfillProgress: MaintenanceProgress | null;
  healthRepairProgress: MaintenanceProgress | null;
  faStatus: FASyncStatus | null;
  focusFaWindow: () => Promise<void>;
  twitterStatus: TwitterSyncStatus | null;
  focusTwitterWindow: () => Promise<void>;
}): ActiveProgressTask[] {
  if (opts.hideInFullscreen) return [];
  return [
    opts.exportingZip && opts.zipProgress
      ? {
          id: "zip-export",
          kind: "zip" as const,
          title: "Exporting ZIP",
          current: opts.zipProgress.current,
          total: opts.zipProgress.total,
          detail: opts.zipProgress.filename,
        }
      : null,
    opts.autoPoolProgress?.running
      ? {
          id: "comic-auto-sync",
          kind: "comics" as const,
          title: "Syncing Comics",
          current: opts.autoPoolProgress.current,
          total: opts.autoPoolProgress.total,
          detail: opts.autoPoolProgress.message,
        }
      : null,
    opts.downloadingUpdate && opts.updateDownloadProgress
      ? {
          id: "app-update",
          kind: "update" as const,
          title: "Downloading Update",
          current: opts.updateDownloadProgress.downloaded_bytes,
          total: opts.updateDownloadProgress.total_bytes,
          progressLabel:
            opts.updateDownloadProgress.total_bytes > 0
              ? `${(opts.updateDownloadProgress.downloaded_bytes / (1024 * 1024)).toFixed(1)} / ${(opts.updateDownloadProgress.total_bytes / (1024 * 1024)).toFixed(1)} MB`
              : `${(opts.updateDownloadProgress.downloaded_bytes / (1024 * 1024)).toFixed(1)} MB`,
          detail: opts.updateDownloadProgress.filename,
        }
      : null,
    opts.thumbBackfillProgress?.running
      ? {
          id: "thumb-backfill",
          kind: "thumbs" as const,
          title: "Generating Thumbnails",
          current: opts.thumbBackfillProgress.current,
          total: opts.thumbBackfillProgress.total,
          detail: opts.thumbBackfillProgress.message,
        }
      : null,
    opts.healthRepairProgress?.running
      ? {
          id: "health-repair",
          kind: "update" as const,
          title: "Repairing Library",
          current: opts.healthRepairProgress.current,
          total: opts.healthRepairProgress.total,
          detail: opts.healthRepairProgress.message,
        }
      : null,
    opts.faStatus?.running
      ? {
          id: "fa-sync",
          kind: "update" as const,
          title: opts.faStatus.needs_user_action
            ? "FurAffinity — Action Needed"
            : (opts.faStatus.total_to_fetch ?? 0) > 0
            ? "Downloading FurAffinity"
            : "Scanning FurAffinity",
          current: (opts.faStatus.total_to_fetch ?? 0) > 0 ? (opts.faStatus.processed ?? 0) : 0,
          total: opts.faStatus.total_to_fetch ?? 0,
          progressLabel:
            (opts.faStatus.total_to_fetch ?? 0) > 0
              ? undefined
              : (opts.faStatus.pages_scanned ?? 0) > 0
              ? `Page ${opts.faStatus.pages_scanned}`
              : "Starting…",
          detail: opts.faStatus.current_message,
          highlight: !!opts.faStatus.needs_user_action,
          actionLabel: opts.faStatus.needs_user_action ? "Focus FurAffinity Window" : undefined,
          onAction: opts.faStatus.needs_user_action ? opts.focusFaWindow : undefined,
        }
      : null,
    opts.twitterStatus?.running
      ? {
          id: "twitter-sync",
          kind: "update" as const,
          title: opts.twitterStatus.needs_user_action
            ? "Twitter / X — Action Needed"
            : "Syncing Twitter / X",
          current: 0,
          total: 0,
          progressLabel: opts.twitterStatus.imported > 0 ? `${opts.twitterStatus.imported} imported` : "Scanning…",
          detail: opts.twitterStatus.current_message,
          highlight: !!opts.twitterStatus.needs_user_action,
          actionLabel: opts.twitterStatus.needs_user_action ? "Focus Twitter / X Window" : undefined,
          onAction: opts.twitterStatus.needs_user_action ? opts.focusTwitterWindow : undefined,
        }
      : null,
  ].filter(Boolean) as ActiveProgressTask[];
}
