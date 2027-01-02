/** Settings → Maintenance tab: sync triggers, sequential maintenance queue, thumbnail backfill, and health check. */
import { useEffect, useState, useCallback, useRef } from "react";
import {
  Database, RefreshCw, Trash2, Loader2, Search, Star, Download,
  CheckCircle2, Image as ImageIcon, Activity, AlertTriangle, HardDrive,
} from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  E621CredInfo, SyncStatus, FASyncStatus, TwitterSyncStatus,
  MaintenanceProgress, DeletedPostInfo, LibraryHealthReport,
  MaintenanceQueueSnapshot,
} from "../../types";
import { formatETA } from "../../helpers";

export interface MaintenanceSettingsTabProps {
  safeMode: boolean;
  devToolsEnabled: boolean;
  e621CredInfo: E621CredInfo;
  faCredsSet: boolean;
  twitterCredsSet: boolean;
  syncMaxNew: string;
  setSyncMaxNew: (v: string) => void;
  syncFullMode: boolean;
  setSyncFullMode: (v: boolean) => void;
  syncStatus: SyncStatus | null;
  faLimit: string;
  setFaLimit: (v: string) => void;
  faFullMode: boolean;
  setFaFullMode: (v: boolean) => void;
  faStatus: FASyncStatus | null;
  focusFaWindow: () => Promise<void>;
  twitterLimit: string;
  setTwitterLimit: (v: string) => void;
  twitterFullMode: boolean;
  setTwitterFullMode: (v: boolean) => void;
  twitterStatus: TwitterSyncStatus | null;
  focusTwitterWindow: () => Promise<void>;
  deletedCheckStatus: MaintenanceProgress | null;
  metaUpdateStatus: MaintenanceProgress | null;
  faUpgradeStatus: MaintenanceProgress | null;
  deletedResults: DeletedPostInfo[];
  unfavoritingDeleted: boolean;
  unfavoriteProgress: { current: number; total: number };
  startSync: () => Promise<void>;
  cancelSync: () => Promise<void>;
  loadUnavailable: () => Promise<void>;
  startFaSync: () => Promise<void>;
  cancelFaSync: () => Promise<void>;
  startTwitterSync: () => Promise<void>;
  cancelTwitterSync: () => Promise<void>;
  startDeletedCheck: () => Promise<void>;
  startMetadataUpdate: () => Promise<void>;
  startFaUpgrade: () => Promise<void>;
  cancelDeletedCheck: () => Promise<void>;
  cancelMetadataUpdate: () => Promise<void>;
  cancelFaUpgrade: () => Promise<void>;
  unfavoriteDeletedPosts: () => Promise<void>;
  thumbBackfillStatus: MaintenanceProgress | null;
  setThumbBackfillStatus: (v: MaintenanceProgress | null) => void;
  healthRepairStatus: MaintenanceProgress | null;
  setHealthRepairStatus: (v: MaintenanceProgress | null) => void;
  setConfirmModal: (v: unknown) => void;
  onOpenAccounts?: () => void;
  toast: (msg: string, type: "info" | "error" | "success") => void;
}

export function MaintenanceSettingsTab({
  safeMode, e621CredInfo, faCredsSet, twitterCredsSet,
  syncMaxNew, setSyncMaxNew, syncFullMode, setSyncFullMode, syncStatus,
  faLimit, setFaLimit, faFullMode, setFaFullMode, faStatus, focusFaWindow,
  twitterLimit, setTwitterLimit, twitterFullMode, setTwitterFullMode, twitterStatus, focusTwitterWindow,
  deletedCheckStatus, metaUpdateStatus, faUpgradeStatus,
  deletedResults, unfavoritingDeleted, unfavoriteProgress,
  startSync, cancelSync, loadUnavailable,
  startFaSync, cancelFaSync, startTwitterSync, cancelTwitterSync,
  startDeletedCheck, startMetadataUpdate, startFaUpgrade,
  cancelDeletedCheck, cancelMetadataUpdate, cancelFaUpgrade,
  unfavoriteDeletedPosts,
  thumbBackfillStatus, setThumbBackfillStatus,
  healthRepairStatus, setHealthRepairStatus,
  setConfirmModal, onOpenAccounts, toast,
}: MaintenanceSettingsTabProps) {
  const [healthReport, setHealthReport] = useState<LibraryHealthReport | null>(null);
  const [runningHealth, setRunningHealth] = useState(false);
  const [optimizingDb, setOptimizingDb] = useState(false);
  const [clearingCache, setClearingCache] = useState(false);
  const [removingMissing, setRemovingMissing] = useState(false);
  const [maintQueue, setMaintQueue] = useState<MaintenanceQueueSnapshot>({ active: null, queued: [] });
  const prevRepairRunningRef = useRef(false);

  useEffect(() => {
    let active = true;
    invoke<MaintenanceQueueSnapshot>("maintenance_queue_status")
      .then((snap) => { if (active) setMaintQueue(snap); })
      .catch(() => {});
    const unlistenPromise = listen<MaintenanceQueueSnapshot>("maintenance-queue-changed", (ev) => {
      if (active) setMaintQueue(ev.payload);
    });
    return () => {
      active = false;
      unlistenPromise.then((u) => u()).catch(() => {});
    };
  }, []);

  const cancelQueuedJob = useCallback(async (jobId: number) => {
    try {
      await invoke("maintenance_cancel_queued", { jobId });
    } catch (e) {
      toast("Failed to cancel queued task: " + String(e), "error");
    }
  }, [toast]);

  const startRepairMissing = useCallback(async () => {
    try {
      await invoke("maintenance_start_repair_missing");
      setHealthRepairStatus({ running: true, current: 0, total: 0, message: "Scanning for missing files..." });
    } catch (e) {
      toast("Failed to start missing-file repair: " + String(e), "error");
    }
  }, [setHealthRepairStatus, toast]);

  const startOrphanImport = useCallback(async () => {
    try {
      await invoke("maintenance_start_orphan_import");
      setHealthRepairStatus({ running: true, current: 0, total: 0, message: "Scanning media/ for orphaned files..." });
    } catch (e) {
      toast("Failed to start orphan match & import: " + String(e), "error");
    }
  }, [setHealthRepairStatus, toast]);

  const cancelHealthRepair = useCallback(async () => {
    try { await invoke("maintenance_cancel_health_repair"); } catch (e) { console.error(e); }
  }, []);

  const startThumbBackfill = useCallback(async () => {
    try {
      await invoke("maintenance_start_thumb_backfill");
      setThumbBackfillStatus({ running: true, current: 0, total: 0, message: "Scanning library for missing thumbnails..." });
    } catch (e) {
      toast("Failed to start thumbnail backfill: " + String(e), "error");
    }
  }, [setThumbBackfillStatus, toast]);

  const cancelThumbBackfill = useCallback(async () => {
    try { await invoke("maintenance_cancel_thumb_backfill"); } catch (e) { console.error(e); }
  }, []);

  useEffect(() => {
    setHealthReport(null);
  }, [safeMode]);

  const runHealthCheck = useCallback(async () => {
    setRunningHealth(true);
    try {
      const report = await invoke<LibraryHealthReport>("run_library_health_check", { safeMode });
      setHealthReport(report);
    } catch (e) {
      toast("Health check failed: " + String(e), "error");
    } finally {
      setRunningHealth(false);
    }
  }, [safeMode, toast]);

  const handleOptimizeDb = useCallback(async () => {
    setOptimizingDb(true);
    try {
      const msg = await invoke<string>("optimize_library_database");
      toast(msg, "success");
    } catch (e) {
      toast("Database optimize failed: " + String(e), "error");
    } finally {
      setOptimizingDb(false);
    }
  }, [toast]);

  const handleRemoveMissingRows = useCallback(async () => {
    setRemovingMissing(true);
    try {
      const removed = await invoke<number>("remove_missing_db_entries");
      toast(`Removed ${removed} missing database ${removed === 1 ? "entry" : "entries"}.`, "success");
      runHealthCheck();
    } catch (e) {
      toast("Failed to remove missing entries: " + String(e), "error");
    } finally {
      setRemovingMissing(false);
    }
  }, [toast, runHealthCheck]);

  useEffect(() => {
    const isRunning = !!healthRepairStatus?.running;
    if (prevRepairRunningRef.current && !isRunning && healthReport) {
      runHealthCheck();
    }
    prevRepairRunningRef.current = isRunning;
  }, [healthRepairStatus?.running, healthReport, runHealthCheck]);

  const handleClearCaches = useCallback(
    async (clearThumbs: boolean, clearRemote: boolean) => {
      setClearingCache(true);
      try {
        const freed = await invoke<number>("clear_media_caches", { clearThumbs, clearRemote });
        const mb = (freed / (1024 * 1024)).toFixed(1);
        toast(`Cleared cache (${mb} MB freed).`, "success");
        if (healthReport) runHealthCheck();
      } catch (e) {
        toast("Failed to clear cache: " + String(e), "error");
      } finally {
        setClearingCache(false);
      }
    },
    [toast, healthReport, runHealthCheck],
  );

  const promptClearCaches = useCallback(async (clearThumbs: boolean, clearRemote: boolean) => {
    if (!clearThumbs) {
      setConfirmModal({
        title: "Clear Remote Comic Cache",
        message: "Delete cached remote comic pages? Local library media and thumbnails will remain intact.",
        okLabel: "Clear Remote Cache",
        onConfirm: () => handleClearCaches(false, true),
      });
      return;
    }

    let postCount = healthReport?.total_items ?? 0;
    if (postCount === 0) {
      try { postCount = await invoke<number>("get_library_stats", { safeMode }); }
      catch { postCount = 0; }
    }

    let estimateText = "";
    if (postCount > 0) {
      const fastSecs = Math.max(1, Math.round(postCount / 40));
      const slowSecs = Math.max(fastSecs + 1, Math.round(postCount / 20));
      const fmtDur = (s: number) => {
        if (s < 60) return `${s}s`;
        const m = Math.round(s / 60);
        if (m < 60) return `${m} min`;
        const h = Math.floor(m / 60);
        const rem = m % 60;
        return rem > 0 ? `${h}h ${rem}m` : `${h}h`;
      };
      estimateText = ` Your library has ${postCount.toLocaleString()} posts — regenerating all thumbnails with Background Thumbnail Backfill will take roughly ${fmtDur(fastSecs)}–${fmtDur(slowSecs)}.`;
    }

    setConfirmModal({
      title: "Clear Media Caches",
      message: `Delete cached thumbnails${clearRemote ? " and cached remote comic pages" : ""}? Your original library files will not be touched.${estimateText}`,
      okLabel: "Clear Caches",
      onConfirm: () => handleClearCaches(clearThumbs, clearRemote),
    });
  }, [healthReport?.total_items, safeMode, setConfirmModal, handleClearCaches]);

  const fmtSize = (bytes: number) => {
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
    return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  };

  const showE621Sync = e621CredInfo.has_api_key || !!syncStatus?.running;
  const showFaSync = faCredsSet || !!faStatus?.running;
  const showTwitterSync = twitterCredsSet || !!twitterStatus?.running;
  const hasAnySyncSource = showE621Sync || showFaSync || showTwitterSync;

  return (
<>
      {(maintQueue.active || maintQueue.queued.length > 0) && (
        <div className="rounded-xl border border-[#967abc]/40 bg-[#967abc]/10 p-3 space-y-2">
          <div className="flex items-center justify-between text-xs">
            <span className="font-semibold text-[#d4c2ef] flex items-center gap-1.5">
              <Loader2 className="w-3.5 h-3.5 animate-spin text-[#967abc]" />
              Sequential Maintenance Queue
            </span>
            <span className="text-[11px] text-[#9e98aa]">
              Tasks run one at a time to protect DB &amp; API rate limits
            </span>
          </div>
          {maintQueue.active && (
            <div className="flex items-center justify-between text-xs px-2.5 py-1.5 rounded-lg bg-[#0f0f17]/80 border border-[#1d1b2d]">
              <span className="text-white font-medium">Running: {maintQueue.active.label}</span>
              <span className="text-[10px] uppercase tracking-wider px-1.5 py-0.5 rounded bg-[#967abc]/25 text-[#d4c2ef]">Active</span>
            </div>
          )}
          {maintQueue.queued.length > 0 && (
            <div className="space-y-1">
              {maintQueue.queued.map((job, idx) => (
                <div key={job.id} className="flex items-center justify-between text-xs px-2.5 py-1.5 rounded-lg bg-[#0f0f17]/60 border border-[#1d1b2d]/80">
                  <span className="text-[#c7c2d2]">
                    <span className="font-mono text-[#6f6a80] mr-1.5">#{idx + 1}</span>
                    {job.label}
                  </span>
                  <button
                    type="button"
                    onClick={() => cancelQueuedJob(job.id)}
                    className="text-[11px] px-2 py-0.5 rounded bg-red-950/60 hover:bg-red-700 text-red-200 hover:text-white"
                  >
                    Remove
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {!hasAnySyncSource && (
        <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-4 flex items-center justify-between gap-3">
          <div>
            <h4 className="text-xs font-semibold uppercase tracking-wider text-[#9e98aa]">Account Sync</h4>
            <p className="text-xs text-[#6f6a80] mt-1">
              Connect e621, FurAffinity, or Twitter / X in Accounts to show its sync controls here.
            </p>
          </div>
          {onOpenAccounts && (
            <button
              type="button"
              onClick={onOpenAccounts}
              className="px-3 py-1.5 rounded-lg text-xs font-medium bg-[#967abc] hover:bg-[#967abc]/80 text-white flex-shrink-0"
            >
              Open Accounts
            </button>
          )}
        </div>
      )}

      {/* e621 sync */}
      {showE621Sync && (
      <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-3">
        <h4 className="text-xs font-semibold uppercase tracking-wider text-[#9e98aa] mb-2">e621 Sync</h4>
        <div className="space-y-2">
          <div className="flex gap-2 items-center">
            <input type="text" placeholder="Limit (optional)" value={syncMaxNew} onChange={(e) => setSyncMaxNew(e.target.value)} className="flex-1 px-3 py-2 rounded-xl text-sm focus:outline-none bg-[#0f0f17] border border-[#1d1b2d] focus:border-[#967abc]" />
            <button onClick={startSync} disabled={!!syncStatus?.running || !e621CredInfo.has_api_key} className="px-4 py-2 rounded-xl text-sm bg-[#967abc] hover:bg-[#967abc]/80 disabled:opacity-40 disabled:cursor-not-allowed">{syncStatus?.running ? (syncStatus.cancelled ? "Stopping..." : "Syncing...") : "Start"}</button>
            {syncStatus?.running && <button onClick={cancelSync} disabled={!!syncStatus.cancelled} className="px-3 py-2 rounded-xl text-sm bg-red-600 hover:bg-red-700 disabled:opacity-50 disabled:cursor-not-allowed">{syncStatus.cancelled ? "Stopping..." : "Stop"}</button>}
          </div>
          <label className="flex items-center gap-2 text-xs text-[#9e98aa] cursor-pointer select-none">
            <button type="button" onClick={() => setSyncFullMode(!syncFullMode)} className={`w-4 h-4 rounded flex items-center justify-center border transition-colors ${syncFullMode ? 'bg-[#967abc] border-[#967abc]' : 'bg-[#1c1b26] border-[#4c4b5a] hover:border-[#967abc]'}`}>
              {syncFullMode && <svg className="w-3 h-3 text-white" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round" strokeLinejoin="round"><polyline points="20 6 9 17 4 12" /></svg>}
            </button>
            Full sync (don't stop early when catching up)
          </label>
        </div>
        {syncStatus && (syncStatus.running || syncStatus.scanned_posts > 0) && (
          <div className="mt-3 text-xs text-[#9e98aa] space-y-1">
            <div className="break-words">
              {`Posts: ${syncStatus.scanned_posts} • Skipped: ${syncStatus.skipped_existing} • Downloaded: ${syncStatus.downloaded_ok}`}
              {syncStatus.failed_downloads > 0 && ` • Failed: ${syncStatus.failed_downloads}`}
              {syncStatus.unavailable > 0 && ` • Unavailable: ${syncStatus.unavailable}`}
            </div>
            <button onClick={loadUnavailable} className="text-[#967abc] hover:underline text-xs">View unavailable →</button>
          </div>
        )}
      </div>
      )}

      {/* FurAffinity Sync */}
      {showFaSync && (
      <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-3">
        <div className="flex items-center justify-between mb-2">
          <h4 className="text-xs font-semibold uppercase tracking-wider text-[#9e98aa]">FurAffinity Sync</h4>
        </div>
        <div className="space-y-2">
          <div className="flex gap-2 items-center">
            <input type="text" placeholder="Limit (optional)" value={faLimit} onChange={(e) => setFaLimit(e.target.value)} className="flex-1 px-3 py-2 rounded-xl text-sm focus:outline-none bg-[#0f0f17] border border-[#1d1b2d] focus:border-[#967abc]" />
            <button onClick={startFaSync} disabled={!!faStatus?.running} className="px-4 py-2 rounded-xl text-sm bg-[#967abc] hover:bg-[#967abc]/80 disabled:opacity-40 disabled:cursor-not-allowed">{faStatus?.running ? "Syncing..." : "Start"}</button>
            {faStatus?.running && <button onClick={cancelFaSync} className="px-3 py-2 rounded-xl text-sm bg-red-600 hover:bg-red-700">Stop</button>}
          </div>
          <label className="flex items-center gap-2 text-xs text-[#9e98aa] cursor-pointer select-none">
            <button type="button" onClick={() => setFaFullMode(!faFullMode)} className={`w-4 h-4 rounded flex items-center justify-center border transition-colors ${faFullMode ? 'bg-[#967abc] border-[#967abc]' : 'bg-[#1c1b26] border-[#4c4b5a] hover:border-[#967abc]'}`}>
              {faFullMode && <svg className="w-3 h-3 text-white" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round" strokeLinejoin="round"><polyline points="20 6 9 17 4 12" /></svg>}
            </button>
            Full sync (don't stop early when catching up)
          </label>
        </div>

        {faStatus?.running && faStatus.needs_user_action && (
          <div className="mt-3 p-2.5 rounded-lg bg-amber-500/15 border border-amber-500/40 flex items-center justify-between gap-2">
            <span className="text-xs text-amber-200">{faStatus.current_message}</span>
            <button
              type="button"
              onClick={focusFaWindow}
              className="px-2.5 py-1 rounded-lg text-xs font-medium bg-amber-500/25 hover:bg-amber-500/40 text-amber-100 flex-shrink-0"
            >
              Focus Window
            </button>
          </div>
        )}

        {faStatus && (faStatus.running || faStatus.scanned > 0 || faStatus.last_error || faStatus.current_message) && (
          <div className="mt-3 text-xs text-[#9e98aa] space-y-1.5">
            {faStatus.running && (faStatus.total_to_fetch ?? 0) > 0 && (
              <div>
                <div className="flex justify-between text-[10px] text-[#9e98aa] mb-1">
                  <span className="truncate pr-2">{faStatus.current_message}</span>
                  <span className="flex-shrink-0 font-mono">
                    {faStatus.processed ?? 0}/{faStatus.total_to_fetch}
                    {(() => {
                      const eta = formatETA(faStatus.download_started_at, faStatus.processed ?? 0, faStatus.total_to_fetch ?? 0);
                      return eta ? ` • ${eta}` : "";
                    })()}
                  </span>
                </div>
                <div className="w-full h-1.5 bg-[#0f0f17] rounded-full overflow-hidden">
                  <div
                    className="h-full bg-[#967abc] transition-all duration-200"
                    style={{ width: `${Math.min(100, Math.round(((faStatus.processed ?? 0) / (faStatus.total_to_fetch || 1)) * 100))}%` }}
                  />
                </div>
              </div>
            )}
            {!faStatus.needs_user_action && !(faStatus.running && (faStatus.total_to_fetch ?? 0) > 0) && faStatus.current_message && (
              <div className="break-words">{faStatus.current_message}</div>
            )}
            <div>
              {`Scanned: ${faStatus.scanned} • Imported: ${faStatus.imported} • Skipped: ${faStatus.skipped_url} existing, ${faStatus.skipped_md5} duplicate MD5`}
              {faStatus.errors > 0 && ` • Errors: ${faStatus.errors}`}
            </div>
            {faStatus.last_error && <div className="text-red-300 break-words">Error: {faStatus.last_error}</div>}
          </div>
        )}
      </div>
      )}

      {/* Twitter / X Bookmark Sync */}
      {showTwitterSync && (
      <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-3">
        <div className="flex items-center justify-between mb-2">
          <h4 className="text-xs font-semibold uppercase tracking-wider text-[#9e98aa]">Twitter / X Bookmark Sync</h4>
        </div>
        <div className="space-y-2">
          <div className="flex gap-2 items-center">
            <input type="text" placeholder="Limit (optional)" value={twitterLimit} onChange={(e) => setTwitterLimit(e.target.value)} className="flex-1 px-3 py-2 rounded-xl text-sm focus:outline-none bg-[#0f0f17] border border-[#1d1b2d] focus:border-[#967abc]" />
            <button onClick={startTwitterSync} disabled={!!twitterStatus?.running} className="px-4 py-2 rounded-xl text-sm bg-[#967abc] hover:bg-[#967abc]/80 disabled:opacity-40 disabled:cursor-not-allowed">{twitterStatus?.running ? "Syncing..." : "Start"}</button>
            {twitterStatus?.running && <button onClick={cancelTwitterSync} className="px-3 py-2 rounded-xl text-sm bg-red-600 hover:bg-red-700">Stop</button>}
          </div>
          <label className="flex items-center gap-2 text-xs text-[#9e98aa] cursor-pointer select-none">
            <button type="button" onClick={() => setTwitterFullMode(!twitterFullMode)} className={`w-4 h-4 rounded flex items-center justify-center border transition-colors ${twitterFullMode ? 'bg-[#967abc] border-[#967abc]' : 'bg-[#1c1b26] border-[#4c4b5a] hover:border-[#967abc]'}`}>
              {twitterFullMode && <svg className="w-3 h-3 text-white" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round" strokeLinejoin="round"><polyline points="20 6 9 17 4 12" /></svg>}
            </button>
            Full sync (don&apos;t stop early when catching up)
          </label>
        </div>

        {twitterStatus?.running && twitterStatus.needs_user_action && (
          <div className="mt-3 p-2.5 rounded-lg bg-amber-500/15 border border-amber-500/40 flex items-center justify-between gap-2">
            <span className="text-xs text-amber-200">{twitterStatus.current_message}</span>
            <button
              type="button"
              onClick={focusTwitterWindow}
              className="px-2.5 py-1 rounded-lg text-xs font-medium bg-amber-500/25 hover:bg-amber-500/40 text-amber-100 flex-shrink-0"
            >
              Focus Window
            </button>
          </div>
        )}

        {twitterStatus && (twitterStatus.running || twitterStatus.scanned > 0 || twitterStatus.last_error || twitterStatus.current_message) && (
          <div className="mt-3 text-xs text-[#9e98aa] space-y-1">
            {!twitterStatus.needs_user_action && twitterStatus.current_message && !twitterStatus.last_error && (
              <div className="break-words">{twitterStatus.current_message}</div>
            )}
            {twitterStatus.last_error && <div className="text-red-300 break-words whitespace-pre-wrap">Error: {twitterStatus.last_error}</div>}
            <div>
              {`Scanned: ${twitterStatus.scanned} • Imported: ${twitterStatus.imported} • Skipped: ${twitterStatus.skipped} existing${(twitterStatus.skipped_md5 ?? 0) > 0 ? `, ${twitterStatus.skipped_md5} duplicate MD5` : ""}`}
              {twitterStatus.errors > 0 && ` • Errors: ${twitterStatus.errors}`}
            </div>
          </div>
        )}
      </div>
      )}


      {/* Check Deleted Posts */}
      <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-4">
        <div className="flex items-start justify-between">
          <div className="flex-1 min-w-0">
            <h4 className="font-medium text-sm flex items-center gap-2"><Trash2 className="w-4 h-4 text-yellow-400" />Check Deleted Posts</h4>
            <p className="text-xs text-[#4c4b5a] mt-1">Find e621 favorites that were deleted. Auto-tags by reason (AI, artist request, paysite).</p>
          </div>
          <button onClick={() => { /* clear results */ startDeletedCheck(); }} disabled={!!deletedCheckStatus?.running || !e621CredInfo.has_api_key} className="px-3 py-1.5 rounded-lg text-xs font-medium bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#9e98aa] hover:text-white disabled:opacity-40 flex items-center gap-1.5 flex-shrink-0 ml-3">
            {deletedCheckStatus?.running ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Search className="w-3.5 h-3.5" />}
            {deletedCheckStatus?.running ? 'Checking...' : 'Start'}
          </button>
          {deletedCheckStatus?.running && <button onClick={cancelDeletedCheck} className="px-3 py-1.5 rounded-lg text-xs font-medium bg-red-600 hover:bg-red-700 text-white flex items-center gap-1.5">Stop</button>}
        </div>
        {deletedCheckStatus && deletedCheckStatus.running && (
          <div className="mt-3">
            <div className="flex justify-between text-[10px] text-[#9e98aa] mb-1">
              <span>{deletedCheckStatus.message}</span>
              {deletedCheckStatus.total > 0 && <span>{deletedCheckStatus.current}/{deletedCheckStatus.total} {(() => { const eta = formatETA(deletedCheckStatus.started_at, deletedCheckStatus.current, deletedCheckStatus.total); return eta ? ` • ${eta}` : ''; })()}</span>}
            </div>
            {deletedCheckStatus.total > 0 && <div className="w-full h-1.5 bg-[#0f0f17] rounded-full overflow-hidden"><div className="h-full bg-yellow-500 transition-all duration-300" style={{ width: `${(deletedCheckStatus.current / deletedCheckStatus.total) * 100}%` }} /></div>}
          </div>
        )}
        {deletedCheckStatus && !deletedCheckStatus.running && deletedCheckStatus.message && <div className="text-xs text-[#9e98aa] mt-3">{deletedCheckStatus.message}</div>}
        {!deletedCheckStatus?.running && deletedResults.length > 0 && (
          <div className="mt-3 space-y-2">
            <div className="max-h-52 overflow-y-auto space-y-1.5 rounded-lg bg-[#0f0f17] border border-[#1d1b2d] p-2">
              {deletedResults.map((info) => (
                <div key={info.post_id} className="flex items-center justify-between text-xs px-2 py-1.5 rounded-lg bg-[#1c1b26]">
                  <div className="flex items-center gap-2 min-w-0 flex-1">
                    <span className="text-[#4c4b5a] flex-shrink-0">#{info.post_id}</span>
                    <span className="text-gray-300 truncate">{info.reason}</span>
                  </div>
                  <span className={`flex-shrink-0 ml-2 px-1.5 py-0.5 rounded text-[9px] font-bold uppercase tracking-wider ${info.tag_applied === 'ai_generated' ? 'bg-red-900/50 text-red-300' : info.tag_applied === 'artist_requested_deletion' ? 'bg-yellow-900/50 text-yellow-300' : info.tag_applied === 'paysite_content' ? 'bg-orange-900/50 text-orange-300' : 'bg-gray-700 text-gray-400'}`}>
                    {info.tag_applied === 'ai_generated' ? 'AI' : info.tag_applied === 'artist_requested_deletion' ? 'Artist' : info.tag_applied === 'paysite_content' ? 'Paysite' : 'Deleted'}
                  </span>
                </div>
              ))}
            </div>
            <div className="flex items-center gap-3 pt-1">
              {unfavoritingDeleted ? (
                <div className="flex-1">
                  <div className="flex justify-between text-[10px] text-[#9e98aa] mb-1"><span>Unfavoriting on e621...</span><span>{unfavoriteProgress.current}/{unfavoriteProgress.total}</span></div>
                  <div className="w-full h-1.5 bg-[#0f0f17] rounded-full overflow-hidden"><div className="h-full bg-purple-500 transition-all duration-300" style={{ width: `${(unfavoriteProgress.current / unfavoriteProgress.total) * 100}%` }} /></div>
                </div>
              ) : (
                <button onClick={() => setConfirmModal({ title: "Unfavorite Deleted Posts", message: `Remove ${deletedResults.length} deleted post(s) from your e621 favorites? This only removes the favorite on e621 — your local files are kept.`, okLabel: "Unfavorite All", onConfirm: unfavoriteDeletedPosts })} className="px-3 py-1.5 rounded-lg text-xs font-medium bg-[#967abc] hover:bg-[#967abc]/80 text-white flex items-center gap-1.5"><Star className="w-3.5 h-3.5" />Unfavorite {deletedResults.length} on e621</button>
              )}
            </div>
          </div>
        )}
      </div>

      {/* Update Metadata */}
      <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-4">
        <div className="flex items-start justify-between">
          <div className="flex-1 min-w-0">
            <h4 className="font-medium text-sm flex items-center gap-2"><RefreshCw className="w-4 h-4 text-green-400" />Update Metadata</h4>
            <p className="text-xs text-[#4c4b5a] mt-1">Re-fetch scores, fav counts, and tags from e621 for all library items.</p>
          </div>
          <button onClick={startMetadataUpdate} disabled={!!metaUpdateStatus?.running || !e621CredInfo.has_api_key} className="px-3 py-1.5 rounded-lg text-xs font-medium bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#9e98aa] hover:text-white disabled:opacity-40 flex items-center gap-1.5 flex-shrink-0 ml-3">
            {metaUpdateStatus?.running ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <RefreshCw className="w-3.5 h-3.5" />}
            {metaUpdateStatus?.running ? 'Updating...' : 'Start'}
          </button>
          {metaUpdateStatus?.running && <button onClick={cancelMetadataUpdate} className="px-3 py-1.5 rounded-lg text-xs font-medium bg-red-600 hover:bg-red-700 text-white flex items-center gap-1.5">Stop</button>}
        </div>
        {metaUpdateStatus && (
          <div className="mt-3">
            {metaUpdateStatus.running && metaUpdateStatus.total > 0 && (
              <div>
                <div className="flex justify-between text-[10px] text-[#9e98aa] mb-1"><span>{metaUpdateStatus.message}</span><span>{metaUpdateStatus.current}/{metaUpdateStatus.total} {(() => { const eta = formatETA(metaUpdateStatus.started_at, metaUpdateStatus.current, metaUpdateStatus.total); return eta ? ` • ${eta}` : ''; })()}</span></div>
                <div className="w-full h-1.5 bg-[#0f0f17] rounded-full overflow-hidden"><div className="h-full bg-green-500 transition-all duration-300" style={{ width: `${(metaUpdateStatus.current / metaUpdateStatus.total) * 100}%` }} /></div>
              </div>
            )}
            {!metaUpdateStatus.running && metaUpdateStatus.message && <div className="text-xs text-[#9e98aa]">{metaUpdateStatus.message}</div>}
          </div>
        )}
      </div>

      {/* Enrich from e621 */}
      <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-4">
        <div className="flex items-start justify-between">
          <div className="flex-1 min-w-0">
            <h4 className="font-medium text-sm flex items-center gap-2"><Star className="w-4 h-4 text-purple-400" />Enrich from e621</h4>
            <p className="text-xs text-[#4c4b5a] mt-1">Check FurAffinity, Twitter/X, and local imports against e621 by MD5 and visual similarity (IQDB). Imports tags, scores, and sources. Upgrades to the higher-resolution version when available.</p>
          </div>
          <button onClick={startFaUpgrade} disabled={!!faUpgradeStatus?.running || !e621CredInfo.has_api_key} className="px-3 py-1.5 rounded-lg text-xs font-medium bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#9e98aa] hover:text-white disabled:opacity-40 flex items-center gap-1.5 flex-shrink-0 ml-3">
            {faUpgradeStatus?.running ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Star className="w-3.5 h-3.5" />}
            {faUpgradeStatus?.running ? 'Checking...' : 'Start'}
          </button>
          {faUpgradeStatus?.running && <button onClick={cancelFaUpgrade} className="px-3 py-1.5 rounded-lg text-xs font-medium bg-red-600 hover:bg-red-700 text-white flex items-center gap-1.5">Stop</button>}
        </div>
        {faUpgradeStatus && (
          <div className="mt-3">
            {faUpgradeStatus.running && (
              <div>
                <div className="flex justify-between text-[10px] mb-1">
                  <span className={/429|rate limit/i.test(faUpgradeStatus.message) ? "text-amber-300 font-medium" : "text-[#9e98aa]"}>
                    {faUpgradeStatus.message}
                  </span>
                  {faUpgradeStatus.total > 0 && (
                    <span className="text-[#9e98aa] flex-shrink-0 ml-2">
                      {faUpgradeStatus.current}/{faUpgradeStatus.total} {(() => { const eta = formatETA(faUpgradeStatus.started_at, faUpgradeStatus.current, faUpgradeStatus.total); return eta ? ` • ${eta}` : ''; })()}
                    </span>
                  )}
                </div>
                {faUpgradeStatus.total > 0 && (
                  <div className="w-full h-1.5 bg-[#0f0f17] rounded-full overflow-hidden">
                    <div
                      className={`h-full transition-all duration-300 ${/429|rate limit/i.test(faUpgradeStatus.message) ? "bg-amber-400" : "bg-purple-500"}`}
                      style={{ width: `${(faUpgradeStatus.current / faUpgradeStatus.total) * 100}%` }}
                    />
                  </div>
                )}
              </div>
            )}
            {!faUpgradeStatus.running && faUpgradeStatus.message && (
              <div className={`text-xs ${/429|rate limit/i.test(faUpgradeStatus.message) ? "text-amber-300" : faUpgradeStatus.message.startsWith("Error:") ? "text-red-300" : "text-[#9e98aa]"}`}>
                {faUpgradeStatus.message}
              </div>
            )}
          </div>
        )}
      </div>

      {/* Background Thumbnail Backfill */}
      <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-4">
        <div className="flex items-start justify-between gap-2">
          <div className="flex-1 min-w-0">
            <h4 className="font-medium text-sm flex items-center gap-2">
              <ImageIcon className="w-4 h-4 text-sky-400" />
              Background Thumbnail Backfill
            </h4>
            <p className="text-xs text-[#4c4b5a] mt-1">
              Pre-generate cached thumbnails for images, GIFs, and videos (with ffmpeg) in a gentle background queue for smooth scrolling.
            </p>
          </div>
          <div className="flex items-center gap-2 flex-shrink-0">
            <button
              type="button"
              onClick={startThumbBackfill}
              disabled={!!thumbBackfillStatus?.running}
              className="px-3 py-1.5 rounded-lg text-xs font-medium bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#9e98aa] hover:text-white disabled:opacity-40 flex items-center gap-1.5"
            >
              {thumbBackfillStatus?.running ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <ImageIcon className="w-3.5 h-3.5" />}
              {thumbBackfillStatus?.running ? "Running..." : "Start"}
            </button>
            {thumbBackfillStatus?.running && (
              <button
                type="button"
                onClick={cancelThumbBackfill}
                className="px-3 py-1.5 rounded-lg text-xs font-medium bg-red-600 hover:bg-red-700 text-white"
              >
                Stop
              </button>
            )}
          </div>
        </div>
        {thumbBackfillStatus && (
          <div className="mt-3">
            {thumbBackfillStatus.running && thumbBackfillStatus.total > 0 && (
              <div>
                <div className="flex justify-between text-[10px] text-[#9e98aa] mb-1">
                  <span>{thumbBackfillStatus.message}</span>
                  <span>
                    {thumbBackfillStatus.current}/{thumbBackfillStatus.total}
                    {(() => {
                      const eta = formatETA(
                        thumbBackfillStatus.started_at,
                        thumbBackfillStatus.current,
                        thumbBackfillStatus.total,
                      );
                      return eta ? ` • ${eta}` : "";
                    })()}
                  </span>
                </div>
                <div className="w-full h-1.5 bg-[#0f0f17] rounded-full overflow-hidden">
                  <div
                    className="h-full bg-sky-400 transition-all duration-300"
                    style={{ width: `${(thumbBackfillStatus.current / thumbBackfillStatus.total) * 100}%` }}
                  />
                </div>
              </div>
            )}
            {(!thumbBackfillStatus.running || thumbBackfillStatus.total === 0) && thumbBackfillStatus.message && (
              <div className="text-xs text-[#9e98aa]">{thumbBackfillStatus.message}</div>
            )}
          </div>
        )}
      </div>

      {/* Library Health & Integrity Check */}
      <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-4 space-y-3">
        <div className="flex items-start justify-between gap-2">
          <div className="flex-1 min-w-0">
            <h4 className="font-medium text-sm flex items-center gap-2">
              <Activity className="w-4 h-4 text-emerald-400" />
              Library Health & Integrity
            </h4>
            <p className="text-xs text-[#4c4b5a] mt-1">
              Verify SQLite integrity, check for missing or orphaned media files, inspect exact MD5 duplicates, and manage caches.
            </p>
          </div>
          <button
            type="button"
            onClick={runHealthCheck}
            disabled={runningHealth}
            className="px-3 py-1.5 rounded-lg text-xs font-medium bg-[#967abc] hover:bg-[#967abc]/80 text-white disabled:opacity-40 flex items-center gap-1.5 flex-shrink-0"
          >
            {runningHealth ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Activity className="w-3.5 h-3.5" />}
            {runningHealth ? "Scanning..." : "Run Check"}
          </button>
        </div>

        {healthReport && (
          <div className="space-y-2.5 pt-2 border-t border-[#1d1b2d]">
            <div className={`flex items-center justify-between p-2.5 rounded-lg border text-xs ${healthReport.db_integrity_ok ? "bg-emerald-950/30 border-emerald-900/50 text-emerald-200" : "bg-red-950/30 border-red-900/50 text-red-200"}`}>
              <span className="flex items-center gap-1.5 font-medium">
                {healthReport.db_integrity_ok ? <CheckCircle2 className="w-4 h-4 text-emerald-400" /> : <AlertTriangle className="w-4 h-4 text-red-400" />}
                SQLite Integrity: {healthReport.db_integrity_ok ? "OK" : healthReport.db_integrity_message}
              </span>
              <span className="font-mono text-[11px] text-[#9e98aa]">
                {healthReport.total_items.toLocaleString()} items • {healthReport.trashed_items} trashed
              </span>
            </div>

            <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 text-xs">
              <div className="rounded-lg bg-[#0f0f17] border border-[#1d1b2d] p-2.5">
                <div className="text-[10px] text-[#6f6a80] uppercase">Missing Files</div>
                <div className={`text-sm font-mono font-bold mt-0.5 ${healthReport.missing_files_count > 0 ? "text-red-300" : "text-emerald-300"}`}>
                  {healthReport.missing_files_count.toLocaleString()}
                </div>
              </div>
              <div className="rounded-lg bg-[#0f0f17] border border-[#1d1b2d] p-2.5">
                <div className="text-[10px] text-[#6f6a80] uppercase">Orphaned Media</div>
                <div className={`text-sm font-mono font-bold mt-0.5 ${healthReport.orphaned_files_count > 0 ? "text-amber-300" : "text-emerald-300"}`}>
                  {healthReport.orphaned_files_count.toLocaleString()}
                </div>
                {healthReport.orphaned_bytes > 0 && (
                  <div className="text-[10px] text-[#6f6a80]">{fmtSize(healthReport.orphaned_bytes)}</div>
                )}
              </div>
              <div className="rounded-lg bg-[#0f0f17] border border-[#1d1b2d] p-2.5">
                <div className="text-[10px] text-[#6f6a80] uppercase">Missing Thumbs</div>
                <div className={`text-sm font-mono font-bold mt-0.5 ${healthReport.missing_thumbs_count > 0 ? "text-sky-300" : "text-emerald-300"}`}>
                  {healthReport.missing_thumbs_count.toLocaleString()}
                </div>
              </div>
              <div className="rounded-lg bg-[#0f0f17] border border-[#1d1b2d] p-2.5">
                <div className="text-[10px] text-[#6f6a80] uppercase">MD5 Duplicates</div>
                <div className={`text-sm font-mono font-bold mt-0.5 ${healthReport.duplicate_md5_groups > 0 ? "text-amber-300" : "text-emerald-300"}`}>
                  {healthReport.duplicate_md5_groups.toLocaleString()}
                </div>
                {healthReport.duplicate_extra_files > 0 && (
                  <div className="text-[10px] text-[#6f6a80]">{healthReport.duplicate_extra_files} extra</div>
                )}
              </div>
            </div>

            {healthReport.missing_files_sample.length > 0 && (
              <div className="rounded-lg bg-[#0f0f17] border border-red-900/40 p-2.5 space-y-2">
                <div className="text-[11px] font-medium text-red-300">
                  Missing files (showing {healthReport.missing_files_sample.length} of {healthReport.missing_files_count}):
                </div>
                <div className="max-h-28 overflow-y-auto space-y-0.5 font-mono text-[10px] text-[#9e98aa]">
                  {healthReport.missing_files_sample.map((m) => (
                    <div key={m.item_id} className="truncate">
                      #{m.source_id} — {m.file_rel}
                    </div>
                  ))}
                </div>
                <div className="flex items-center gap-2 flex-wrap pt-1">
                  <button
                    type="button"
                    onClick={startRepairMissing}
                    disabled={!!healthRepairStatus?.running}
                    className="px-2.5 py-1 rounded-lg text-xs font-medium bg-[#967abc] hover:bg-[#967abc]/80 text-white disabled:opacity-40 flex items-center gap-1.5"
                  >
                    <Download className="w-3.5 h-3.5" />
                    Re-download Missing from e621
                  </button>
                  <button
                    type="button"
                    onClick={() =>
                      setConfirmModal({
                        title: "Remove Missing DB Entries",
                        message: `Delete ${healthReport.missing_files_count} database entries whose files do not exist on disk? Try Re-download Missing first if they are still available on e621.`,
                        okLabel: "Remove Entries",
                        onConfirm: handleRemoveMissingRows,
                      })
                    }
                    disabled={removingMissing || !!healthRepairStatus?.running}
                    className="px-2.5 py-1 rounded-lg text-xs bg-red-950/60 hover:bg-red-700 text-red-200 hover:text-white disabled:opacity-40"
                  >
                    {removingMissing ? "Removing..." : "Remove Unrecoverable Rows"}
                  </button>
                </div>
              </div>
            )}

            {healthReport.orphaned_files_count > 0 && (
              <div className="rounded-lg bg-[#0f0f17] border border-amber-700/40 p-2.5 flex items-center justify-between gap-2 flex-wrap">
                <div className="text-xs text-amber-200">
                  <b>{healthReport.orphaned_files_count}</b> untracked {healthReport.orphaned_files_count === 1 ? "file" : "files"} in <code className="text-gray-200">media/</code> ({fmtSize(healthReport.orphaned_bytes)}).
                </div>
                <button
                  type="button"
                  onClick={startOrphanImport}
                  disabled={!!healthRepairStatus?.running}
                  className="px-2.5 py-1 rounded-lg text-xs font-medium bg-amber-600/80 hover:bg-amber-600 text-white disabled:opacity-40 flex items-center gap-1.5"
                >
                  <Search className="w-3.5 h-3.5" />
                  Match on e621 (MD5/IQDB) & Import
                </button>
              </div>
            )}

            {healthRepairStatus && (
              <div className="rounded-lg bg-[#0f0f17] border border-[#1d1b2d] p-2.5 space-y-1.5">
                <div className="flex items-center justify-between gap-2 text-[11px] text-[#c7c2d2]">
                  <span>{healthRepairStatus.message}</span>
                  {healthRepairStatus.running && (
                    <button
                      type="button"
                      onClick={cancelHealthRepair}
                      className="px-2 py-0.5 rounded bg-red-600 hover:bg-red-700 text-white text-[10px] font-medium"
                    >
                      Stop
                    </button>
                  )}
                </div>
                {healthRepairStatus.running && healthRepairStatus.total > 0 && (
                  <div className="w-full h-1.5 bg-[#161621] rounded-full overflow-hidden">
                    <div
                      className="h-full bg-[#967abc] transition-all duration-300"
                      style={{ width: `${(healthRepairStatus.current / healthRepairStatus.total) * 100}%` }}
                    />
                  </div>
                )}
              </div>
            )}

            <div className="flex items-center justify-between flex-wrap gap-2 text-[11px] text-[#9e98aa] pt-1">
              <span className="flex items-center gap-1.5">
                <HardDrive className="w-3.5 h-3.5 text-[#967abc]" />
                Thumbs: <strong className="text-white font-mono">{fmtSize(healthReport.thumb_cache_bytes)}</strong> • Remote comics: <strong className="text-white font-mono">{fmtSize(healthReport.remote_cache_bytes)}</strong>
              </span>
            </div>
          </div>
        )}

        <div className="flex items-center gap-2 flex-wrap pt-1">
          <button
            type="button"
            onClick={handleOptimizeDb}
            disabled={optimizingDb}
            className="px-3 py-1.5 rounded-lg text-xs bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#c7c2d2] hover:text-white disabled:opacity-40 flex items-center gap-1.5"
          >
            {optimizingDb ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Database className="w-3.5 h-3.5" />}
            {optimizingDb ? "Optimizing..." : "Optimize DB (VACUUM)"}
          </button>
          <button
            type="button"
            onClick={() => promptClearCaches(false, true)}
            disabled={clearingCache}
            className="px-3 py-1.5 rounded-lg text-xs bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#c7c2d2] hover:text-white disabled:opacity-40 flex items-center gap-1.5"
          >
            <Trash2 className="w-3.5 h-3.5" />
            Clear Remote Cache
          </button>
          <button
            type="button"
            onClick={() => promptClearCaches(true, true)}
            disabled={clearingCache}
            className="px-3 py-1.5 rounded-lg text-xs bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#c7c2d2] hover:text-white disabled:opacity-40 flex items-center gap-1.5"
          >
            {clearingCache ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Trash2 className="w-3.5 h-3.5" />}
            Clear All Caches
          </button>
        </div>
      </div>
    </>
  );
}
