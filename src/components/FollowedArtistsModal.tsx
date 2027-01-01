/** In-app modal listing all followed e621 artists with local library counts, quick follow, and jump actions. */
import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  UserCheck,
  UserPlus,
  UserMinus,
  Search,
  Database,
  Rss,
  RefreshCw,
  ExternalLink,
  Loader2,
  X,
} from "lucide-react";
import type { E621TagSubscription } from "../types";
import { normalizeArtistTag } from "../hooks/useFollowedArtists";

export interface FollowedArtistsModalProps {
  open: boolean;
  subscriptions: E621TagSubscription[];
  loading: boolean;
  busyArtists: Record<string, boolean>;
  safeMode: boolean;
  hasE621Creds: boolean;
  onClose: () => void;
  onRefresh: () => Promise<void>;
  onToggleFollow: (artistTag: string) => Promise<void>;
  onViewInLibrary: (artistTag: string) => void;
  onViewInDiscover: (artistTag: string) => void;
  onOpenExternalUrl: (url: string) => void;
}

export function FollowedArtistsModal({
  open,
  subscriptions,
  loading,
  busyArtists,
  safeMode,
  hasE621Creds,
  onClose,
  onRefresh,
  onToggleFollow,
  onViewInLibrary,
  onViewInDiscover,
  onOpenExternalUrl,
}: FollowedArtistsModalProps) {
  const [filter, setFilter] = useState("");
  const [newArtist, setNewArtist] = useState("");
  const [sortBy, setSortBy] = useState<"alpha" | "local">("local");
  const [localCounts, setLocalCounts] = useState<Record<string, number>>({});
  const [loadingCounts, setLoadingCounts] = useState(false);

  // TailBurrow exposes tag subscriptions for artists (category 1), while also showing
  // any artist subscription even if e621 hasn't categorized it yet only if category === 1.
  const artistSubs = useMemo(
    () => subscriptions.filter((s) => s.category === 1),
    [subscriptions],
  );

  useEffect(() => {
    if (!open || artistSubs.length === 0) {
      setLocalCounts({});
      return;
    }
    let active = true;
    setLoadingCounts(true);
    const names = artistSubs.map((s) => normalizeArtistTag(s.tag_name));
    invoke<Record<string, number>>("get_artist_local_counts", { artists: names, safeMode })
      .then((counts) => {
        if (active && counts) setLocalCounts(counts);
      })
      .catch(() => {
        if (active) setLocalCounts({});
      })
      .finally(() => {
        if (active) setLoadingCounts(false);
      });
    return () => {
      active = false;
    };
  }, [open, artistSubs, safeMode]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  const filtered = useMemo(() => {
    const q = filter.trim().toLowerCase();
    const list = q
      ? artistSubs.filter((s) => s.tag_name.toLowerCase().includes(q))
      : [...artistSubs];
    if (sortBy === "local") {
      list.sort((a, b) => {
        const ca = localCounts[normalizeArtistTag(a.tag_name)] ?? 0;
        const cb = localCounts[normalizeArtistTag(b.tag_name)] ?? 0;
        if (cb !== ca) return cb - ca;
        return a.tag_name.localeCompare(b.tag_name);
      });
    } else {
      list.sort((a, b) => a.tag_name.localeCompare(b.tag_name));
    }
    return list;
  }, [artistSubs, filter, sortBy, localCounts]);

  if (!open) return null;

  const handleFollowNew = async () => {
    const clean = newArtist.trim();
    if (!clean) return;
    await onToggleFollow(clean);
    setNewArtist("");
  };

  return (
    <div className="fixed inset-0 z-[70] flex items-center justify-center p-4">
      <div className="absolute inset-0 bg-black/60" onClick={onClose} />
      <div className="relative z-10 w-full max-w-2xl max-h-[82vh] flex flex-col rounded-xl bg-[#161621] border border-[#1d1b2d] shadow-2xl overflow-hidden">
        {/* Header */}
        <div className="flex items-center justify-between px-5 py-4 border-b border-[#1d1b2d] flex-shrink-0">
          <div className="flex items-center gap-2">
            <UserCheck className="w-4 h-4 text-emerald-400" />
            <h2 className="text-base font-semibold text-white">Followed Artists</h2>
            <span className="text-xs font-mono px-2 py-0.5 rounded-full bg-[#1c1b26] border border-[#1d1b2d] text-[#9e98aa]">
              {artistSubs.length}
            </span>
          </div>
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={onRefresh}
              disabled={loading || !hasE621Creds}
              title="Refresh followed artists from e621"
              className="p-1.5 rounded-lg text-[#9e98aa] hover:text-white hover:bg-[#1d1b2d] disabled:opacity-40"
            >
              <RefreshCw className={`w-4 h-4 ${loading ? "animate-spin" : ""}`} />
            </button>
            <button
              type="button"
              onClick={() => onOpenExternalUrl("https://e621.net/tag_subscriptions")}
              title="Open e621.net/tag_subscriptions"
              className="px-2.5 py-1 rounded-lg text-xs text-[#d4c2ef] bg-[#1c1b26] hover:bg-[#1d1b2d] border border-[#1d1b2d] flex items-center gap-1"
            >
              <ExternalLink className="w-3.5 h-3.5" />
              e621
            </button>
            <button type="button" onClick={onClose} className="p-1.5 text-[#9e98aa] hover:text-white">
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Quick follow & filter controls */}
        <div className="px-5 py-3 border-b border-[#1d1b2d] space-y-2.5 flex-shrink-0 bg-[#131320]/70">
          <div className="flex gap-2">
            <input
              type="text"
              value={newArtist}
              onChange={(e) => setNewArtist(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") handleFollowNew();
              }}
              placeholder="Follow an e621 artist tag…"
              disabled={!hasE621Creds}
              className="flex-1 px-3 py-1.5 rounded-xl text-sm bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc] focus:outline-none text-white placeholder-[#6f6a80] disabled:opacity-40"
            />
            <button
              type="button"
              onClick={handleFollowNew}
              disabled={!newArtist.trim() || !hasE621Creds}
              className="px-3 py-1.5 rounded-xl text-xs font-medium bg-[#967abc] hover:bg-[#967abc]/80 text-white disabled:opacity-40 flex items-center gap-1.5"
            >
              <UserPlus className="w-3.5 h-3.5" />
              Follow
            </button>
          </div>
          <div className="flex items-center gap-2">
            <div className="relative flex-1">
              <Search className="w-3.5 h-3.5 text-[#6f6a80] absolute left-3 top-1/2 -translate-y-1/2" />
              <input
                type="text"
                value={filter}
                onChange={(e) => setFilter(e.target.value)}
                placeholder="Filter followed artists…"
                className="w-full pl-8 pr-3 py-1.5 rounded-xl text-xs bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc] focus:outline-none text-white placeholder-[#6f6a80]"
              />
            </div>
            <div className="flex rounded-xl overflow-hidden border border-[#1d1b2d] text-xs">
              <button
                type="button"
                onClick={() => setSortBy("local")}
                className={`px-2.5 py-1.5 transition-colors ${
                  sortBy === "local" ? "bg-[#967abc] text-white" : "bg-[#1c1b26] text-[#9e98aa] hover:text-white"
                }`}
              >
                Most Local
              </button>
              <button
                type="button"
                onClick={() => setSortBy("alpha")}
                className={`px-2.5 py-1.5 transition-colors ${
                  sortBy === "alpha" ? "bg-[#967abc] text-white" : "bg-[#1c1b26] text-[#9e98aa] hover:text-white"
                }`}
              >
                A–Z
              </button>
            </div>
          </div>
        </div>

        {/* List */}
        <div className="flex-1 overflow-y-auto p-4">
          {!hasE621Creds ? (
            <div className="text-center py-12 text-xs text-[#9e98aa]">
              Configure your e621 credentials in Settings to view and manage followed artists.
            </div>
          ) : loading && artistSubs.length === 0 ? (
            <div className="flex flex-col items-center justify-center py-14 gap-2 text-[#9e98aa]">
              <Loader2 className="w-6 h-6 animate-spin text-[#967abc]" />
              <span className="text-xs">Loading subscriptions from e621…</span>
            </div>
          ) : filtered.length === 0 ? (
            <div className="text-center py-12 text-xs text-[#6f6a80]">
              {artistSubs.length === 0
                ? "You aren't following any e621 artists yet. Enter an artist tag above or click Follow on any post."
                : "No followed artists match your filter."}
            </div>
          ) : (
            <div className="space-y-1.5">
              {filtered.map((sub) => {
                const norm = normalizeArtistTag(sub.tag_name);
                const count = localCounts[norm] ?? 0;
                const busy = !!busyArtists[norm];
                return (
                  <div
                    key={sub.id}
                    className="flex items-center justify-between gap-2 px-3 py-2 rounded-xl bg-[#1c1b26] border border-[#1d1b2d] hover:border-[#2e2b42] transition-colors"
                  >
                    <div className="min-w-0 flex items-center gap-2">
                      <span className="text-sm font-medium text-yellow-300 truncate">{sub.tag_name}</span>
                      <span className="text-[11px] font-mono px-2 py-0.5 rounded-full bg-[#0f0f17] text-[#9e98aa] flex-shrink-0">
                        {loadingCounts ? "…" : `${count} local`}
                      </span>
                    </div>
                    <div className="flex items-center gap-1.5 flex-shrink-0">
                      <button
                        type="button"
                        onClick={() => {
                          onClose();
                          onViewInLibrary(sub.tag_name);
                        }}
                        title={`Search ${sub.tag_name} in Local Library`}
                        className="px-2 py-1 rounded-lg text-xs bg-[#0f0f17] hover:bg-[#1d1b2d] text-[#c7c2d2] hover:text-white flex items-center gap-1 transition-colors"
                      >
                        <Database className="w-3 h-3 text-[#967abc]" />
                        Library
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          onClose();
                          onViewInDiscover(sub.tag_name);
                        }}
                        title={`Search ${sub.tag_name} in Discover`}
                        className="px-2 py-1 rounded-lg text-xs bg-[#0f0f17] hover:bg-[#1d1b2d] text-[#c7c2d2] hover:text-white flex items-center gap-1 transition-colors"
                      >
                        <Rss className="w-3 h-3 text-sky-400" />
                        Discover
                      </button>
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => onToggleFollow(sub.tag_name)}
                        title={`Unfollow ${sub.tag_name}`}
                        className="p-1.5 rounded-lg bg-[#0f0f17] hover:bg-red-900/50 text-[#9e98aa] hover:text-red-200 disabled:opacity-40 transition-colors"
                      >
                        {busy ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <UserMinus className="w-3.5 h-3.5" />}
                      </button>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
