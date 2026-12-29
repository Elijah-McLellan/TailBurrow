/** Opt-in live self-diagnosis HUD displaying FPS, memory, WebKit stats, and recent diagnostics. */
import { useEffect, useState, useCallback, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Bug, Copy, Minus, Plus, RefreshCw, X } from "lucide-react";

interface LiveMetrics {
  fps: number;
  domNodes: number;
  imgCount: number;
  videoCount: number;
  activeVideo: {
    resolution: string;
    time: string;
    readyState: number;
    dropped: string;
    srcKind: string;
  } | null;
}

interface BackendDiag {
  app_version?: string;
  platform?: {
    os?: string;
    arch?: string;
    cpu_threads?: number;
    wayland?: boolean;
    gst_plugin_feature_rank?: string | null;
  };
  codecs?: {
    ffmpeg_available?: boolean;
    av1_fast_decoder?: string | null;
    vaapi_available?: boolean;
  };
  library?: {
    active_items?: number;
    unique_tags?: number;
    db_bytes?: number;
    thumb_cache_bytes?: number;
    remote_cache_bytes?: number;
  };
  recent_events?: Array<{
    timestamp: string;
    category: string;
    duration_ms: number;
    detail: string;
  }>;
}

export function DebugOverlay({
  enabled,
  safeMode,
  onDisable,
  toast,
}: {
  enabled: boolean;
  safeMode: boolean;
  onDisable: () => void;
  toast: (msg: string, type?: "info" | "error" | "success") => void;
}) {
  const [minimized, setMinimized] = useState(false);
  const [live, setLive] = useState<LiveMetrics>({
    fps: 0,
    domNodes: 0,
    imgCount: 0,
    videoCount: 0,
    activeVideo: null,
  });
  const [backend, setBackend] = useState<BackendDiag | null>(null);
  const [rawReport, setRawReport] = useState<string>("");
  const [refreshing, setRefreshing] = useState(false);
  const framesRef = useRef(0);

  const refreshBackend = useCallback(async () => {
    setRefreshing(true);
    try {
      const json = await invoke<string>("get_diagnostic_report", { safeMode });
      setRawReport(json);
      setBackend(JSON.parse(json) as BackendDiag);
    } catch {
      /* ignore */
    } finally {
      setRefreshing(false);
    }
  }, [safeMode]);

  useEffect(() => {
    setRawReport("");
    setBackend(null);
  }, [safeMode]);

  useEffect(() => {
    if (!enabled) return;
    refreshBackend();
    let rafId = 0;
    const tick = () => {
      framesRef.current += 1;
      rafId = requestAnimationFrame(tick);
    };
    rafId = requestAnimationFrame(tick);

    const interval = setInterval(() => {
      const fps = framesRef.current;
      framesRef.current = 0;
      const videos = Array.from(document.querySelectorAll("video"));
      const playing = videos.find((v) => !v.paused && v.readyState > 0) || videos[0] || null;
      let activeVideo: LiveMetrics["activeVideo"] = null;
      if (playing) {
        const q = typeof playing.getVideoPlaybackQuality === "function"
          ? playing.getVideoPlaybackQuality()
          : null;
        const dropped = q
          ? `${q.droppedVideoFrames}/${q.totalVideoFrames}`
          : "n/a";
        const src = playing.currentSrc || playing.src || "";
        const srcKind = src.startsWith("http://127.0.0.1")
          ? "MediaServer (local)"
          : src.startsWith("asset:")
          ? "asset://"
          : src.startsWith("https://")
          ? "remote HTTPS"
          : "other";
        activeVideo = {
          resolution:
            playing.videoWidth > 0
              ? `${playing.videoWidth}×${playing.videoHeight}`
              : "loading",
          time: `${playing.currentTime.toFixed(1)}s / ${
            Number.isFinite(playing.duration) ? playing.duration.toFixed(1) + "s" : "?"
          }`,
          readyState: playing.readyState,
          dropped,
          srcKind,
        };
      }
      setLive({
        fps,
        domNodes: document.getElementsByTagName("*").length,
        imgCount: document.getElementsByTagName("img").length,
        videoCount: videos.length,
        activeVideo,
      });
    }, 1000);

    return () => {
      cancelAnimationFrame(rafId);
      clearInterval(interval);
    };
  }, [enabled, refreshBackend]);

  if (!enabled) return null;

  const fmtMb = (b?: number) => (b ? `${(b / (1024 * 1024)).toFixed(1)} MB` : "0 MB");

  if (minimized) {
    return (
      <div className="fixed top-14 right-3 z-40 flex items-center gap-2 px-2.5 py-1.5 rounded-xl bg-[#0c0c14]/90 border border-[#967abc]/50 text-[11px] font-mono text-gray-200 shadow-xl backdrop-blur-sm">
        <Bug className="w-3.5 h-3.5 text-[#967abc]" />
        <span>{live.fps} FPS</span>
        <span className="text-[#6f6a80]">•</span>
        <span>{live.domNodes} DOM</span>
        <button
          type="button"
          onClick={() => setMinimized(false)}
          className="p-0.5 hover:text-white text-[#9e98aa]"
          title="Expand Debug Panel"
        >
          <Plus className="w-3.5 h-3.5" />
        </button>
      </div>
    );
  }

  return (
    <div className="fixed top-14 right-3 z-40 w-80 max-h-[75vh] overflow-y-auto rounded-xl bg-[#0c0c14]/92 border border-[#967abc]/50 text-[11px] font-mono text-gray-200 shadow-2xl backdrop-blur-sm p-3 space-y-2.5">
      <div className="flex items-center justify-between border-b border-[#1d1b2d] pb-2">
        <span className="flex items-center gap-1.5 font-sans font-semibold text-xs text-[#d4c2ef]">
          <Bug className="w-3.5 h-3.5 text-[#967abc]" />
          Self-Diagnosis Debug
        </span>
        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={refreshBackend}
            className="p-1 rounded hover:bg-[#1d1b2d] text-[#9e98aa] hover:text-white"
            title="Refresh backend snapshot"
          >
            <RefreshCw className={`w-3 h-3 ${refreshing ? "animate-spin" : ""}`} />
          </button>
          <button
            type="button"
            onClick={async () => {
              try {
                const payload = rawReport || (await invoke<string>("get_diagnostic_report", { safeMode }));
                await navigator.clipboard.writeText(payload);
                toast("Debug snapshot copied to clipboard.", "success");
              } catch (e) {
                toast("Copy failed: " + String(e), "error");
              }
            }}
            className="p-1 rounded hover:bg-[#1d1b2d] text-[#9e98aa] hover:text-white"
            title="Copy JSON snapshot"
          >
            <Copy className="w-3 h-3" />
          </button>
          <button
            type="button"
            onClick={() => setMinimized(true)}
            className="p-1 rounded hover:bg-[#1d1b2d] text-[#9e98aa] hover:text-white"
            title="Minimize"
          >
            <Minus className="w-3 h-3" />
          </button>
          <button
            type="button"
            onClick={onDisable}
            className="p-1 rounded hover:bg-red-700 text-[#9e98aa] hover:text-white"
            title="Turn off debug overlay"
          >
            <X className="w-3 h-3" />
          </button>
        </div>
      </div>

      {/* Live Renderer Metrics */}
      <div className="grid grid-cols-3 gap-1.5 text-center">
        <div className="rounded-lg bg-[#161621] p-1.5 border border-[#1d1b2d]">
          <div className="text-[9px] text-[#6f6a80] uppercase">FPS</div>
          <div className={`text-xs font-bold ${live.fps < 30 ? "text-amber-300" : "text-emerald-300"}`}>
            {live.fps}
          </div>
        </div>
        <div className="rounded-lg bg-[#161621] p-1.5 border border-[#1d1b2d]">
          <div className="text-[9px] text-[#6f6a80] uppercase">DOM / Img</div>
          <div className="text-xs font-bold text-white">
            {live.domNodes} / {live.imgCount}
          </div>
        </div>
        <div className="rounded-lg bg-[#161621] p-1.5 border border-[#1d1b2d]">
          <div className="text-[9px] text-[#6f6a80] uppercase">Videos</div>
          <div className="text-xs font-bold text-sky-300">{live.videoCount}</div>
        </div>
      </div>

      {/* Active Video Diagnostics */}
      {live.activeVideo && (
        <div className="rounded-lg bg-[#161621] p-2 border border-[#1d1b2d] space-y-0.5 text-[10px]">
          <div className="text-[#967abc] font-semibold uppercase tracking-wider text-[9px]">
            Active Video
          </div>
          <div>Res: <span className="text-white">{live.activeVideo.resolution}</span> • RS: {live.activeVideo.readyState}</div>
          <div>Time: <span className="text-white">{live.activeVideo.time}</span></div>
          <div>Dropped: <span className="text-amber-200">{live.activeVideo.dropped}</span> • {live.activeVideo.srcKind}</div>
        </div>
      )}

      {/* Backend / Codecs / DB Snapshot */}
      {backend && (
        <div className="rounded-lg bg-[#161621] p-2 border border-[#1d1b2d] space-y-1 text-[10px]">
          <div className="text-[#967abc] font-semibold uppercase tracking-wider text-[9px]">
            Backend &amp; Codecs
          </div>
          <div>
            OS: <span className="text-white">{backend.platform?.os}/{backend.platform?.arch}</span>
            {backend.platform?.wayland ? " (Wayland)" : ""} • {backend.platform?.cpu_threads}T
          </div>
          <div>
            ffmpeg: <span className={backend.codecs?.ffmpeg_available ? "text-emerald-300" : "text-amber-300"}>{backend.codecs?.ffmpeg_available ? "OK" : "missing"}</span>
            {" • "}AV1: <span className={backend.codecs?.av1_fast_decoder ? "text-emerald-300" : "text-amber-300"}>{backend.codecs?.av1_fast_decoder || "aom (slow)"}</span>
            {" • "}VA: <span className={backend.codecs?.vaapi_available ? "text-emerald-300" : "text-amber-300"}>{backend.codecs?.vaapi_available ? "yes" : "no"}</span>
          </div>
          {backend.library?.active_items !== undefined && (
            <div>
              DB: <span className="text-white">{backend.library.active_items.toLocaleString()}</span> items ({fmtMb(backend.library.db_bytes)})
              {" • "}Thumbs: {fmtMb(backend.library.thumb_cache_bytes)}
            </div>
          )}
          {backend.recent_events && backend.recent_events.length > 0 && (
            <div className="pt-1 border-t border-[#1d1b2d] space-y-0.5 max-h-24 overflow-y-auto">
              <div className="text-[9px] text-[#6f6a80] uppercase">Recent Events</div>
              {backend.recent_events.slice(-6).reverse().map((ev, i) => (
                <div key={i} className="truncate text-[#c7c2d2]">
                  [{ev.category}] {ev.duration_ms}ms — {ev.detail}
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
