/** Settings → General tab: library folder, viewer defaults, ffmpeg/AV1 codecs, updates, and debug overlay. */
import { useEffect, useState, useCallback } from "react";
import {
  Trash2, RefreshCw, Film, Download, ExternalLink, FolderOpen, CheckCircle2, Loader2,
} from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import type { FfmpegStatus, UpdateCheckResult, UpdateDownloadResult } from "../../types";
import { APP_VERSION } from "../../constants";
import { DarkSelect } from "../DarkSelect";

export interface GeneralSettingsTabProps {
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
  setShowSettings: (v: boolean) => void;
  devToolsEnabled: boolean;
  setDevToolsEnabled: (v: boolean) => void;
  debugOverlayEnabled: boolean;
  setDebugOverlayEnabled: (v: boolean) => void;
  autoCheckUpdates: boolean;
  setAutoCheckUpdates: (v: boolean) => void;
  updateInfo: UpdateCheckResult | null;
  checkingUpdate: boolean;
  downloadingUpdate: boolean;
  downloadedUpdate: UpdateDownloadResult | null;
  checkForUpdates: (manual?: boolean) => Promise<void>;
  downloadRecommendedUpdate: () => Promise<void>;
  openExternalUrl: (url: string) => Promise<void>;
  setConfirmModal: (v: unknown) => void;
  toast: (msg: string, type: "info" | "error" | "success") => void;
}

export function GeneralSettingsTab({
  libraryRoot, trashCount, sortOrder, setSortOrder, itemsPerPage,
  gridColumns, blacklist, setBlacklist, setGridColumns,
  changeLibraryRoot, unloadLibrary, handlePageSizeChange, loadTrash, setShowSettings,
  devToolsEnabled, setDevToolsEnabled, debugOverlayEnabled, setDebugOverlayEnabled,
  autoCheckUpdates, setAutoCheckUpdates, updateInfo, checkingUpdate,
  downloadingUpdate, downloadedUpdate, checkForUpdates, downloadRecommendedUpdate,
  openExternalUrl, setConfirmModal, toast,
}: GeneralSettingsTabProps) {
  const [ffmpegStatus, setFfmpegStatus] = useState<FfmpegStatus | null>(null);
  const [checkingFfmpeg, setCheckingFfmpeg] = useState(false);
  const [copyingDiag, setCopyingDiag] = useState(false);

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
    if (ffmpegStatus === null) {
      refreshFfmpegStatus();
    }
  }, [ffmpegStatus, refreshFfmpegStatus]);

  const toggleDiagnostics = useCallback(async () => {
    const next = !debugOverlayEnabled;
    try {
      await invoke("set_diagnostics_enabled", { enabled: next });
      setDebugOverlayEnabled(next);
      toast(next ? "Self-diagnosis debug overlay enabled." : "Debug overlay disabled and log cleared.", "info");
    } catch (e) {
      toast("Failed to update debug setting: " + String(e), "error");
    }
  }, [debugOverlayEnabled, setDebugOverlayEnabled, toast]);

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

  return (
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
        <h3 className="text-sm font-semibold uppercase tracking-wider text-[#9e98aa]">Self-Diagnosis &amp; Developer</h3>
        <div className="p-3 rounded-xl bg-[#0f0f17] border border-[#1d1b2d] space-y-2.5">
          <label className="flex items-start gap-2.5 text-sm text-[#c7c2d2] cursor-pointer select-none">
            <button
              type="button"
              onClick={toggleDiagnostics}
              className={`mt-0.5 w-4 h-4 rounded flex-shrink-0 flex items-center justify-center border transition-colors ${debugOverlayEnabled ? 'bg-[#967abc] border-[#967abc]' : 'bg-[#1c1b26] border-[#4c4b5a] hover:border-[#967abc]'}`}
            >
              {debugOverlayEnabled && <svg className="w-3 h-3 text-white" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round" strokeLinejoin="round"><polyline points="20 6 9 17 4 12" /></svg>}
            </button>
            <span className="min-w-0">
              <span className="block text-xs font-medium text-white">Debug Overlay &amp; Self-Diagnosis Data</span>
              <span className="block text-[11px] text-[#6f6a80] mt-0.5">
                Shows a live HUD with FPS, DOM/media counts, active video decoder &amp; dropped frames, codec status, and recent local backend timings. Strictly local; excludes credentials, tags, and filenames.
              </span>
            </span>
          </label>
          {debugOverlayEnabled && (
            <div className="flex items-center gap-2 pt-1 pl-6">
              <button
                type="button"
                onClick={copyDiagnosticReport}
                disabled={copyingDiag}
                className="px-2.5 py-1 rounded-lg text-xs bg-[#1d1b2d] hover:bg-[#4c4b5a] text-gray-200 disabled:opacity-40"
              >
                {copyingDiag ? "Copying…" : "Copy Debug Snapshot"}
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
  );
}
