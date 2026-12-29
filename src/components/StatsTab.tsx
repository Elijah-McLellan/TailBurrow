/** Settings -> Stats dashboard showing library charts, top artists, unusual tags, and cache size. */
import { useEffect, useState, useCallback } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  BarChart3,
  HardDrive,
  Users,
  Sparkles,
  Trophy,
  RefreshCw,
  Loader2,
  Star,
  Tag,
  Film,
  Image as ImageIcon,
  Calendar,
} from "lucide-react";
import type { LibraryDetailedStats, NamedCount, MonthBucket } from "../types";

function formatBytes(bytes: number): string {
  if (bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.min(units.length - 1, Math.floor(Math.log(bytes) / Math.log(1024)));
  const val = bytes / Math.pow(1024, i);
  return `${val >= 100 || i === 0 ? val.toFixed(0) : val.toFixed(val >= 10 ? 1 : 2)} ${units[i]}`;
}

function ColumnChart({
  title,
  subtitle,
  buckets,
  accent = "#967abc",
}: {
  title: string;
  subtitle: string;
  buckets: MonthBucket[];
  accent?: string;
}) {
  const [hovered, setHovered] = useState<number | null>(null);
  if (buckets.length === 0) return null;

  const maxVal = Math.max(1, ...buckets.map((b) => b.count));
  const chartH = 110;
  const barGap = 6;
  const vbW = Math.max(240, buckets.length * 36);
  const barW = Math.max(12, (vbW - barGap * (buckets.length - 1)) / buckets.length);

  return (
    <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-4">
      <div className="flex items-center justify-between mb-3">
        <div>
          <h4 className="text-xs font-semibold uppercase tracking-wider text-[#9e98aa] flex items-center gap-1.5">
            <Calendar className="w-3.5 h-3.5 text-[#967abc]" />
            {title}
          </h4>
          <p className="text-[11px] text-[#4c4b5a] mt-0.5">{subtitle}</p>
        </div>
        {hovered !== null && buckets[hovered] && (
          <div className="text-xs font-mono px-2 py-0.5 rounded bg-[#0f0f17] border border-[#1d1b2d] text-white">
            {buckets[hovered].label}: <span className="text-[#967abc] font-bold">{buckets[hovered].count}</span>
          </div>
        )}
      </div>

      <svg viewBox={`0 0 ${vbW} ${chartH + 22}`} className="w-full h-36 overflow-visible">
        <defs>
          <linearGradient id={`barGrad-${title.replace(/\s+/g, "")}`} x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor={accent} stopOpacity="0.95" />
            <stop offset="100%" stopColor={accent} stopOpacity="0.35" />
          </linearGradient>
        </defs>
        {[0.25, 0.5, 0.75, 1].map((frac) => (
          <line
            key={frac}
            x1={0}
            x2={vbW}
            y1={chartH * (1 - frac)}
            y2={chartH * (1 - frac)}
            stroke="#2a283d"
            strokeDasharray="2 3"
            strokeWidth="0.7"
          />
        ))}
        {buckets.map((b, i) => {
          const h = Math.max(3, (b.count / maxVal) * (chartH - 14));
          const x = i * (barW + barGap);
          const y = chartH - h;
          const isHov = hovered === i;
          return (
            <g
              key={b.label}
              onMouseEnter={() => setHovered(i)}
              onMouseLeave={() => setHovered(null)}
              className="cursor-default"
            >
              <rect
                x={x}
                y={y}
                width={barW}
                height={h}
                rx={4}
                fill={isHov ? "#c9a3e8" : `url(#barGrad-${title.replace(/\s+/g, "")})`}
              />
              <text
                x={x + barW / 2}
                y={y - 4}
                textAnchor="middle"
                fontSize="9"
                fill={isHov ? "#ffffff" : "#9e98aa"}
                className="font-mono select-none"
              >
                {b.count}
              </text>
              <text
                x={x + barW / 2}
                y={chartH + 14}
                textAnchor="middle"
                fontSize="9"
                fill="#6f6a80"
                className="font-mono select-none"
              >
                {b.label.length === 7 ? b.label.slice(2) : b.label}
              </text>
            </g>
          );
        })}
      </svg>
    </div>
  );
}

function RankedBars({
  title,
  items,
  barColor,
  textColor,
  onSelectTag,
  emptyLabel = "No data yet",
}: {
  title: string;
  items: NamedCount[];
  barColor: string;
  textColor: string;
  onSelectTag: (tag: string) => void;
  emptyLabel?: string;
}) {
  const maxVal = Math.max(1, ...items.map((i) => i.count));
  return (
    <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-4">
      <h4 className="text-xs font-semibold uppercase tracking-wider text-[#9e98aa] mb-3">{title}</h4>
      {items.length === 0 ? (
        <p className="text-xs text-[#4c4b5a]">{emptyLabel}</p>
      ) : (
        <div className="space-y-2">
          {items.map((entry, idx) => {
            const pct = Math.max(4, Math.round((entry.count / maxVal) * 100));
            return (
              <button
                key={entry.name}
                type="button"
                onClick={() => onSelectTag(entry.name)}
                title={`Search "${entry.name}" in Library`}
                className="w-full text-left group"
              >
                <div className="flex items-center justify-between text-xs mb-0.5 gap-2">
                  <span className={`truncate group-hover:underline ${textColor}`}>
                    <span className="text-[#4c4b5a] font-mono mr-1.5">{idx + 1}.</span>
                    {entry.name}
                  </span>
                  <span className="text-[11px] font-mono text-[#9e98aa] flex-shrink-0">{entry.count}</span>
                </div>
                <div className="w-full h-1.5 rounded-full bg-[#0f0f17] overflow-hidden">
                  <div
                    className={`h-full rounded-full ${barColor} transition-all duration-300`}
                    style={{ width: `${pct}%` }}
                  />
                </div>
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}

export function StatsTab({
  safeMode,
  libraryRoot,
  onSearchTag,
}: {
  safeMode: boolean;
  libraryRoot: string;
  onSearchTag: (tag: string) => void;
}) {
  const [stats, setStats] = useState<LibraryDetailedStats | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const loadStats = useCallback(async (forceRefresh = false) => {
    setLoading(true);
    setError(null);
    try {
      const data = await invoke<LibraryDetailedStats>("get_library_detailed_stats", {
        safeMode,
        forceRefresh,
      });
      setStats(data);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  }, [safeMode, libraryRoot]);

  useEffect(() => {
    setStats(null);
    loadStats(false);
  }, [loadStats]);

  // Receive non-blocking HDD disk-size updates once the background scan finishes
  useEffect(() => {
    let active = true;
    const unlistenPromise = listen<{
      safe_mode: boolean;
      library_root: string;
      media_bytes: number;
      thumb_cache_bytes: number;
      remote_cache_bytes: number;
    }>("stats-storage-updated", (event) => {
      if (!active || event.payload.safe_mode !== safeMode || event.payload.library_root !== libraryRoot) return;
      setStats((prev) =>
        prev
          ? {
              ...prev,
              media_bytes: event.payload.media_bytes,
              thumb_cache_bytes: event.payload.thumb_cache_bytes,
              remote_cache_bytes: event.payload.remote_cache_bytes,
              disk_usage_pending: false,
            }
          : prev,
      );
    });
    return () => {
      active = false;
      unlistenPromise.then((fn) => fn()).catch(() => {});
    };
  }, [safeMode, libraryRoot]);

  if (loading && !stats) {
    return (
      <div className="flex flex-col items-center justify-center py-20 text-[#9e98aa] gap-3">
        <Loader2 className="w-7 h-7 animate-spin text-[#967abc]" />
        <p className="text-xs">Crunching library statistics…</p>
      </div>
    );
  }

  if (error) {
    return (
      <div className="rounded-xl border border-red-900/50 bg-red-950/30 p-4 text-sm text-red-200">
        Failed to load stats: {error}
      </div>
    );
  }

  if (!stats || stats.total_items === 0) {
    return (
      <div className="text-center py-16 text-[#4c4b5a]">
        <BarChart3 className="w-12 h-12 mx-auto mb-3 opacity-30" />
        <p className="text-sm text-[#9e98aa]">No library items yet</p>
        <p className="text-xs mt-1">Sync favorites or import local files to unlock your library stats.</p>
      </div>
    );
  }

  const totalRated = Math.max(1, stats.rating_safe + stats.rating_questionable + stats.rating_explicit);
  const safePct = Math.round((stats.rating_safe / totalRated) * 100);
  const questPct = Math.round((stats.rating_questionable / totalRated) * 100);
  const expPct = Math.max(0, 100 - safePct - questPct);
  const totalCacheBytes = stats.thumb_cache_bytes + stats.remote_cache_bytes;

  return (
    <div className="space-y-4">
      <div className="flex items-center justify-between gap-2">
        <div className="text-xs text-[#9e98aa] flex items-center gap-2 flex-wrap">
          <span>Click any artist or tag below to jump straight to it in your library.</span>
          {stats.cached && (
            <span className="px-1.5 py-0.5 rounded bg-[#1d1b2d] text-[10px] font-mono text-[#9e98aa]">
              Cached
            </span>
          )}
        </div>
        <button
          type="button"
          onClick={() => loadStats(true)}
          disabled={loading}
          className="px-2.5 py-1.5 rounded-lg text-xs bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#9e98aa] hover:text-white flex items-center gap-1.5 disabled:opacity-40 flex-shrink-0"
        >
          <RefreshCw className={`w-3.5 h-3.5 ${loading ? "animate-spin" : ""}`} />
          Refresh
        </button>
      </div>

      {/* Hero Summary Cards */}
      <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
        <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-3">
          <div className="flex items-center justify-between text-[#9e98aa] text-[11px] mb-1">
            <span>Total Items</span>
            <ImageIcon className="w-3.5 h-3.5 text-[#967abc]" />
          </div>
          <div className="text-xl font-bold text-white font-mono">{stats.total_items.toLocaleString()}</div>
          <div className="text-[10px] text-[#6f6a80] mt-1">
            {stats.total_images} img • {stats.total_gifs} gif • {stats.total_videos} vid
          </div>
        </div>

        <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-3">
          <div className="flex items-center justify-between text-[#9e98aa] text-[11px] mb-1">
            <span>Storage</span>
            {stats.disk_usage_pending ? (
              <Loader2 className="w-3.5 h-3.5 text-emerald-400 animate-spin" />
            ) : (
              <HardDrive className="w-3.5 h-3.5 text-emerald-400" />
            )}
          </div>
          <div className="text-xl font-bold text-white font-mono">
            {stats.disk_usage_pending && stats.media_bytes === 0 ? "Scanning…" : formatBytes(stats.media_bytes)}
          </div>
          <div className="text-[10px] text-[#6f6a80] mt-1">
            {stats.disk_usage_pending ? "Updating disk usage…" : `Cache: ${formatBytes(totalCacheBytes)}`}
          </div>
        </div>

        <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-3">
          <div className="flex items-center justify-between text-[#9e98aa] text-[11px] mb-1">
            <span>Artists & Tags</span>
            <Users className="w-3.5 h-3.5 text-yellow-400" />
          </div>
          <div className="text-xl font-bold text-white font-mono">{stats.unique_artists.toLocaleString()}</div>
          <div className="text-[10px] text-[#6f6a80] mt-1">
            {stats.unique_tags.toLocaleString()} tags ({stats.avg_tags_per_item.toFixed(1)}/item)
          </div>
        </div>

        <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-3">
          <div className="flex items-center justify-between text-[#9e98aa] text-[11px] mb-1">
            <span>Avg Score</span>
            <Star className="w-3.5 h-3.5 text-amber-400" />
          </div>
          <div className="text-xl font-bold text-white font-mono">{Math.round(stats.avg_score).toLocaleString()}</div>
          <div className="text-[10px] text-[#6f6a80] mt-1">
            {stats.total_pools} comics • {stats.trashed_items} in trash
          </div>
        </div>
      </div>

      {/* Rating & Format Breakdown */}
      <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
        <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-4">
          <h4 className="text-xs font-semibold uppercase tracking-wider text-[#9e98aa] mb-2.5">Rating Split</h4>
          <div className="w-full h-3 rounded-full bg-[#0f0f17] overflow-hidden flex">
            {stats.rating_safe > 0 && (
              <div className="h-full bg-green-500" style={{ width: `${safePct}%` }} title={`Safe: ${stats.rating_safe}`} />
            )}
            {stats.rating_questionable > 0 && (
              <div className="h-full bg-yellow-500" style={{ width: `${questPct}%` }} title={`Questionable: ${stats.rating_questionable}`} />
            )}
            {stats.rating_explicit > 0 && (
              <div className="h-full bg-red-500" style={{ width: `${expPct}%` }} title={`Explicit: ${stats.rating_explicit}`} />
            )}
          </div>
          <div className="flex items-center justify-between text-[11px] mt-2.5 text-[#9e98aa]">
            <span className="flex items-center gap-1.5">
              <span className="w-2 h-2 rounded-full bg-green-500" />Safe {stats.rating_safe} ({safePct}%)
            </span>
            {!safeMode && (
              <>
                <span className="flex items-center gap-1.5">
                  <span className="w-2 h-2 rounded-full bg-yellow-500" />Q {stats.rating_questionable} ({questPct}%)
                </span>
                <span className="flex items-center gap-1.5">
                  <span className="w-2 h-2 rounded-full bg-red-500" />E {stats.rating_explicit} ({expPct}%)
                </span>
              </>
            )}
          </div>
        </div>

        <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-4">
          <h4 className="text-xs font-semibold uppercase tracking-wider text-[#9e98aa] mb-2.5 flex items-center gap-1.5">
            <Film className="w-3.5 h-3.5 text-[#967abc]" />
            Formats & Sources
          </h4>
          <div className="flex flex-wrap gap-1.5 mb-2">
            {stats.by_format.map((f) => (
              <span
                key={f.name}
                className="px-2 py-0.5 rounded-md text-[11px] font-mono bg-[#0f0f17] border border-[#1d1b2d] text-gray-200"
              >
                {f.name} <span className="text-[#967abc]">{f.count}</span>
              </span>
            ))}
          </div>
          <div className="flex flex-wrap gap-2 text-[11px] text-[#9e98aa]">
            {stats.by_source.map((s) => (
              <span key={s.name}>
                {s.name}: <strong className="text-white font-mono">{s.count}</strong>
              </span>
            ))}
          </div>
        </div>
      </div>

      {/* Charts */}
      <div className="grid grid-cols-1 gap-3">
        {stats.created_by_year.length > 1 && (
          <ColumnChart
            title="Artwork Era (Original Year)"
            subtitle="Distribution of when the artwork in your library was originally created"
            buckets={stats.created_by_year}
            accent="#967abc"
          />
        )}
        {stats.added_by_month.length > 1 && (
          <ColumnChart
            title="Archiving Activity"
            subtitle="Items added to your library per month"
            buckets={stats.added_by_month}
            accent="#38bdf8"
          />
        )}
      </div>

      {/* Hall of Fame */}
      {(stats.highest_scored || stats.most_favorited || stats.most_tagged) && (
        <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-4">
          <h4 className="text-xs font-semibold uppercase tracking-wider text-[#9e98aa] mb-3 flex items-center gap-1.5">
            <Trophy className="w-3.5 h-3.5 text-yellow-400" />
            Library Hall of Fame
          </h4>
          <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5">
            {stats.highest_scored && (
              <div className="rounded-lg bg-[#0f0f17] border border-[#1d1b2d] p-2.5">
                <div className="text-[10px] uppercase tracking-wider text-yellow-400 font-semibold">Highest Score</div>
                <div className="text-lg font-bold font-mono text-white mt-0.5">{stats.highest_scored.value.toLocaleString()}</div>
                <div className="text-[11px] text-[#9e98aa] truncate mt-0.5">
                  by {stats.highest_scored.artist} • #{stats.highest_scored.source_id}
                </div>
              </div>
            )}
            {stats.most_favorited && (
              <div className="rounded-lg bg-[#0f0f17] border border-[#1d1b2d] p-2.5">
                <div className="text-[10px] uppercase tracking-wider text-pink-400 font-semibold">Most Favorited</div>
                <div className="text-lg font-bold font-mono text-white mt-0.5">⭐ {stats.most_favorited.value.toLocaleString()}</div>
                <div className="text-[11px] text-[#9e98aa] truncate mt-0.5">
                  by {stats.most_favorited.artist} • #{stats.most_favorited.source_id}
                </div>
              </div>
            )}
            {stats.most_tagged && (
              <div className="rounded-lg bg-[#0f0f17] border border-[#1d1b2d] p-2.5">
                <div className="text-[10px] uppercase tracking-wider text-blue-300 font-semibold">Most Tagged</div>
                <div className="text-lg font-bold font-mono text-white mt-0.5">{stats.most_tagged.value} tags</div>
                <div className="text-[11px] text-[#9e98aa] truncate mt-0.5">
                  by {stats.most_tagged.artist} • #{stats.most_tagged.source_id}
                </div>
              </div>
            )}
          </div>
        </div>
      )}

      {/* Top Leaderboards */}
      <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
        <RankedBars
          title="Top Artists"
          items={stats.top_artists}
          barColor="bg-yellow-400/80"
          textColor="text-yellow-300"
          onSelectTag={onSearchTag}
        />
        <RankedBars
          title="Top General Tags"
          items={stats.top_general_tags}
          barColor="bg-blue-400/80"
          textColor="text-blue-300"
          onSelectTag={onSearchTag}
        />
        <RankedBars
          title="Top Species"
          items={stats.top_species}
          barColor="bg-red-400/80"
          textColor="text-red-300"
          onSelectTag={onSearchTag}
        />
        <RankedBars
          title="Top Characters"
          items={stats.top_characters}
          barColor="bg-green-400/80"
          textColor="text-green-300"
          onSelectTag={onSearchTag}
          emptyLabel="No character tags yet"
        />
      </div>

      {/* Unusual / Niche Tags */}
      {(stats.unusual_tags.length > 0 || stats.one_off_tags.length > 0) && (
        <div className="rounded-xl border border-[#1d1b2d] bg-[#1c1b26] p-4 space-y-4">
          {stats.unusual_tags.length > 0 && (
            <div>
              <h4 className="text-xs font-semibold uppercase tracking-wider text-[#9e98aa] flex items-center gap-1.5 mb-1">
                <Sparkles className="w-3.5 h-3.5 text-purple-300" />
                Unusual & Niche Recurring Tags
              </h4>
              <p className="text-[11px] text-[#4c4b5a] mb-2.5">
                Specific tags that keep showing up in your collection (excluding common boilerplate).
              </p>
              <div className="flex flex-wrap gap-1.5">
                {stats.unusual_tags.map((t) => {
                  const chipColor =
                    t.tag_type === "lore"
                      ? "bg-purple-500/20 text-purple-200 border-purple-500/30 hover:bg-purple-500/35"
                      : t.tag_type === "copyright"
                      ? "bg-pink-500/20 text-pink-200 border-pink-500/30 hover:bg-pink-500/35"
                      : t.tag_type === "species"
                      ? "bg-red-500/20 text-red-200 border-red-500/30 hover:bg-red-500/35"
                      : "bg-[#967abc]/20 text-[#d4c2ef] border-[#967abc]/30 hover:bg-[#967abc]/35";
                  return (
                    <button
                      key={`${t.tag_type}:${t.name}`}
                      type="button"
                      onClick={() => onSearchTag(t.name)}
                      className={`px-2.5 py-1 rounded-full text-xs border transition-colors flex items-center gap-1.5 ${chipColor}`}
                    >
                      <span>{t.name}</span>
                      <span className="text-[10px] font-mono opacity-75">×{t.count}</span>
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          {stats.one_off_tags.length > 0 && (
            <div className="border-t border-[#1d1b2d] pt-3">
              <h4 className="text-xs font-semibold uppercase tracking-wider text-[#9e98aa] flex items-center gap-1.5 mb-1">
                <Tag className="w-3.5 h-3.5 text-[#9e98aa]" />
                Deep Cuts (1-of-1 Tags)
              </h4>
              <p className="text-[11px] text-[#4c4b5a] mb-2">
                Rare tags that appear on only a single piece in your entire library.
              </p>
              <div className="flex flex-wrap gap-1.5">
                {stats.one_off_tags.map((t) => (
                  <button
                    key={`one:${t.tag_type}:${t.name}`}
                    type="button"
                    onClick={() => onSearchTag(t.name)}
                    className="px-2.5 py-0.5 rounded-full text-[11px] bg-[#0f0f17] border border-[#1d1b2d] text-[#9e98aa] hover:text-white hover:border-[#967abc] transition-colors"
                  >
                    {t.name}
                  </button>
                ))}
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
