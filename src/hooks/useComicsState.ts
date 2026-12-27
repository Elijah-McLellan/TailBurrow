/** Comics/Pools library, reader pagination, bookmarks, and scroll restoration state hook. */
import { useState, useEffect, useRef, useCallback, useMemo } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { PoolInfo, PoolPost, PoolPostsPage } from "../types";

export type ComicProgressEntry = {
  lastPage: number; // 0-based index
  totalPages: number;
  bookmarkedPage?: number;
  updatedAt: number;
};

export type ComicReadingMode = "strip" | "single";

const COMIC_PROGRESS_KEY = "tailburrow_comic_progress_v1";
const COMIC_MODE_KEY = "tailburrow_comic_mode";
const POOL_PAGE_SIZE = 50;
const MAX_CACHED_POOLS = 3;

function putBoundedPoolCache(
  prev: Record<number, { posts: PoolPost[]; total: number }>,
  poolId: number,
  entry: { posts: PoolPost[]; total: number },
): Record<number, { posts: PoolPost[]; total: number }> {
  const next: Record<number, { posts: PoolPost[]; total: number }> = {};
  const keys = Object.keys(prev)
    .map(Number)
    .filter((k) => k !== poolId);
  const keep = keys.slice(-(MAX_CACHED_POOLS - 1));
  for (const k of keep) {
    next[k] = prev[k];
  }
  next[poolId] = entry;
  return next;
}

function loadStoredProgress(): Record<number, ComicProgressEntry> {
  try {
    const raw = localStorage.getItem(COMIC_PROGRESS_KEY);
    if (!raw) return {};
    return JSON.parse(raw) as Record<number, ComicProgressEntry>;
  } catch {
    return {};
  }
}

export function useComicsState(
  itemsPerPage: number,
  libraryRoot: string,
  safeMode: boolean,
  toast: (msg: string, type?: "info" | "error" | "success") => void,
) {
  const [pools, setPools] = useState<PoolInfo[]>([]);
  const poolsRef = useRef<PoolInfo[]>([]);
  useEffect(() => {
    poolsRef.current = pools;
  }, [pools]);

  const [comicVisibleCount, setComicVisibleCount] = useState(itemsPerPage);
  const [comicSearchInput, setComicSearchInput] = useState("");
  const [bookmarkedOnly, setBookmarkedOnly] = useState(false);
  const [selectedPool, setSelectedPool] = useState<PoolInfo | null>(null);
  const [poolPosts, setPoolPosts] = useState<PoolPost[]>([]);
  const [poolPostsLoading, setPoolPostsLoading] = useState(false);
  const [poolPostsLoadingMore, setPoolPostsLoadingMore] = useState(false);
  const [poolPostsTotal, setPoolPostsTotal] = useState(0);
  const [comicScale, setComicScale] = useState(100);
  const [comicAutoscroll, setComicAutoscroll] = useState(false);
  const [comicAutoscrollSpeed, setComicAutoscrollSpeed] = useState(1);
  const [poolPostsCache, setPoolPostsCache] = useState<
    Record<number, { posts: PoolPost[]; total: number }>
  >({});

  const [readingMode, setReadingMode] = useState<ComicReadingMode>(() =>
    localStorage.getItem(COMIC_MODE_KEY) === "single" ? "single" : "strip",
  );
  useEffect(() => {
    localStorage.setItem(COMIC_MODE_KEY, readingMode);
  }, [readingMode]);

  const [currentPageIndex, setCurrentPageIndex] = useState(0);
  const [comicProgress, setComicProgress] =
    useState<Record<number, ComicProgressEntry>>({});

  // Load permanent bookmarks & reading progress from SQLite whenever the library root changes,
  // migrating any legacy localStorage entries into SQLite automatically.
  useEffect(() => {
    if (!libraryRoot) {
      setComicProgress({});
      return;
    }
    let active = true;
    invoke<Record<string, ComicProgressEntry>>("load_comic_progress")
      .then((dbRows) => {
        if (!active) return;
        const merged: Record<number, ComicProgressEntry> = {};
        for (const [k, v] of Object.entries(dbRows || {})) {
          const pid = Number(k);
          if (!Number.isNaN(pid)) merged[pid] = v;
        }
        // One-time migration of any older localStorage progress/bookmarks not yet in SQLite
        const legacy = loadStoredProgress();
        const toMigrate: Array<[number, ComicProgressEntry]> = [];
        for (const [k, v] of Object.entries(legacy)) {
          const pid = Number(k);
          if (Number.isNaN(pid)) continue;
          const existing = merged[pid];
          if (!existing || (v.bookmarkedPage !== undefined && existing.bookmarkedPage === undefined)) {
            const entry: ComicProgressEntry = existing
              ? { ...existing, bookmarkedPage: v.bookmarkedPage }
              : v;
            merged[pid] = entry;
            toMigrate.push([pid, entry]);
          }
        }
        setComicProgress(merged);
        try {
          localStorage.setItem(COMIC_PROGRESS_KEY, JSON.stringify(merged));
        } catch {
          /* ignore */
        }
        for (const [pid, entry] of toMigrate) {
          invoke("save_comic_progress_entry", {
            poolId: pid,
            lastPage: entry.lastPage,
            totalPages: entry.totalPages,
            bookmarkedPage: entry.bookmarkedPage ?? null,
            updatedAt: entry.updatedAt || Date.now(),
          }).catch(() => {});
        }
      })
      .catch(() => {
        if (active) setComicProgress(loadStoredProgress());
      });
    return () => {
      active = false;
    };
  }, [libraryRoot]);

  const comicContainerRef = useRef<HTMLDivElement>(null);
  const poolScrollPositions = useRef<Map<number, number>>(new Map());

  const persistProgress = useCallback(
    (
      poolId: number,
      updater: (prev: Record<number, ComicProgressEntry>) => Record<number, ComicProgressEntry>,
    ) => {
      setComicProgress((prev) => {
        const next = updater(prev);
        const updatedEntry = next[poolId];
        try {
          localStorage.setItem(COMIC_PROGRESS_KEY, JSON.stringify(next));
        } catch {
          /* ignore quota errors */
        }
        if (updatedEntry) {
          invoke("save_comic_progress_entry", {
            poolId,
            lastPage: updatedEntry.lastPage,
            totalPages: updatedEntry.totalPages,
            bookmarkedPage: updatedEntry.bookmarkedPage ?? null,
            updatedAt: updatedEntry.updatedAt,
          }).catch((e) => console.warn("Failed to save comic progress to DB:", e));
        }
        return next;
      });
    },
    [],
  );

  const updateCurrentPage = useCallback(
    (poolId: number, pageIndex: number, totalPages: number) => {
      const clamped = Math.max(0, Math.min(pageIndex, Math.max(0, totalPages - 1)));
      setCurrentPageIndex(clamped);
      persistProgress(poolId, (prev) => ({
        ...prev,
        [poolId]: {
          ...prev[poolId],
          lastPage: clamped,
          totalPages: Math.max(totalPages, prev[poolId]?.totalPages ?? 0),
          updatedAt: Date.now(),
        },
      }));
    },
    [persistProgress],
  );

  const toggleBookmarkPage = useCallback(
    (poolId: number, pageIndex: number, totalPages: number) => {
      persistProgress(poolId, (prev) => {
        const existing = prev[poolId];
        const nextBookmark = existing?.bookmarkedPage === pageIndex ? undefined : pageIndex;
        return {
          ...prev,
          [poolId]: {
            lastPage: existing?.lastPage ?? pageIndex,
            totalPages: Math.max(totalPages, existing?.totalPages ?? 0),
            bookmarkedPage: nextBookmark,
            updatedAt: Date.now(),
          },
        };
      });
    },
    [persistProgress],
  );

  const bookmarkedCount = useMemo(
    () => pools.filter((p) => comicProgress[p.pool_id]?.bookmarkedPage !== undefined).length,
    [pools, comicProgress],
  );

  const filteredPools = useMemo(() => {
    let base = pools;
    if (bookmarkedOnly) {
      base = base.filter((p) => comicProgress[p.pool_id]?.bookmarkedPage !== undefined);
    }
    if (!comicSearchInput.trim()) return base;
    const lower = comicSearchInput.toLowerCase().trim();
    if (lower.startsWith("pool:")) {
      const idStr = lower.replace("pool:", "").trim();
      return base.filter((p) => p.pool_id.toString() === idStr);
    }
    return base.filter(
      (p) => p.name.toLowerCase().includes(lower) || p.pool_id.toString() === lower,
    );
  }, [pools, comicSearchInput, bookmarkedOnly, comicProgress]);

  const visiblePools = filteredPools.slice(0, comicVisibleCount);

  const loadMoreComics = useCallback(() => {
    setComicVisibleCount((prev) => Math.min(prev + itemsPerPage, filteredPools.length));
  }, [itemsPerPage, filteredPools.length]);

  useEffect(() => {
    setComicVisibleCount(itemsPerPage);
  }, [comicSearchInput, bookmarkedOnly, itemsPerPage]);

  useEffect(() => {
    if (pools.length === 0) {
      setComicVisibleCount(itemsPerPage);
    }
  }, [pools.length, itemsPerPage]);

  // Clear cached/open comic pages whenever Safe Mode toggles so non-safe pages are never retained
  useEffect(() => {
    setSelectedPool(null);
    setPoolPosts([]);
    setPoolPostsTotal(0);
    setPoolPostsCache({});
    setComicAutoscroll(false);
    setCurrentPageIndex(0);
    if (!libraryRoot) return;
    let active = true;
    invoke<PoolInfo[]>("load_pools_cache", { safeMode })
      .then((cached) => { if (active && Array.isArray(cached)) setPools(cached); })
      .catch(() => {});
    return () => { active = false; };
  }, [safeMode, libraryRoot]);

  const openPool = useCallback(
    async (pool: PoolInfo) => {
      setSelectedPool(pool);
      const savedEntry = comicProgress[pool.pool_id];
      const resumePage = savedEntry?.lastPage ?? 0;

      const cached = poolPostsCache[pool.pool_id];
      if (cached) {
        setPoolPosts(cached.posts);
        setPoolPostsTotal(cached.total);
        setCurrentPageIndex(Math.min(resumePage, Math.max(0, cached.posts.length - 1)));
        requestAnimationFrame(() => {
          const saved = poolScrollPositions.current.get(pool.pool_id);
          if (saved && comicContainerRef.current) comicContainerRef.current.scrollTop = saved;
        });
        return;
      }

      setPoolPostsLoading(true);
      try {
        const initialLimit = Math.max(POOL_PAGE_SIZE, resumePage + 10);
        const page = await invoke<PoolPostsPage>("get_pool_posts", {
          poolId: pool.pool_id,
          limit: initialLimit,
          offset: 0,
          safeMode,
        });
        const { posts, total } = page;
        setPoolPosts(posts);
        setPoolPostsTotal(total);
        setPoolPostsCache((prev) => putBoundedPoolCache(prev, pool.pool_id, { posts, total }));
        setCurrentPageIndex(Math.min(resumePage, Math.max(0, posts.length - 1)));
        if (!safeMode && (total !== pool.post_count || !pool.post_count_exact)) {
          const next = poolsRef.current.map((p) =>
            p.pool_id === pool.pool_id ? { ...p, post_count: total, post_count_exact: true } : p,
          );
          poolsRef.current = next;
          setPools(next);
          invoke("save_pools_cache", { pools: next }).catch(console.error);
          setSelectedPool((prev) =>
            prev && prev.pool_id === pool.pool_id
              ? { ...prev, post_count: total, post_count_exact: true }
              : prev,
          );
        }
        requestAnimationFrame(() => {
          const saved = poolScrollPositions.current.get(pool.pool_id);
          if (saved && comicContainerRef.current) comicContainerRef.current.scrollTop = saved;
        });
      } catch (e) {
        toast("Failed to load pool posts: " + String(e), "error");
      } finally {
        setPoolPostsLoading(false);
      }
    },
    [poolPostsCache, comicProgress, safeMode, toast],
  );

  const loadMorePoolPosts = useCallback(async () => {
    if (!selectedPool || poolPostsLoadingMore) return;
    const cached = poolPostsCache[selectedPool.pool_id];
    if (!cached) return;
    const loadedCount = cached.posts.length;
    if (loadedCount >= cached.total) return;
    setPoolPostsLoadingMore(true);
    try {
      const page = await invoke<PoolPostsPage>("get_pool_posts", {
        poolId: selectedPool.pool_id,
        limit: POOL_PAGE_SIZE,
        offset: loadedCount,
        safeMode,
      });
      const newCache = { posts: [...cached.posts, ...page.posts], total: page.total };
      setPoolPostsCache((prev) => putBoundedPoolCache(prev, selectedPool.pool_id, newCache));
      setPoolPosts(newCache.posts);
      setPoolPostsTotal(page.total);
    } catch {
      /* ignore */
    } finally {
      setPoolPostsLoadingMore(false);
    }
  }, [selectedPool, poolPostsCache, poolPostsLoadingMore, safeMode]);

  const closePool = useCallback(() => {
    if (selectedPool && comicContainerRef.current) {
      poolScrollPositions.current.set(selectedPool.pool_id, comicContainerRef.current.scrollTop);
      setPoolPostsCache((prev) =>
        putBoundedPoolCache(prev, selectedPool.pool_id, {
          posts: poolPosts,
          total: poolPostsTotal || poolPosts.length,
        }),
      );
    }
    setSelectedPool(null);
    setPoolPosts([]);
    setComicAutoscroll(false);
  }, [selectedPool, poolPosts, poolPostsTotal]);

  const goToNextComicPage = useCallback(() => {
    if (!selectedPool) return;
    const total = poolPostsTotal || poolPosts.length;
    if (currentPageIndex + 1 < poolPosts.length) {
      updateCurrentPage(selectedPool.pool_id, currentPageIndex + 1, total);
      if (currentPageIndex + 5 >= poolPosts.length && poolPosts.length < total) {
        loadMorePoolPosts();
      }
    } else if (poolPosts.length < total) {
      loadMorePoolPosts();
    }
  }, [selectedPool, poolPosts.length, poolPostsTotal, currentPageIndex, updateCurrentPage, loadMorePoolPosts]);

  const goToPrevComicPage = useCallback(() => {
    if (!selectedPool || currentPageIndex <= 0) return;
    const total = poolPostsTotal || poolPosts.length;
    updateCurrentPage(selectedPool.pool_id, currentPageIndex - 1, total);
  }, [selectedPool, currentPageIndex, poolPosts.length, poolPostsTotal, updateCurrentPage]);

  // Comic autoscroll
  useEffect(() => {
    if (!comicAutoscroll || readingMode !== "strip" || !comicContainerRef.current) return;
    let frameId: number;
    let lastTime = performance.now();
    const scroll = (now: number) => {
      const delta = (now - lastTime) / 16.667;
      lastTime = now;
      comicContainerRef.current?.scrollBy(0, Math.round(comicAutoscrollSpeed * delta));
      frameId = requestAnimationFrame(scroll);
    };
    frameId = requestAnimationFrame(scroll);
    return () => cancelAnimationFrame(frameId);
  }, [comicAutoscroll, comicAutoscrollSpeed, readingMode]);

  const resetComics = useCallback(() => {
    setPools([]);
    setSelectedPool(null);
    setPoolPosts([]);
    setPoolPostsTotal(0);
    setPoolPostsCache({});
    setComicProgress({});
    setComicAutoscroll(false);
    setCurrentPageIndex(0);
  }, []);

  return {
    pools,
    setPools,
    poolsRef,
    resetComics,
    comicSearchInput,
    setComicSearchInput,
    bookmarkedOnly,
    setBookmarkedOnly,
    bookmarkedCount,
    selectedPool,
    poolPosts,
    poolPostsLoading,
    poolPostsLoadingMore,
    poolPostsTotal,
    filteredPools,
    visiblePools,
    comicScale,
    setComicScale,
    comicAutoscroll,
    setComicAutoscroll,
    comicAutoscrollSpeed,
    setComicAutoscrollSpeed,
    readingMode,
    setReadingMode,
    currentPageIndex,
    comicProgress,
    updateCurrentPage,
    toggleBookmarkPage,
    goToNextComicPage,
    goToPrevComicPage,
    loadMoreComics,
    openPool,
    closePool,
    loadMorePoolPosts,
    comicContainerRef,
  };
}
