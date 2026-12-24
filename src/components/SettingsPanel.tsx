import { useEffect, useState, useCallback } from "react";
import {
  Settings, Database, Shield, RefreshCw, BarChart3, X, Trash2, Pencil,
  Loader2, Search, Star, Film, Download, ExternalLink, FolderOpen, CheckCircle2,
  Image as ImageIcon, Activity, AlertTriangle, HardDrive,
 } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  E621CredInfo, SyncStatus, FASyncStatus, TwitterSyncStatus,
  MaintenanceProgress, DeletedPostInfo, FACreds, FfmpegStatus,
  UpdateCheckResult, UpdateDownloadResult, LibraryHealthReport,
  MaintenanceQueueSnapshot,
} from "../types";
import { APP_VERSION } from "../constants";
import { HelpTooltip } from "./HelpTooltip";
import { DarkSelect } from "./DarkSelect";
import { StatsTab } from "./StatsTab";
import { formatETA } from "../helpers";

interface SettingsPanelProps {
  showSettings: boolean;
  settingsTab: 'general' | 'credentials' | 'security' | 'maintenance' | 'stats';
  setSettingsTab: (v: 'general' | 'credentials' | 'security' | 'maintenance' | 'stats') => void;
  setShowSettings: (v: boolean) => void;
  safeMode: boolean;
  onStatsSearchTag: (tag: string) => void;

  // General
  libraryRoot: string;
  trashCount: number;
  sortOrder: string;
  setSortOrder: (v: string) => void;
  itemsPerPage: number;
  gridColumns: number;
  blacklist: string;
  setBlacklist: (v: string) => void;
  setGridColumns: (v: number | ((prev: number) => number)) => void;
  changeLibraryRoot: () => Promise<void>;
  unloadLibrary: () => Promise<void>;
  handlePageSizeChange: (newSize: number) => Promise<void>;
  loadTrash: () => Promise<void>;
  devToolsEnabled: boolean;
  setDevToolsEnabled: (v: boolean) => void;
  autoCheckUpdates: boolean;
  setAutoCheckUpdates: (v: boolean) => void;
  updateInfo: UpdateCheckResult | null;
  checkingUpdate: boolean;
  downloadingUpdate: boolean;
  downloadedUpdate: UpdateDownloadResult | null;
  checkForUpdates: (manual?: boolean) => Promise<void>;
  downloadRecommendedUpdate: () => Promise<void>;
  openExternalUrl: (url: string) => Promise<void>;

  // Credentials
  e621CredInfo: E621CredInfo;
  apiUsername: string;
  setApiUsername: (v: string) => void;
  apiKey: string;
  setApiKey: (v: string) => void;
  verifyingE621: boolean;
  e621AuthError: string | null;
  setE621AuthError: (v: string | null) => void;
  isEditingE621: boolean;
  setIsEditingE621: (v: boolean) => void;
  faCreds: FACreds;
  setFaCreds: (v: FACreds | ((prev: FACreds) => FACreds)) => void;
  faCredsSet: boolean;
  setFaCredsSet: (v: boolean) => void;
  isEditingFA: boolean;
  setIsEditingFA: (v: boolean) => void;
  twitterUsername: string;
  setTwitterUsername: (v: string) => void;
  twitterPassword: string;
  setTwitterPassword: (v: string) => void;
  twitterCredsSet: boolean;
  setTwitterCredsSet: (v: boolean) => void;
  isEditingTwitter: boolean;
  setIsEditingTwitter: (v: boolean) => void;
  saveE621Credentials: () => Promise<boolean>;
  testE621Connection: () => Promise<void>;
  refreshE621CredInfo: () => Promise<void>;
  refreshFaCreds: () => Promise<void>;
  refreshTwitterCreds: () => Promise<void>;

  // Security
  hasLock: boolean;
  lockNewPin: string;
  setLockNewPin: (v: string) => void;
  lockConfirmPin: string;
  setLockConfirmPin: (v: string) => void;
  lockRemovePin: string;
  setLockRemovePin: (v: string) => void;
  safePinInput: string;
  setSafePinInput: (v: string) => void;
  handleSetLock: () => Promise<void>;
  handleRemoveLock: () => Promise<void>;

  // Maintenance
  syncMaxNew: string;
  setSyncMaxNew: (v: string) => void;
  syncFullMode: boolean;
  setSyncFullMode: (v: boolean) => void;
  syncStatus: SyncStatus | null;
  faLimit: string;
  setFaLimit: (v: string) => void;
  faStatus: FASyncStatus | null;
  twitterLimit: string;
  setTwitterLimit: (v: string) => void;
  twitterStatus: TwitterSyncStatus | null;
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
  toast: (msg: string, type: 'info' | 'error' | 'success') => void;
}

export function SettingsPanel({
  showSettings, settingsTab, setSettingsTab, setShowSettings, safeMode, onStatsSearchTag,
  libraryRoot, trashCount, sortOrder, setSortOrder, itemsPerPage,
  gridColumns, blacklist, setBlacklist, setGridColumns,
  changeLibraryRoot, unloadLibrary, handlePageSizeChange, loadTrash, devToolsEnabled, setDevToolsEnabled,
  autoCheckUpdates, setAutoCheckUpdates, updateInfo, checkingUpdate,
  downloadingUpdate, downloadedUpdate, checkForUpdates, downloadRecommendedUpdate, openExternalUrl,
  e621CredInfo, apiUsername, setApiUsername, apiKey, setApiKey,
  verifyingE621, e621AuthError, setE621AuthError,
  isEditingE621, setIsEditingE621,
  faCreds, setFaCreds, faCredsSet, setFaCredsSet, isEditingFA, setIsEditingFA,
  twitterUsername, setTwitterUsername, twitterPassword, setTwitterPassword,
  twitterCredsSet, setTwitterCredsSet, isEditingTwitter, setIsEditingTwitter,
  saveE621Credentials, testE621Connection, refreshE621CredInfo, refreshFaCreds, refreshTwitterCreds,
  hasLock, lockNewPin, setLockNewPin, lockConfirmPin, setLockConfirmPin,
  lockRemovePin, setLockRemovePin, safePinInput, setSafePinInput,
  handleSetLock, handleRemoveLock,
  syncMaxNew, setSyncMaxNew, syncFullMode, setSyncFullMode, syncStatus,
  faLimit, setFaLimit, faStatus,
  twitterLimit, setTwitterLimit, twitterStatus,
  deletedCheckStatus, metaUpdateStatus, faUpgradeStatus,
  deletedResults, unfavoritingDeleted, unfavoriteProgress,
  startSync, cancelSync, loadUnavailable,
  startDeletedCheck, startMetadataUpdate, startFaUpgrade,
  cancelDeletedCheck, cancelMetadataUpdate, cancelFaUpgrade,
  unfavoriteDeletedPosts,
  thumbBackfillStatus, setThumbBackfillStatus,
  healthRepairStatus, setHealthRepairStatus,
  startFaSync, cancelFaSync, startTwitterSync, cancelTwitterSync,
  setConfirmModal, toast,
}: SettingsPanelProps) {
  const [ffmpegStatus, setFfmpegStatus] = useState<FfmpegStatus | null>(null);
  const [checkingFfmpeg, setCheckingFfmpeg] = useState(false);
  const [healthReport, setHealthReport] = useState<LibraryHealthReport | null>(null);
  const [runningHealth, setRunningHealth] = useState(false);
  const [optimizingDb, setOptimizingDb] = useState(false);
  const [clearingCache, setClearingCache] = useState(false);
  const [removingMissing, setRemovingMissing] = useState(false);
  const [maintQueue, setMaintQueue] = useState<MaintenanceQueueSnapshot>({ active: null, queued: [] });
  const [diagnosticsEnabled, setDiagnosticsEnabled] = useState(false);
  const [copyingDiag, setCopyingDiag] = useState(false);
  const prevRepairRunningRef = useState(() => ({ current: false }))[0];

  useEffect(() => {
    if (!showSettings || settingsTab !== "general") return;
    invoke<boolean>("get_diagnostics_enabled")
      .then((v) => setDiagnosticsEnabled(!!v))
      .catch(() => {});
  }, [showSettings, settingsTab]);

  const toggleDiagnostics = useCallback(async () => {
    const next = !diagnosticsEnabled;
    try {
      await invoke("set_diagnostics_enabled", { enabled: next });
      setDiagnosticsEnabled(next);
      toast(next ? "Local diagnostic data enabled." : "Local diagnostic data disabled and cleared.", "info");
    } catch (e) {
      toast("Failed to update diagnostic setting: " + String(e), "error");
    }
  }, [diagnosticsEnabled, toast]);

  const copyDiagnosticReport = useCallback(async () => {
    setCopyingDiag(true);
    try {
      const report = await invoke<string>("get_diagnostic_report");
      await navigator.clipboard.writeText(report);
      toast("Diagnostic report copied to clipboard.", "success");
    } catch (e) {
      toast("Failed to copy diagnostic report: " + String(e), "error");
    } finally {
      setCopyingDiag(false);
    }
  }, [toast]);

  const clearDiagnosticData = useCallback(async () => {
    try {
      await invoke("clear_diagnostic_data");
      toast("Diagnostic log cleared.", "success");
    } catch (e) {
      toast("Failed to clear diagnostics: " + String(e), "error");
    }
  }, [toast]);

  useEffect(() => {
    if (!showSettings || settingsTab !== "maintenance") return;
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
  }, [showSettings, settingsTab]);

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
      setHealthRepairStatus({
        running: true,
        current: 0,
        total: 0,
        message: "Scanning for missing files...",
      });
    } catch (e) {
      toast("Failed to start missing-file repair: " + String(e), "error");
    }
  }, [setHealthRepairStatus, toast]);

  const startOrphanImport = useCallback(async () => {
    try {
      await invoke("maintenance_start_orphan_import");
      setHealthRepairStatus({
        running: true,
        current: 0,
        total: 0,
        message: "Scanning media/ for orphaned files...",
      });
    } catch (e) {
      toast("Failed to start orphan match & import: " + String(e), "error");
    }
  }, [setHealthRepairStatus, toast]);

  const cancelHealthRepair = useCallback(async () => {
    try {
      await invoke("maintenance_cancel_health_repair");
    } catch (e) {
      console.error("Failed to cancel library repair:", e);
    }
  }, []);

  const startThumbBackfill = useCallback(async () => {
    try {
      await invoke("maintenance_start_thumb_backfill");
      setThumbBackfillStatus({
        running: true,
        current: 0,
        total: 0,
        message: "Scanning library for missing thumbnails...",
      });
    } catch (e) {
      toast("Failed to start thumbnail backfill: " + String(e), "error");
    }
  }, [setThumbBackfillStatus, toast]);

  const cancelThumbBackfill = useCallback(async () => {
    try {
      await invoke("maintenance_cancel_thumb_backfill");
    } catch (e) {
      console.error("Failed to cancel thumbnail backfill:", e);
    }
  }, []);

  const runHealthCheck = useCallback(async () => {
    setRunningHealth(true);
    try {
      const report = await invoke<LibraryHealthReport>("run_library_health_check");
      setHealthReport(report);
    } catch (e) {
      toast("Health check failed: " + String(e), "error");
    } finally {
      setRunningHealth(false);
    }
  }, [toast]);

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
  }, [healthRepairStatus?.running, healthReport, runHealthCheck, prevRepairRunningRef]);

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
      try {
        postCount = await invoke<number>("get_library_stats", { safeMode: false });
      } catch {
        postCount = 0;
      }
    }

    // Estimate parallel thumbnail backfill time (~20–40 posts/sec across mixed images + videos)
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
  }, [healthReport?.total_items, setConfirmModal, handleClearCaches]);

  const fmtSize = (bytes: number) => {
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
    return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  };

  const refreshFfmpegStatus = useCallback(async () => {
    setCheckingFfmpeg(true);
    try {
      const status = await invoke<FfmpegStatus>("check_ffmpeg_status");
      setFfmpegStatus(status);
    } catch {
      setFfmpegStatus({ available: false, version: null, platform: "linux" });
    } finally {
      setCheckingFfmpeg(false);
    }
  }, []);

  useEffect(() => {
    if (showSettings && settingsTab === "general" && ffmpegStatus === null) {
      refreshFfmpegStatus();
    }
  }, [showSettings, settingsTab, ffmpegStatus, refreshFfmpegStatus]);

  if (!showSettings) return null;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
      <div className="absolute inset-0 bg-black/60" onClick={() => setShowSettings(false)} />
      <div className="relative z-10 w-full max-w-3xl h-[85vh] rounded-xl flex overflow-hidden bg-[#161621] border border-[#1d1b2d]">
        {/* Sidebar */}
        <div className="w-44 flex-shrink-0 border-r border-[#1d1b2d] p-3 flex flex-col bg-[#131320]">
          <div className="flex-1 space-y-1">
            {([
              { id: 'general' as const, label: 'General', icon: Settings },
              { id: 'credentials' as const, label: 'Accounts', icon: Database },
              { id: 'security' as const, label: 'Security', icon: Shield },
              { id: 'maintenance' as const, label: 'Maintenance', icon: RefreshCw },
              { id: 'stats' as const, label: 'Stats', icon: BarChart3 },
            ]).map(tab => (
              <button key={tab.id} onClick={() => setSettingsTab(tab.id)}
                className={`w-full text-left px-3 py-2 rounded-lg text-sm flex items-center gap-2.5 transition-colors ${settingsTab === tab.id ? 'bg-[#967abc]/20 text-[#967abc] font-medium' : 'text-[#9e98aa] hover:text-white hover:bg-[#1d1b2d]'}`}>
                <tab.icon className="w-4 h-4 flex-shrink-0" />
                {tab.label}
              </button>
            ))}
          </div>
          <div className="text-[10px] text-[#4c4b5a] pt-3 border-t border-[#1d1b2d]">TailBurrow v{APP_VERSION}</div>
        </div>

        {/* Content */}
        <div className="flex-1 flex flex-col min-w-0">
          <div className="flex items-center justify-between px-5 py-4 border-b border-[#1d1b2d] flex-shrink-0">
            <h2 className="text-lg font-semibold capitalize">{settingsTab === 'credentials' ? 'Accounts' : settingsTab}</h2>
            <button onClick={() => setShowSettings(false)} className="text-[#9e98aa] hover:text-white"><X className="w-5 h-5" /></button>
          </div>

          <div className="flex-1 overflow-y-auto p-5 space-y-5">
            {/* GENERAL TAB */}
            {settingsTab === 'general' && (
              <>
                <div>
                  <h3 className="text-sm font-semibold uppercase tracking-wider text-[#9e98aa] mb-3">Library</h3>
                  <div className="text-xs text-gray-200 break-all rounded-xl p-2.5 bg-[#0f0f17] border border-[#1d1b2d] mb-3">{libraryRoot || "(not set)"}</div>
                  <div className="flex gap-2 flex-wrap">
                    <button onClick={changeLibraryRoot} className="px-4 py-2 rounded-xl text-sm bg-[#967abc] hover:bg-[#967abc]/80">Change Library</button>
                    <button onClick={() => setConfirmModal({ title: "Unload Library", message: "Unload the current library?", okLabel: "Yes, unload", onConfirm: async () => { try { await unloadLibrary(); setShowSettings(false); } catch (e) { toast("Failed to unload: " + String(e), "error"); } } })} className="px-4 py-2 rounded-xl text-sm bg-red-900/50 hover:bg-red-600 text-red-200 hover:text-white">Unload</button>
                    <button onClick={() => { setShowSettings(false); loadTrash(); }} className="px-4 py-2 rounded-xl text-sm flex items-center gap-2 bg-[#1d1b2d] hover:bg-[#4c4b5a]"><Trash2 className="w-3.5 h-3.5" />Trash ({trashCount})</button>
                  </div>
                </div>
                <div className="border-t border-[#1d1b2d] pt-5">
                  <h3 className="text-sm font-semibold uppercase tracking-wider text-[#9e98aa] mb-3">Viewer</h3>
                  <div className="grid grid-cols-2 gap-4">
                    <div>
                      <label className="text-xs text-[#9e98aa] mb-1 block">Default sort order</label>
                      <DarkSelect
                        value={sortOrder}
                        onChange={(v) => setSortOrder(v)}
                        className="w-full px-3 py-2 text-sm"
                        options={[
                          { value: "default", label: "Default" },
                          { value: "random", label: "Random" },
                          { value: "score", label: "Score" },
                          { value: "newest", label: "Newest" },
                          { value: "oldest", label: "Oldest" },
                        ]}
                      />
                    </div>
                    <div>
                      <label className="text-xs text-[#9e98aa] mb-1 block">Items per batch</label>
                      <DarkSelect
                        value={itemsPerPage}
                        onChange={(v) => handlePageSizeChange(v)}
                        className="w-full px-3 py-2 text-sm"
                        options={[
                          { value: 50, label: "50" },
                          { value: 100, label: "100 (Recommended)" },
                          { value: 200, label: "200" },
                          { value: 500, label: "500" },
                          { value: 1000, label: "1000" },
                        ]}
                      />
                    </div>
                    <div>
                      <label className="text-xs text-[#9e98aa] mb-1 block flex justify-between"><span>Grid Columns</span><span className="font-mono text-[#967abc]">{gridColumns}</span></label>
                      <input type="range" min="1" max="8" value={gridColumns} onChange={(e) => { const val = Number(e.target.value); setGridColumns(val); localStorage.setItem('grid_columns', String(val)); }} className="w-full cursor-pointer accent-[#967abc] mt-1" />
                    </div>
                    <div className="row-span-2">
                      <label className="text-xs text-[#9e98aa] mb-1 block">Blacklist (Feeds Only)</label>
                      <textarea value={blacklist} onChange={(e) => setBlacklist(e.target.value)} placeholder="Tags to hide..." className="w-full px-3 py-2 rounded-xl h-20 min-h-[42px] focus:outline-none text-sm resize-y bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc]" />
                    </div>
                  </div>
                </div>
                <div className="border-t border-[#1d1b2d] pt-5">
                  <div className="flex items-center justify-between mb-2">
                    <h3 className="text-sm font-semibold uppercase tracking-wider text-[#9e98aa] flex items-center gap-1.5">
                      <Film className="w-3.5 h-3.5 text-[#967abc]" />
                      Video Thumbnails (ffmpeg)
                    </h3>
                    <button
                      type="button"
                      onClick={refreshFfmpegStatus}
                      disabled={checkingFfmpeg}
                      className="px-2.5 py-1 rounded-lg text-xs bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#9e98aa] hover:text-white disabled:opacity-40 flex items-center gap-1"
                    >
                      <RefreshCw className={`w-3 h-3 ${checkingFfmpeg ? "animate-spin" : ""}`} />
                      Re-check
                    </button>
                  </div>
                  {ffmpegStatus === null ? (
                    <div className="text-xs text-[#6f6a80]">Checking for ffmpeg…</div>
                  ) : ffmpegStatus.available ? (
                    <div className="flex items-center justify-between p-3 rounded-xl bg-[#0f0f17] border border-green-900/50">
                      <div className="flex items-center gap-2 min-w-0">
                        <div className="w-2 h-2 rounded-full bg-green-500 flex-shrink-0" />
                        <span className="text-xs text-gray-200 truncate">
                          ffmpeg detected{ffmpegStatus.version ? ` (${ffmpegStatus.version})` : ""}
                        </span>
                      </div>
                      <span className="text-[11px] text-[#6f6a80] flex-shrink-0 ml-2">Video posters enabled</span>
                    </div>
                  ) : (
                    <div className="p-3 rounded-xl bg-[#0f0f17] border border-amber-700/40 space-y-2">
                      <div className="flex items-center gap-2">
                        <div className="w-2 h-2 rounded-full bg-amber-400 flex-shrink-0" />
                        <span className="text-xs font-medium text-amber-200">ffmpeg not found on PATH</span>
                      </div>
                      <p className="text-xs text-[#9e98aa]">
                        Install <code className="text-gray-200">ffmpeg</code> to generate static poster thumbnails for local MP4/WebM videos in the library grid.
                      </p>
                      <div className="text-[11px] font-mono bg-[#161621] border border-[#1d1b2d] rounded-lg px-2.5 py-2 text-gray-200 select-all">
                        {ffmpegStatus.platform === "windows"
                          ? "winget install Gyan.FFmpeg"
                          : ffmpegStatus.platform === "macos"
                          ? "brew install ffmpeg"
                          : "sudo pacman -S ffmpeg   # or: sudo apt install ffmpeg"}
                      </div>
                      <p className="text-[11px] text-[#6f6a80]">
                        After installing, click <b>Re-check</b> (on Windows, restart TailBurrow so PATH refreshes).
                      </p>
                    </div>
                  )}

                  {ffmpegStatus?.platform === "linux" && (!ffmpegStatus.av1_fast_decoder || !ffmpegStatus.vaapi_available) && (
                    <div className="mt-2.5 p-3 rounded-xl bg-[#0f0f17] border border-amber-700/40 space-y-2">
                      <div className="flex items-center gap-2">
                        <div className="w-2 h-2 rounded-full bg-amber-400 flex-shrink-0" />
                        <span className="text-xs font-medium text-amber-200">
                          {!ffmpegStatus.av1_fast_decoder
                            ? "Fast AV1 video decoder (dav1d) not installed"
                            : "Hardware video decoding (VA-API) not installed"}
                        </span>
                      </div>
                      <p className="text-xs text-[#9e98aa]">
                        {!ffmpegStatus.av1_fast_decoder
                          ? "AV1 videos currently fall back to single-threaded libaom (av1dec), which can stutter on high-res clips. Install dav1d and VA-API GStreamer plugins for smooth AV1/VP9/H.264 playback:"
                          : "Install the GStreamer VA-API plugin for low-CPU hardware video decoding on your iGPU:"}
                      </p>
                      <div className="text-[11px] font-mono bg-[#161621] border border-[#1d1b2d] rounded-lg px-2.5 py-2 text-gray-200 select-all">
                        sudo pacman -S gst-plugin-dav1d gst-plugin-va
                      </div>
                      <p className="text-[11px] text-[#6f6a80]">
                        Debian/Ubuntu: <code className="text-gray-300">sudo apt install gstreamer1.0-plugins-bad gstreamer1.0-vaapi</code>. Restart TailBurrow after installing.
                      </p>
                    </div>
                  )}
                </div>

                <div className="border-t border-[#1d1b2d] pt-5">
                  <div className="flex items-center justify-between mb-2">
                    <h3 className="text-sm font-semibold uppercase tracking-wider text-[#9e98aa] flex items-center gap-1.5">
                      <Download className="w-3.5 h-3.5 text-[#967abc]" />
                      Updates
                    </h3>
                    <button
                      type="button"
                      onClick={() => checkForUpdates(true)}
                      disabled={checkingUpdate || downloadingUpdate}
                      className="px-2.5 py-1 rounded-lg text-xs bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#9e98aa] hover:text-white disabled:opacity-40 flex items-center gap-1"
                    >
                      <RefreshCw className={`w-3 h-3 ${checkingUpdate ? "animate-spin" : ""}`} />
                      {checkingUpdate ? "Checking…" : "Check Now"}
                    </button>
                  </div>

                  <div className="p-3 rounded-xl bg-[#0f0f17] border border-[#1d1b2d] space-y-3">
                    <div className="flex items-center justify-between gap-2 text-xs">
                      <span className="text-[#9e98aa]">
                        Current version: <span className="font-mono text-white">v{APP_VERSION}</span>
                      </span>
                      {updateInfo && (
                        updateInfo.update_available ? (
                          <span className="px-2 py-0.5 rounded-full text-[11px] font-medium bg-[#967abc]/25 text-[#d4c2ef] border border-[#967abc]/40">
                            v{updateInfo.latest_version} available
                          </span>
                        ) : (
                          <span className="text-green-400 flex items-center gap-1">
                            <CheckCircle2 className="w-3.5 h-3.5" />
                            Up to date
                          </span>
                        )
                      )}
                    </div>

                    {updateInfo?.update_available && (
                      <div className="space-y-2.5 pt-2 border-t border-[#1d1b2d]">
                        {updateInfo.release_notes && (
                          <div className="max-h-36 overflow-y-auto rounded-lg bg-[#161621] border border-[#1d1b2d] p-2.5 text-[11px] text-[#c7c2d2] whitespace-pre-wrap leading-relaxed">
                            {updateInfo.release_notes}
                          </div>
                        )}
                        <div className="flex items-center gap-2 flex-wrap">
                          {updateInfo.recommended_asset && (
                            <button
                              type="button"
                              onClick={downloadRecommendedUpdate}
                              disabled={downloadingUpdate}
                              className="px-3 py-1.5 rounded-lg text-xs font-medium bg-[#967abc] hover:bg-[#967abc]/80 text-white disabled:opacity-50 flex items-center gap-1.5"
                            >
                              {downloadingUpdate ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Download className="w-3.5 h-3.5" />}
                              {downloadingUpdate
                                ? "Downloading…"
                                : `Download ${updateInfo.recommended_asset.name}`}
                            </button>
                          )}
                          <button
                            type="button"
                            onClick={() => openExternalUrl(updateInfo.release_url)}
                            className="px-3 py-1.5 rounded-lg text-xs bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#9e98aa] hover:text-white flex items-center gap-1.5"
                          >
                            <ExternalLink className="w-3.5 h-3.5" />
                            Release Page
                          </button>
                        </div>
                      </div>
                    )}

                    {downloadedUpdate && (
                      <div className="p-2.5 rounded-lg bg-green-950/30 border border-green-900/50 space-y-1.5 text-xs">
                        <div className="flex items-center justify-between gap-2">
                          <span className="text-green-300 font-medium flex items-center gap-1.5">
                            <CheckCircle2 className="w-3.5 h-3.5" />
                            Downloaded{downloadedUpdate.verified ? " & SHA-256 verified" : ""}
                          </span>
                          <button
                            type="button"
                            onClick={() => invoke("reveal_downloaded_update", { path: downloadedUpdate.saved_path }).catch((e) => toast(String(e), "error"))}
                            className="px-2 py-1 rounded bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[11px] text-gray-200 flex items-center gap-1"
                          >
                            <FolderOpen className="w-3 h-3" />
                            Reveal in Folder
                          </button>
                        </div>
                        <div className="text-[11px] text-[#9e98aa] break-all font-mono">
                          {downloadedUpdate.saved_path}
                        </div>
                      </div>
                    )}

                    <label className="flex items-center gap-2 text-xs text-[#9e98aa] cursor-pointer select-none pt-1">
                      <button
                        type="button"
                        onClick={() => setAutoCheckUpdates(!autoCheckUpdates)}
                        className={`w-4 h-4 rounded flex items-center justify-center border transition-colors ${autoCheckUpdates ? 'bg-[#967abc] border-[#967abc]' : 'bg-[#1c1b26] border-[#4c4b5a] hover:border-[#967abc]'}`}
                      >
                        {autoCheckUpdates && <svg className="w-3 h-3 text-white" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round" strokeLinejoin="round"><polyline points="20 6 9 17 4 12" /></svg>}
                      </button>
                      <span>Check for updates on startup</span>
                    </label>
                  </div>
                </div>

                <div className="border-t border-[#1d1b2d] pt-5 space-y-3">
                  <h3 className="text-sm font-semibold uppercase tracking-wider text-[#9e98aa]">Diagnostics &amp; Developer</h3>
                  <div className="p-3 rounded-xl bg-[#0f0f17] border border-[#1d1b2d] space-y-2.5">
                    <label className="flex items-start gap-2.5 text-sm text-[#c7c2d2] cursor-pointer select-none">
                      <button
                        type="button"
                        onClick={toggleDiagnostics}
                        className={`mt-0.5 w-4 h-4 rounded flex-shrink-0 flex items-center justify-center border transition-colors ${diagnosticsEnabled ? 'bg-[#967abc] border-[#967abc]' : 'bg-[#1c1b26] border-[#4c4b5a] hover:border-[#967abc]'}`}
                      >
                        {diagnosticsEnabled && <svg className="w-3 h-3 text-white" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round" strokeLinejoin="round"><polyline points="20 6 9 17 4 12" /></svg>}
                      </button>
                      <span className="min-w-0">
                        <span className="block text-xs font-medium text-white">Collect Local Diagnostic Data</span>
                        <span className="block text-[11px] text-[#6f6a80] mt-0.5">
                          Records local timings, codec availability, and library counts for troubleshooting. Never leaves your device and excludes usernames, keys, tags, and filenames.
                        </span>
                      </span>
                    </label>
                    {diagnosticsEnabled && (
                      <div className="flex items-center gap-2 pt-1 pl-6">
                        <button
                          type="button"
                          onClick={copyDiagnosticReport}
                          disabled={copyingDiag}
                          className="px-2.5 py-1 rounded-lg text-xs bg-[#1d1b2d] hover:bg-[#4c4b5a] text-gray-200 disabled:opacity-40"
                        >
                          {copyingDiag ? "Copying…" : "Copy Diagnostic Report"}
                        </button>
                        <button
                          type="button"
                          onClick={clearDiagnosticData}
                          className="px-2.5 py-1 rounded-lg text-xs bg-[#1d1b2d] hover:bg-red-700 text-[#9e98aa] hover:text-white"
                        >
                          Clear Log
                        </button>
                      </div>
                    )}
                  </div>
                  <label className="flex items-center gap-2 text-sm text-[#9e98aa] cursor-pointer select-none">
                    <button type="button" onClick={() => setDevToolsEnabled(!devToolsEnabled)} className={`w-5 h-5 rounded flex items-center justify-center border transition-colors ${devToolsEnabled ? 'bg-[#967abc] border-[#967abc]' : 'bg-[#1c1b26] border-[#4c4b5a] hover:border-[#967abc]'}`}>
                      {devToolsEnabled && <svg className="w-3.5 h-3.5 text-white" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round" strokeLinejoin="round"><polyline points="20 6 9 17 4 12" /></svg>}
                    </button>
                    <span>Experimental Features</span>
                  </label>
                </div>
              </>
            )}

            {/* CREDENTIALS TAB */}
            {settingsTab === 'credentials' && (
              <>
                {/* e621 */}
                <div>
                  <div className="flex items-center mb-3">
                    <h3 className="text-sm font-semibold uppercase tracking-wider text-[#9e98aa]">e621</h3>
                    <HelpTooltip text={<div>1. Go to e621.net<br />2. Click <b>Settings</b> (top right)<br />3. Go to <b>Developer &gt; API Keys</b><br />4. Click <b>Manage API Keys</b><br />5. Generate/Copy your API Key</div>} />
                  </div>
                  {e621CredInfo.has_api_key && !isEditingE621 ? (
                    <div className="mb-3 space-y-2">
                      <div className="flex items-center justify-between p-3 rounded-xl bg-[#0f0f17] border border-green-900/50">
                        <div className="flex items-center gap-2"><div className="w-2 h-2 rounded-full bg-green-500" /><span className="text-sm text-gray-300">Credentials saved ({e621CredInfo.username})</span></div>
                        <div className="flex gap-2">
                          <button onClick={testE621Connection} disabled={verifyingE621} className="px-2.5 py-1 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded text-xs text-[#9e98aa] hover:text-white disabled:opacity-40 flex items-center gap-1" title="Test connection">
                            {verifyingE621 && <Loader2 className="w-3 h-3 animate-spin" />}
                            Test
                          </button>
                          <button onClick={() => { setE621AuthError(null); setIsEditingE621(true); }} className="p-1.5 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded text-[#9e98aa] hover:text-white" title="Edit"><Pencil className="w-3.5 h-3.5" /></button>
                          <button onClick={() => setConfirmModal({ title: "Clear Credentials", message: "Clear e621 credentials?", okLabel: "Clear", onConfirm: async () => { await invoke("e621_clear_credentials"); setApiUsername(""); setApiKey(""); setE621AuthError(null); await refreshE621CredInfo(); } })} className="p-1.5 bg-red-900/50 hover:bg-red-600 rounded text-red-200 hover:text-white" title="Clear"><Trash2 className="w-3.5 h-3.5" /></button>
                        </div>
                      </div>
                      {e621AuthError && <div className="text-xs text-red-300 px-1">{e621AuthError}</div>}
                    </div>
                  ) : (
                    <div className="mb-3 animate-in fade-in slide-in-from-top-2 duration-200">
                      <div className="flex gap-2 mb-2">
                        <input type="text" placeholder="Username" value={apiUsername} disabled={verifyingE621} onChange={(e) => { setApiUsername(e.target.value); if (e621AuthError) setE621AuthError(null); }} className="flex-1 px-3 py-2 rounded-xl text-sm focus:outline-none bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc] disabled:opacity-50" />
                        <input type="password" placeholder="API Key" value={apiKey} disabled={verifyingE621} onChange={(e) => { setApiKey(e.target.value); if (e621AuthError) setE621AuthError(null); }} className="flex-1 px-3 py-2 rounded-xl text-sm focus:outline-none bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc] disabled:opacity-50" />
                      </div>
                      {e621AuthError && <div className="text-xs text-red-300 mb-2">{e621AuthError}</div>}
                      <div className="flex gap-2">
                        <button onClick={async () => { const ok = await saveE621Credentials(); if (ok) setIsEditingE621(false); }} disabled={verifyingE621 || !apiUsername.trim() || !apiKey.trim()} className="px-4 py-2 rounded-xl text-sm bg-[#967abc] hover:bg-[#967abc]/80 disabled:opacity-40 flex items-center gap-1.5">
                          {verifyingE621 && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
                          {verifyingE621 ? "Verifying..." : "Verify & Save"}
                        </button>
                        {e621CredInfo.has_api_key && <button onClick={() => { setE621AuthError(null); setIsEditingE621(false); }} disabled={verifyingE621} className="px-4 py-2 rounded-xl text-sm bg-[#1d1b2d] hover:bg-[#4c4b5a] disabled:opacity-40">Cancel</button>}
                      </div>
                    </div>
                  )}
                </div>

                {devToolsEnabled && (
                <div className="border-t border-[#1d1b2d] pt-5">
                  <div className="flex items-center mb-3">
                    <h3 className="text-sm font-semibold uppercase tracking-wider text-[#9e98aa]">FurAffinity</h3>
                    <HelpTooltip text={<div>1. Login to FurAffinity in browser<br />2. Press <b>F12</b> (Dev Tools) &gt; <b>Application</b> tab<br />3. Under <b>Cookies</b>, find <b>furaffinity.net</b><br />4. Copy values for <b>a</b> and <b>b</b></div>} />
                  </div>
                  {faCredsSet && !isEditingFA ? (
                    <div className="flex items-center justify-between p-3 rounded-xl mb-3 bg-[#0f0f17] border border-green-900/50">
                      <div className="flex items-center gap-2"><div className="w-2 h-2 rounded-full bg-green-500" /><span className="text-sm text-gray-300">Cookies saved</span></div>
                      <div className="flex gap-2">
                        <button onClick={() => setIsEditingFA(true)} className="p-1.5 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded text-[#9e98aa] hover:text-white" title="Edit"><Pencil className="w-3.5 h-3.5" /></button>
                        <button onClick={() => setConfirmModal({ title: "Clear Cookies", message: "Clear FurAffinity cookies?", okLabel: "Clear", onConfirm: async () => { try { await invoke("fa_clear_credentials"); setFaCredsSet(false); setFaCreds({ a: '', b: '' }); setIsEditingFA(true); await refreshFaCreds(); } catch (e) { toast("Failed to clear FA cookies: " + String(e), "error"); } } })} className="p-1.5 bg-red-900/50 hover:bg-red-600 rounded text-red-200 hover:text-white" title="Clear"><Trash2 className="w-3.5 h-3.5" /></button>
                      </div>
                    </div>
                  ) : (
                    <div className="mb-3 animate-in fade-in slide-in-from-top-2 duration-200">
                      <div className="flex gap-2 mb-2">
                        <input type="text" placeholder="Cookie A" value={faCreds.a} onChange={e => setFaCreds(prev => ({ ...prev, a: e.target.value }))} className="flex-1 px-3 py-2 rounded-xl text-sm bg-[#1c1b26] border border-[#1d1b2d]" />
                        <input type="text" placeholder="Cookie B" value={faCreds.b} onChange={e => setFaCreds(prev => ({ ...prev, b: e.target.value }))} className="flex-1 px-3 py-2 rounded-xl text-sm bg-[#1c1b26] border border-[#1d1b2d]" />
                      </div>
                      <div className="flex gap-2">
                        <button onClick={async () => { if (!faCreds.a || !faCreds.b) { toast("Enter both cookies.", "error"); return; } await invoke("fa_set_credentials", { a: faCreds.a, b: faCreds.b }); setFaCredsSet(true); await refreshFaCreds(); setIsEditingFA(false); setFaCreds({ a: '', b: '' }); }} className="px-4 py-2 rounded-xl text-sm bg-[#967abc] hover:bg-[#967abc]/80">Save</button>
                        {faCredsSet && <button onClick={() => setIsEditingFA(false)} className="px-4 py-2 rounded-xl text-sm bg-[#1d1b2d] hover:bg-[#4c4b5a]">Cancel</button>}
                      </div>
                    </div>
                  )}
                </div>
                )}

                {/* Twitter */}
                {devToolsEnabled && (
                <div className="border-t border-[#1d1b2d] pt-5 mt-5">
                  <div className="flex items-center mb-3">
                    <h3 className="text-sm font-semibold uppercase tracking-wider text-[#9e98aa]">Twitter / X</h3>
                    <HelpTooltip text={<div>Import your bookmarked tweets.</div>} />
                  </div>
                  {twitterCredsSet && !isEditingTwitter ? (
                    <div className="flex items-center justify-between p-3 rounded-xl mb-3 bg-[#0f0f17] border border-green-900/50">
                      <div className="flex items-center gap-2"><div className="w-2 h-2 rounded-full bg-green-500" /><span className="text-sm text-gray-300">Credentials saved</span></div>
                      <div className="flex gap-2">
                        <button onClick={() => setIsEditingTwitter(true)} className="p-1.5 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded text-[#9e98aa] hover:text-white" title="Edit"><Pencil className="w-3.5 h-3.5" /></button>
                        <button onClick={() => setConfirmModal({ title: "Clear Credentials", message: "Clear Twitter credentials?", okLabel: "Clear", onConfirm: async () => { await invoke("twitter_clear_credentials"); setTwitterUsername(""); setTwitterPassword(""); setTwitterCredsSet(false); } })} className="p-1.5 bg-red-900/50 hover:bg-red-600 rounded text-red-200 hover:text-white" title="Clear"><Trash2 className="w-3.5 h-3.5" /></button>
                      </div>
                    </div>
                  ) : (
                    <div className="mb-3 animate-in fade-in slide-in-from-top-2 duration-200">
                      <div className="flex gap-2 mb-2">
                        <input type="text" placeholder="Username or Email" value={twitterUsername} onChange={(e) => setTwitterUsername(e.target.value)} className="flex-1 px-3 py-2 rounded-xl text-sm bg-[#1c1b26] border border-[#1d1b2d]" />
                        <input type="password" placeholder="Password" value={twitterPassword} onChange={(e) => setTwitterPassword(e.target.value)} className="flex-1 px-3 py-2 rounded-xl text-sm bg-[#1c1b26] border border-[#1d1b2d]" />
                      </div>
                      <div className="flex gap-2">
                        <button onClick={async () => { if (!twitterUsername || !twitterPassword) { toast("Enter both username and password.", "error"); return; } await invoke("twitter_set_credentials", { username: twitterUsername, password: twitterPassword }); setTwitterCredsSet(true); await refreshTwitterCreds(); setIsEditingTwitter(false); setTwitterUsername(''); setTwitterPassword(''); }} className="px-4 py-2 rounded-xl text-sm bg-[#967abc] hover:bg-[#967abc]/80">Save</button>
                        {twitterCredsSet && <button onClick={() => setIsEditingTwitter(false)} className="px-4 py-2 rounded-xl text-sm bg-[#1d1b2d] hover:bg-[#4c4b5a]">Cancel</button>}
                      </div>
                    </div>
                  )}
                </div>
                )}
              </>
            )}

            {/* SECURITY TAB */}
            {settingsTab === 'security' && (
              <>
                <div>
                  <h3 className="text-sm font-semibold uppercase tracking-wider text-[#9e98aa] mb-1">App Lock</h3>
                  <p className="text-xs text-[#4c4b5a] mb-3">Require a PIN to open the app. Auto-locks when window loses focus.</p>
                  {hasLock ? (
                    <div>
                      <div className="flex items-center gap-2 p-3 rounded-xl mb-3 bg-[#0f0f17] border border-green-900/50"><div className="w-2 h-2 rounded-full bg-green-500" /><span className="text-sm text-gray-300">Lock is enabled</span></div>
                      <div className="flex gap-2">
                        <input type="password" placeholder="Current PIN" value={lockRemovePin} onChange={(e) => setLockRemovePin(e.target.value)} className="flex-1 px-3 py-2 rounded-xl text-sm focus:outline-none bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc]" />
                        <button onClick={handleRemoveLock} className="px-4 py-2 rounded-xl text-sm bg-red-600 hover:bg-red-700">Remove Lock</button>
                      </div>
                    </div>
                  ) : (
                    <div className="flex gap-2">
                      <input type="password" placeholder="New PIN (min 4)" value={lockNewPin} onChange={(e) => setLockNewPin(e.target.value)} className="flex-1 px-3 py-2 rounded-xl text-sm focus:outline-none bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc]" />
                      <input type="password" placeholder="Confirm PIN" value={lockConfirmPin} onChange={(e) => setLockConfirmPin(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter') handleSetLock(); }} className="flex-1 px-3 py-2 rounded-xl text-sm focus:outline-none bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc]" />
                      <button onClick={handleSetLock} className="px-4 py-2 rounded-xl text-sm bg-[#967abc] hover:bg-[#967abc]/80">Set Lock</button>
                    </div>
                  )}
                </div>
                {hasLock && (
                  <div className="border-t border-[#1d1b2d] pt-5">
                    <h3 className="text-sm font-semibold uppercase tracking-wider text-[#9e98aa] mb-1">Safe Mode PIN</h3>
                    <p className="text-xs text-[#4c4b5a] mb-3">A separate PIN that opens the app showing only safe-rated content. No visible indicator.</p>
                    <div className="flex gap-2">
                      <input type="password" placeholder="Safe PIN (min 4)" value={safePinInput} onChange={(e) => setSafePinInput(e.target.value)} className="flex-1 px-3 py-2 rounded-xl text-sm focus:outline-none bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc]" />
                      <button onClick={async () => { if (safePinInput.length < 4) { toast("PIN must be at least 4 characters.", "error"); return; } try { await invoke("set_safe_pin", { pin: safePinInput }); setSafePinInput(''); toast("Safe mode PIN set.", "success"); } catch (e) { toast(String(e), "error"); } }} className="px-4 py-2 rounded-xl text-sm bg-[#967abc] hover:bg-[#967abc]/80">Set</button>
                      <button onClick={async () => { if (!safePinInput) { toast("Enter current safe PIN to remove.", "error"); return; } try { await invoke("clear_safe_pin", { pin: safePinInput }); setSafePinInput(''); toast("Safe mode PIN removed.", "success"); } catch (e) { toast(String(e), "error"); } }} className="px-4 py-2 rounded-xl text-sm bg-red-600 hover:bg-red-700">Remove</button>
                    </div>
                  </div>
                )}
              </>
            )}

            {/* MAINTENANCE TAB */}
            {settingsTab === 'maintenance' && (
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

                {/* e621 sync */}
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

                {/* FA Sync */}
                {devToolsEnabled && (
                  <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-3 mt-3">
                    <h4 className="text-xs font-semibold uppercase tracking-wider text-[#9e98aa] mb-2">FurAffinity Sync</h4>
                    <div className="flex gap-2 items-center">
                      <input type="text" placeholder="Limit (optional)" value={faLimit} onChange={(e) => setFaLimit(e.target.value)} className="flex-1 px-3 py-2 rounded-xl text-sm focus:outline-none bg-[#0f0f17] border border-[#1d1b2d] focus:border-[#967abc]" />
                      <button onClick={startFaSync} disabled={faStatus?.running || (!faCredsSet && !isEditingFA)} className="px-4 py-2 rounded-xl text-sm bg-[#967abc] hover:bg-[#967abc]/80 disabled:opacity-40 disabled:cursor-not-allowed">{faStatus?.running ? "Syncing..." : "Start"}</button>
                      {faStatus?.running && <button onClick={cancelFaSync} className="px-3 py-2 rounded-xl text-sm bg-red-600 hover:bg-red-700">Stop</button>}
                    </div>
                    {faStatus && (faStatus.running || faStatus.scanned > 0 || faStatus.last_error || faStatus.current_message) && (
                      <div className="mt-3 text-xs text-[#9e98aa] space-y-0.5">
                        <div>{faStatus.current_message}</div>
                        <div>Scanned: {faStatus.scanned} • Skip URL: {faStatus.skipped_url} • Skip MD5: {faStatus.skipped_md5}</div>
                        <div className="text-purple-400">Upgraded to e621: {faStatus.upgraded}</div>
                        <div className="text-green-400">FA Exclusives: {faStatus.imported}</div>
                        <div>Errors: {faStatus.errors}</div>
                        {faStatus.last_error && <div className="text-red-300 break-words">Error: {faStatus.last_error}</div>}
                      </div>
                    )}
                  </div>
                )}

                {/* Twitter Sync */}
                {devToolsEnabled && (
                  <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-3 mt-3">
                    <h4 className="text-xs font-semibold uppercase tracking-wider text-[#9e98aa] mb-2">Twitter Bookmark Sync</h4>
                    <div className="flex gap-2 items-center">
                      <input type="text" placeholder="Limit (optional)" value={twitterLimit} onChange={(e) => setTwitterLimit(e.target.value)} className="flex-1 px-3 py-2 rounded-xl text-sm focus:outline-none bg-[#0f0f17] border border-[#1d1b2d] focus:border-[#967abc]" />
                      <button onClick={startTwitterSync} disabled={twitterStatus?.running || (!twitterCredsSet && !isEditingTwitter)} className="px-4 py-2 rounded-xl text-sm bg-[#967abc] hover:bg-[#967abc]/80 disabled:opacity-40 disabled:cursor-not-allowed">{twitterStatus?.running ? "Syncing..." : "Start"}</button>
                      {twitterStatus?.running && <button onClick={cancelTwitterSync} className="px-3 py-2 rounded-xl text-sm bg-red-600 hover:bg-red-700">Stop</button>}
                    </div>
                    {twitterStatus && (twitterStatus.running || twitterStatus.scanned > 0 || twitterStatus.last_error || twitterStatus.current_message) && (
                      <div className="mt-3 text-xs text-[#9e98aa] space-y-0.5">
                        {twitterStatus.current_message && !twitterStatus.last_error && <div>{twitterStatus.current_message}</div>}
                        {twitterStatus.last_error && <div className="text-red-300 break-words whitespace-pre-wrap">Error: {twitterStatus.last_error}</div>}
                        <div>Scanned: {twitterStatus.scanned} • Imported: {twitterStatus.imported} • Skipped: {twitterStatus.skipped}</div>
                        <div>Errors: {twitterStatus.errors}</div>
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
                      <p className="text-xs text-[#4c4b5a] mt-1">Check FurAffinity and local imports against e621 by MD5 and visual similarity (IQDB). Imports tags, scores, and sources. Upgrades to the higher-resolution version when available.</p>
                    </div>
                    <button onClick={startFaUpgrade} disabled={!!faUpgradeStatus?.running || !e621CredInfo.has_api_key} className="px-3 py-1.5 rounded-lg text-xs font-medium bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#9e98aa] hover:text-white disabled:opacity-40 flex items-center gap-1.5 flex-shrink-0 ml-3">
                      {faUpgradeStatus?.running ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Star className="w-3.5 h-3.5" />}
                      {faUpgradeStatus?.running ? 'Checking...' : 'Start'}
                    </button>
                    {faUpgradeStatus?.running && <button onClick={cancelFaUpgrade} className="px-3 py-1.5 rounded-lg text-xs font-medium bg-red-600 hover:bg-red-700 text-white flex items-center gap-1.5">Stop</button>}
                  </div>
                  {faUpgradeStatus && (
                    <div className="mt-3">
                      {faUpgradeStatus.running && faUpgradeStatus.total > 0 && (
                        <div>
                          <div className="flex justify-between text-[10px] text-[#9e98aa] mb-1"><span>{faUpgradeStatus.message}</span><span>{faUpgradeStatus.current}/{faUpgradeStatus.total} {(() => { const eta = formatETA(faUpgradeStatus.started_at, faUpgradeStatus.current, faUpgradeStatus.total); return eta ? ` • ${eta}` : ''; })()}</span></div>
                          <div className="w-full h-1.5 bg-[#0f0f17] rounded-full overflow-hidden"><div className="h-full bg-purple-500 transition-all duration-300" style={{ width: `${(faUpgradeStatus.current / faUpgradeStatus.total) * 100}%` }} /></div>
                        </div>
                      )}
                      {!faUpgradeStatus.running && faUpgradeStatus.message && <div className="text-xs text-[#9e98aa]">{faUpgradeStatus.message}</div>}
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
            )}
            {/* STATS TAB */}
            {settingsTab === 'stats' && (
              <StatsTab
                safeMode={safeMode}
                onSearchTag={(tag) => {
                  setShowSettings(false);
                  onStatsSearchTag(tag);
                }}
              />
            )}
          </div>
        </div>
      </div>
    </div>
  );
}