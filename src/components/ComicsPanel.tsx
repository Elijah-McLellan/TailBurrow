/** Comics/Pools grid view and strip/single-page reader with zoom, bookmarks, and scroll restore. */
import React, { useRef, useCallback, useLayoutEffect } from "react";
import {
  ArrowLeft,
  Bookmark,
  BookOpen,
  ChevronLeft,
  ChevronRight,
  ChevronsDown,
  Columns2,
  Loader2,
  Pause,
  Rows3,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import Masonry from "react-masonry-css";
import type { PoolInfo, PoolPost } from "../types";
import type { ComicProgressEntry, ComicReadingMode } from "../hooks/useComicsState";
import { PoolCover } from "./PoolCover";
import { ComicPage } from "./ComicPage";
import { InfiniteSentinel } from "./InfiniteSentinel";

interface ComicsPanelProps {
  activeTab: string;
  selectedPool: PoolInfo | null;
  autoPoolSyncing: boolean;
  poolPosts: PoolPost[];
  poolPostsLoading: boolean;
  poolPostsTotal: number;
  poolPostsLoadingMore: boolean;
  filteredPools: PoolInfo[];
  visiblePools: PoolInfo[];
  bookmarkedOnly: boolean;
  setBookmarkedOnly: (v: boolean) => void;
  comicScale: number;
  comicAutoscroll: boolean;
  comicAutoscrollSpeed: number;
  readingMode: ComicReadingMode;
  currentPageIndex: number;
  comicProgress: Record<number, ComicProgressEntry>;

  setComicScale: (v: number | ((prev: number) => number)) => void;
  setComicAutoscroll: (v: boolean) => void;
  setComicAutoscrollSpeed: (v: number) => void;
  setReadingMode: (v: ComicReadingMode) => void;
  updateCurrentPage: (poolId: number, pageIndex: number, totalPages: number) => void;
  toggleBookmarkPage: (poolId: number, pageIndex: number, totalPages: number) => void;
  goToPrevComicPage: () => void;
  goToNextComicPage: () => void;

  loadMoreComics: () => void;
  openPool: (pool: PoolInfo) => Promise<void>;
  closePool: () => void;
  loadMorePoolPosts: () => Promise<void>;

  comicContainerRef: React.RefObject<HTMLDivElement | null>;
}

export function ComicsPanel({
  activeTab,
  selectedPool,
  autoPoolSyncing,
  poolPosts,
  poolPostsLoading,
  poolPostsTotal,
  poolPostsLoadingMore,
  filteredPools,
  visiblePools,
  bookmarkedOnly,
  setBookmarkedOnly,
  comicScale,
  comicAutoscroll,
  comicAutoscrollSpeed,
  readingMode,
  currentPageIndex,
  comicProgress,
  setComicScale,
  setComicAutoscroll,
  setComicAutoscrollSpeed,
  setReadingMode,
  updateCurrentPage,
  toggleBookmarkPage,
  goToPrevComicPage,
  goToNextComicPage,
  loadMoreComics,
  openPool,
  closePool,
  loadMorePoolPosts,
  comicContainerRef,
}: ComicsPanelProps) {
  const pageRefs = useRef<Map<number, HTMLDivElement>>(new Map());
  const scrollThrottleRef = useRef<number>(0);
  const gridContainerRef = useRef<HTMLDivElement | null>(null);
  const savedGridScrollRef = useRef<number>(0);
  const prevSelectedPoolIdRef = useRef<number | null>(null);

  const MIN_STRIP_SCALE = 45;
  const MIN_SINGLE_SCALE = 20;
  const MAX_SCALE = 100;
  const minScale = readingMode === "strip" ? MIN_STRIP_SCALE : MIN_SINGLE_SCALE;

  const handleOpenPool = useCallback(
    (pool: PoolInfo) => {
      if (gridContainerRef.current) {
        savedGridScrollRef.current = gridContainerRef.current.scrollTop;
      }
      openPool(pool);
    },
    [openPool],
  );

  // Restore exact scroll position when returning from the reader back to the kept-mounted Comics grid
  useLayoutEffect(() => {
    const prevId = prevSelectedPoolIdRef.current;
    const currId = selectedPool?.pool_id ?? null;
    prevSelectedPoolIdRef.current = currId;
    if (prevId !== null && currId === null && gridContainerRef.current) {
      gridContainerRef.current.scrollTop = savedGridScrollRef.current;
    }
  }, [selectedPool?.pool_id]);

  const handleStripScroll = useCallback(() => {
    if (!selectedPool || readingMode !== "strip" || poolPosts.length === 0) return;
    const now = performance.now();
    if (now - scrollThrottleRef.current < 180) return;
    scrollThrottleRef.current = now;

    const container = comicContainerRef.current;
    if (!container) return;

    // Proactively load more comic pages when nearing the bottom (covers autoscroll + fast scroll)
    const remainingPx = container.scrollHeight - container.scrollTop - container.clientHeight;
    if (remainingPx < 1800 && poolPosts.length < poolPostsTotal && !poolPostsLoadingMore) {
      loadMorePoolPosts();
    }

    const midY = container.getBoundingClientRect().top + container.clientHeight * 0.35;

    let closestIdx = currentPageIndex;
    let closestDist = Number.POSITIVE_INFINITY;
    pageRefs.current.forEach((el, idx) => {
      const rect = el.getBoundingClientRect();
      const dist = Math.abs(rect.top - midY);
      if (dist < closestDist) {
        closestDist = dist;
        closestIdx = idx;
      }
    });
    if (closestIdx !== currentPageIndex) {
      updateCurrentPage(selectedPool.pool_id, closestIdx, poolPostsTotal || poolPosts.length);
    }
  }, [
    selectedPool,
    readingMode,
    poolPosts.length,
    poolPostsTotal,
    poolPostsLoadingMore,
    loadMorePoolPosts,
    currentPageIndex,
    comicContainerRef,
    updateCurrentPage,
  ]);

  const jumpToPage = useCallback(
    (idx: number) => {
      if (!selectedPool) return;
      const total = poolPostsTotal || poolPosts.length;
      updateCurrentPage(selectedPool.pool_id, idx, total);
      if (readingMode === "strip") {
        const el = pageRefs.current.get(idx);
        if (el) el.scrollIntoView({ behavior: "smooth", block: "start" });
      }
    },
    [selectedPool, poolPostsTotal, poolPosts.length, readingMode, updateCurrentPage],
  );

  if (activeTab !== "comics") return null;

  const activeProgress = selectedPool ? comicProgress[selectedPool.pool_id] : undefined;
  const bookmarkedPage = activeProgress?.bookmarkedPage;
  const isCurrentBookmarked = bookmarkedPage === currentPageIndex;
  const totalPages = poolPostsTotal || poolPosts.length;

  return (
    <div className="flex-1 overflow-hidden flex flex-col w-full min-w-0 bg-[#0f0f17]">
      {selectedPool && (
        // Comic reader view
        <div className="flex-1 relative overflow-hidden flex flex-col w-full min-w-0">
          {/* Floating Header */}
          <div className="absolute top-0 left-0 right-0 z-20 p-4 pointer-events-none flex justify-between items-start gap-2">
            <div className="pointer-events-auto flex items-center gap-3 p-2.5 pr-5 rounded-2xl backdrop-blur-md border shadow-xl bg-[#161621]/85 border-[#1d1b2d] min-w-0">
              <button
                onClick={closePool}
                className="p-2 rounded-xl transition-colors hover:bg-[#1d1b2d] text-white flex-shrink-0"
              >
                <ArrowLeft className="w-5 h-5" />
              </button>
              <div className="min-w-0">
                <h2 className="font-bold text-sm tracking-wide text-white drop-shadow-md truncate">
                  {selectedPool.name}
                </h2>
                <p className="text-xs font-medium drop-shadow-md text-[#9e98aa]">
                  Pool #{selectedPool.pool_id} • Page {Math.min(currentPageIndex + 1, Math.max(1, totalPages))} /{" "}
                  {totalPages} • {poolPosts.filter((p) => p.item_id !== 0).length} local
                </p>
              </div>
            </div>

            <div className="pointer-events-auto flex items-center gap-1.5 p-2 rounded-2xl backdrop-blur-md border shadow-xl bg-[#161621]/85 border-[#1d1b2d] flex-shrink-0">
              {/* Reading mode toggle: Strip vs Single Page */}
              <button
                type="button"
                onClick={() => {
                  const next = readingMode === "strip" ? "single" : "strip";
                  setReadingMode(next);
                  if (next === "single") {
                    setComicAutoscroll(false);
                  } else {
                    setComicScale((s) => Math.max(MIN_STRIP_SCALE, s));
                  }
                }}
                className="p-2 rounded-xl text-white hover:bg-[#1d1b2d] flex items-center gap-1.5 text-xs"
                title={
                  readingMode === "strip"
                    ? "Switch to Single-Page Reader"
                    : "Switch to Vertical Strip Reader"
                }
              >
                {readingMode === "strip" ? (
                  <Columns2 className="w-4 h-4 text-[#967abc]" />
                ) : (
                  <Rows3 className="w-4 h-4 text-[#967abc]" />
                )}
                <span className="hidden md:inline text-[#c7c2d2]">
                  {readingMode === "strip" ? "Strip" : "Page"}
                </span>
              </button>

              {/* Bookmark current page */}
              <button
                type="button"
                onClick={() =>
                  toggleBookmarkPage(selectedPool.pool_id, currentPageIndex, totalPages)
                }
                className={`p-2 rounded-xl transition-colors ${
                  isCurrentBookmarked
                    ? "bg-amber-500/20 text-amber-300"
                    : "text-white hover:bg-[#1d1b2d]"
                }`}
                title={
                  isCurrentBookmarked
                    ? "Remove bookmark on this page"
                    : `Bookmark page ${currentPageIndex + 1}`
                }
              >
                <Bookmark
                  className={`w-4 h-4 ${isCurrentBookmarked ? "fill-current" : ""}`}
                />
              </button>

              {bookmarkedPage !== undefined &&
                bookmarkedPage !== currentPageIndex &&
                bookmarkedPage < poolPosts.length && (
                  <button
                    type="button"
                    onClick={() => jumpToPage(bookmarkedPage)}
                    className="px-2 py-1 rounded-lg text-[11px] font-medium bg-amber-500/15 text-amber-200 border border-amber-500/30 hover:bg-amber-500/25"
                    title={`Jump to bookmarked page ${bookmarkedPage + 1}`}
                  >
                    p.{bookmarkedPage + 1}
                  </button>
                )}

              <div className="w-px h-6 bg-gray-500/40 mx-0.5" />

              <button
                onClick={() => setComicScale((s) => Math.max(minScale, s - 10))}
                disabled={comicScale <= minScale}
                className="p-2 rounded-xl text-white hover:bg-[#1d1b2d] disabled:opacity-30 disabled:cursor-not-allowed"
                title={`Zoom Out (min ${minScale}%)`}
              >
                <ZoomOut className="w-4 h-4" />
              </button>
              <span className="text-xs font-mono font-medium w-10 text-center text-white drop-shadow-md">
                {comicScale}%
              </span>
              <button
                onClick={() => setComicScale((s) => Math.min(MAX_SCALE, s + 10))}
                disabled={comicScale >= MAX_SCALE}
                className="p-2 rounded-xl text-white hover:bg-[#1d1b2d] disabled:opacity-30 disabled:cursor-not-allowed"
                title="Zoom In"
              >
                <ZoomIn className="w-4 h-4" />
              </button>

              {readingMode === "strip" && (
                <>
                  <div className="w-px h-6 bg-gray-500/40 mx-0.5" />
                  <button
                    onClick={() => setComicAutoscroll(!comicAutoscroll)}
                    className={`p-2 rounded-xl flex items-center gap-1.5 transition-colors text-white ${
                      comicAutoscroll ? "bg-[#967abc]" : "hover:bg-[#1d1b2d]"
                    }`}
                    title="Toggle comic autoscroll"
                  >
                    {comicAutoscroll ? (
                      <Pause className="w-4 h-4" />
                    ) : (
                      <ChevronsDown className="w-4 h-4" />
                    )}
                  </button>
                  {comicAutoscroll && (
                    <input
                      type="range"
                      min="0.5"
                      max="5"
                      step="0.5"
                      value={comicAutoscrollSpeed}
                      onChange={(e) => setComicAutoscrollSpeed(Number(e.target.value))}
                      className="w-20 cursor-pointer mr-1 accent-[#967abc]"
                    />
                  )}
                </>
              )}
            </div>
          </div>

          {/* Comic pages */}
          <div
            ref={comicContainerRef}
            onScroll={handleStripScroll}
            className="flex-1 overflow-y-auto overflow-x-hidden w-full min-w-0"
          >
            {poolPostsLoading ? (
              <div className="flex items-center justify-center py-20">
                <Loader2 className="w-8 h-8 animate-spin text-[#967abc]" />
              </div>
            ) : poolPosts.length === 0 ? (
              <div className="text-center py-20 text-[#4c4b5a]">
                <BookOpen className="w-16 h-16 mx-auto mb-4 opacity-30" />
                <p>No pages from this pool in your library</p>
                <p className="text-sm mt-2">Favorite more posts from this pool on e621</p>
              </div>
            ) : readingMode === "single" ? (
              <div className="min-h-full flex flex-col items-center justify-start pt-2 pb-16 px-4 relative">
                {poolPosts[currentPageIndex] && (
                  <ComicPage
                    key={`${poolPosts[currentPageIndex].source_id}-${poolPosts[currentPageIndex].position}`}
                    post={poolPosts[currentPageIndex]}
                    comicScale={comicScale}
                  />
                )}

                {/* Single-page bottom navigation bar */}
                <div className="fixed bottom-14 left-1/2 -translate-x-1/2 z-20 flex items-center gap-3 px-4 py-2 rounded-2xl backdrop-blur-md bg-[#161621]/90 border border-[#1d1b2d] shadow-2xl">
                  <button
                    type="button"
                    onClick={goToPrevComicPage}
                    disabled={currentPageIndex <= 0}
                    className="p-1.5 rounded-xl bg-[#1d1b2d] hover:bg-[#4c4b5a] text-white disabled:opacity-30"
                    title="Previous page (A / ←)"
                  >
                    <ChevronLeft className="w-4 h-4" />
                  </button>
                  <span className="text-xs font-mono text-[#c7c2d2] min-w-[90px] text-center">
                    Page {currentPageIndex + 1} / {totalPages}
                  </span>
                  <button
                    type="button"
                    onClick={goToNextComicPage}
                    disabled={currentPageIndex + 1 >= totalPages && poolPosts.length >= totalPages}
                    className="p-1.5 rounded-xl bg-[#1d1b2d] hover:bg-[#4c4b5a] text-white disabled:opacity-30"
                    title="Next page (D / →)"
                  >
                    {poolPostsLoadingMore ? (
                      <Loader2 className="w-4 h-4 animate-spin" />
                    ) : (
                      <ChevronRight className="w-4 h-4" />
                    )}
                  </button>
                </div>
              </div>
            ) : (
              <div
                className="flex flex-col items-center pt-0 pb-4 w-full min-w-0 px-0"
                style={{ gap: "2px" }}
              >
                {poolPosts.map((post, idx) => (
                  <div
                    key={`${post.source_id}-${post.position}`}
                    ref={(el) => {
                      if (el) pageRefs.current.set(idx, el);
                      else pageRefs.current.delete(idx);
                    }}
                    className="w-full flex justify-center"
                  >
                    <ComicPage post={post} comicScale={Math.max(MIN_STRIP_SCALE, comicScale)} />
                  </div>
                ))}
                {poolPosts.length < poolPostsTotal && (
                  <InfiniteSentinel
                    onVisible={loadMorePoolPosts}
                    disabled={poolPostsLoadingMore}
                  />
                )}
                {poolPosts.length >= poolPostsTotal && poolPosts.length > 0 && (
                  <div className="text-center text-xs py-4 text-[#4c4b5a]">
                    All {poolPostsTotal} pages loaded
                  </div>
                )}
              </div>
            )}
          </div>
        </div>
      )}

      {/* Pool grid view — stays mounted while a comic is open so covers and scroll position are preserved */}
      <div
        ref={gridContainerRef}
        className={
          selectedPool
            ? "hidden"
            : "flex-1 overflow-y-auto overflow-x-hidden p-4 w-full min-w-0"
        }
      >
        {filteredPools.length === 0 && !autoPoolSyncing ? (
          <div className="text-center py-20 text-[#4c4b5a]">
            {bookmarkedOnly ? (
              <>
                <Bookmark className="w-16 h-16 mx-auto mb-4 opacity-30" />
                <p className="text-xl mb-2 text-[#9e98aa]">No bookmarked comics</p>
                <p className="text-sm max-w-md mx-auto mb-4">
                  Open a comic and click the bookmark icon in the top bar to save your spot.
                </p>
                <button
                  type="button"
                  onClick={() => setBookmarkedOnly(false)}
                  className="px-4 py-2 rounded-xl text-sm bg-[#1d1b2d] hover:bg-[#4c4b5a] text-white transition-colors"
                >
                  Show all comics
                </button>
              </>
            ) : (
              <>
                <BookOpen className="w-16 h-16 mx-auto mb-4 opacity-30" />
                <p className="text-xl mb-2 text-[#9e98aa]">No comics synced yet</p>
                <p className="text-sm max-w-md mx-auto">
                  Comics and pools are automatically discovered whenever you sync e621 favorites or
                  favorite posts in Discover.
                </p>
              </>
            )}
          </div>
        ) : filteredPools.length === 0 && autoPoolSyncing ? (
          <div className="text-center py-20 text-[#4c4b5a]">
            <BookOpen className="w-16 h-16 mx-auto mb-4 opacity-10 animate-pulse" />
            <p>Syncing comics…</p>
          </div>
        ) : (
          <>
            <Masonry
              breakpointCols={{ default: 5, 1400: 4, 1000: 3, 700: 2, 500: 1 }}
              className="flex w-auto gap-3"
              columnClassName="flex flex-col gap-3"
            >
              {visiblePools.map((pool) => {
                const prog = comicProgress[pool.pool_id];
                const total = Math.max(pool.post_count, prog?.totalPages ?? 0);
                const hasStarted = prog && prog.lastPage > 0;
                const pct =
                  hasStarted && total > 0
                    ? Math.min(100, Math.round(((prog.lastPage + 1) / total) * 100))
                    : 0;
                return (
                  <div
                    key={pool.pool_id}
                    onClick={() => handleOpenPool(pool)}
                    className="group cursor-pointer rounded-lg overflow-hidden border transition-all bg-[#161621] border-[#1d1b2d] hover:border-[#967abc] relative"
                  >
                    <div className="relative">
                      <PoolCover pool={pool} />
                      {hasStarted && (
                        <div className="absolute top-2 left-2 px-2 py-0.5 rounded-full text-[10px] font-medium bg-[#0f0f17]/85 text-[#d4c2ef] border border-[#967abc]/40 backdrop-blur-sm">
                          Continue · p.{prog.lastPage + 1}/{total}
                        </div>
                      )}
                      {prog?.bookmarkedPage !== undefined && (
                        <div
                          className="absolute top-2 right-2 p-1 rounded-full bg-[#0f0f17]/85 text-amber-300 border border-amber-500/40 backdrop-blur-sm"
                          title={`Bookmarked at page ${prog.bookmarkedPage + 1}`}
                        >
                          <Bookmark className="w-3 h-3 fill-current" />
                        </div>
                      )}
                    </div>
                    {hasStarted && (
                      <div className="w-full h-1 bg-[#0f0f17]">
                        <div
                          className="h-full bg-[#967abc]"
                          style={{ width: `${pct}%` }}
                        />
                      </div>
                    )}
                    <div className="p-3 bg-[#161621]">
                      <h3 className="font-medium text-sm truncate">{pool.name}</h3>
                      <p className="text-xs mt-1 text-[#4c4b5a]">{pool.post_count} pages</p>
                    </div>
                  </div>
                );
              })}
            </Masonry>
            {visiblePools.length < filteredPools.length && (
              <InfiniteSentinel onVisible={loadMoreComics} />
            )}
          </>
        )}
      </div>
    </div>
  );
}
