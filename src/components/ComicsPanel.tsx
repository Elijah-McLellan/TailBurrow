import React from "react";
import {
  ArrowLeft, BookOpen, ChevronsDown, Loader2, Pause,
  ZoomIn, ZoomOut,
} from "lucide-react";
import Masonry from "react-masonry-css";
import type { PoolInfo, PoolPost } from "../types";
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
  comicScale: number;
  comicAutoscroll: boolean;
  comicAutoscrollSpeed: number;

  setComicScale: (v: number | ((prev: number) => number)) => void;
  setComicAutoscroll: (v: boolean) => void;
  setComicAutoscrollSpeed: (v: number) => void;

  loadMoreComics: () => void;
  openPool: (pool: PoolInfo) => Promise<void>;
  closePool: () => void;
  loadMorePoolPosts: () => Promise<void>;

  comicContainerRef: React.RefObject<HTMLDivElement | null>;
}

export function ComicsPanel({
  activeTab, selectedPool, autoPoolSyncing, poolPosts, poolPostsLoading,
  poolPostsTotal, poolPostsLoadingMore,
  filteredPools, visiblePools, comicScale, comicAutoscroll, comicAutoscrollSpeed,
  setComicScale, setComicAutoscroll, setComicAutoscrollSpeed,
  loadMoreComics, openPool, closePool, loadMorePoolPosts,
  comicContainerRef,
}: ComicsPanelProps) {
  if (activeTab !== 'comics') return null;

  return (
    <div className="flex-1 overflow-hidden flex flex-col w-full min-w-0 bg-[#0f0f17]">
      {selectedPool ? (
        // Comic reader view
        <div className="flex-1 relative overflow-hidden flex flex-col w-full min-w-0">
          {/* Floating Header */}
          <div className="absolute top-0 left-0 right-0 z-20 p-4 pointer-events-none flex justify-between items-start">
            <div className="pointer-events-auto flex items-center gap-3 p-2.5 pr-5 rounded-2xl backdrop-blur-md border shadow-xl bg-[#161621]/80 border-[#1d1b2d]">
              <button onClick={closePool} className="p-2 rounded-xl transition-colors hover:bg-[#1d1b2d] text-white">
                <ArrowLeft className="w-5 h-5" />
              </button>
              <div>
                <h2 className="font-bold text-sm tracking-wide text-white drop-shadow-md">{selectedPool.name}</h2>
                <p className="text-xs font-medium drop-shadow-md text-[#9e98aa]">
                  Pool #{selectedPool.pool_id} • {poolPosts.filter(p => p.item_id !== 0).length} local • {poolPosts.length} / {poolPostsTotal} pages loaded
                </p>
              </div>
            </div>

            <div className="pointer-events-auto flex items-center gap-2 p-2 rounded-2xl backdrop-blur-md border shadow-xl bg-[#161621]/80 border-[#1d1b2d]">
              <button onClick={() => setComicScale(s => Math.max(10, s - 10))} className="p-2 rounded-xl text-white hover:bg-[#1d1b2d]"><ZoomOut className="w-4 h-4" /></button>
              <span className="text-sm font-medium w-12 text-center text-white drop-shadow-md">{comicScale}%</span>
              <button onClick={() => setComicScale(s => Math.min(100, s + 10))} className="p-2 rounded-xl text-white hover:bg-[#1d1b2d]"><ZoomIn className="w-4 h-4" /></button>
              <div className="w-px h-6 bg-gray-500/50 mx-1" />
              <button onClick={() => setComicAutoscroll(!comicAutoscroll)} className={`p-2 rounded-xl flex items-center gap-1.5 transition-colors text-white ${comicAutoscroll ? 'bg-[#967abc]' : 'hover:bg-[#1d1b2d]'}`}>
                {comicAutoscroll ? <Pause className="w-4 h-4" /> : <ChevronsDown className="w-4 h-4" />}
              </button>
              {comicAutoscroll && (
                <input type="range" min="0.5" max="5" step="0.5" value={comicAutoscrollSpeed}
                  onChange={(e) => setComicAutoscrollSpeed(Number(e.target.value))}
                  className="w-20 cursor-pointer mr-2 accent-[#967abc]" />
              )}
            </div>
          </div>

          {/* Comic pages */}
          <div ref={comicContainerRef} className="flex-1 overflow-y-auto overflow-x-hidden w-full min-w-0">
            {poolPostsLoading ? (
              <div className="flex items-center justify-center py-20"><Loader2 className="w-8 h-8 animate-spin text-[#967abc]" /></div>
            ) : poolPosts.length === 0 ? (
              <div className="text-center py-20 text-[#4c4b5a]">
                <BookOpen className="w-16 h-16 mx-auto mb-4 opacity-30" />
                <p>No pages from this pool in your library</p>
                <p className="text-sm mt-2">Favorite more posts from this pool on e621</p>
              </div>
            ) : (
              <div className="flex flex-col items-center py-4 w-full min-w-0 px-0" style={{ gap: '2px' }}>
                {poolPosts.map((post) => (
                  <ComicPage key={`${post.source_id}-${post.position}`} post={post} comicScale={comicScale} />
                ))}
                {poolPosts.length < poolPostsTotal && (
                  <InfiniteSentinel onVisible={loadMorePoolPosts} disabled={poolPostsLoadingMore} />
                )}
                {poolPosts.length >= poolPostsTotal && poolPosts.length > 0 && (
                  <div className="text-center text-xs py-4 text-[#4c4b5a]">All {poolPostsTotal} pages loaded</div>
                )}
              </div>
            )}
          </div>
        </div>
      ) : (
        // Pool grid view
        <div className="flex-1 overflow-y-auto overflow-x-hidden p-4 w-full min-w-0">
          <div className="flex items-center justify-between gap-4 mb-4">
            <h2 className="text-xl font-bold flex-shrink-0">Comics & Pools</h2>
          </div>

          {filteredPools.length === 0 && !autoPoolSyncing ? (
            <div className="text-center py-20 text-[#4c4b5a]">
              <BookOpen className="w-16 h-16 mx-auto mb-4 opacity-30" />
              <p className="text-xl mb-2 text-[#9e98aa]">No comics synced yet</p>
              <p className="text-sm max-w-md mx-auto">
                Comics and pools are automatically discovered whenever you sync e621 favorites or favorite posts in Discover.
              </p>
            </div>
          ) : filteredPools.length === 0 && autoPoolSyncing ? (
            <div className="text-center py-20 text-[#4c4b5a]">
              <BookOpen className="w-16 h-16 mx-auto mb-4 opacity-10 animate-pulse" />
              <p>Syncing comics…</p>
            </div>
          ) : (
            <>
              <Masonry breakpointCols={{ default: 5, 1400: 4, 1000: 3, 700: 2, 500: 1 }} className="flex w-auto gap-3" columnClassName="flex flex-col gap-3">
                {visiblePools.map((pool) => (
                  <div key={pool.pool_id} onClick={() => openPool(pool)} className="group cursor-pointer rounded-lg overflow-hidden border transition-all bg-[#161621] border-[#1d1b2d] hover:border-[#967abc]">
                    <PoolCover pool={pool} />
                    <div className="p-3 bg-[#161621]">
                      <h3 className="font-medium text-sm truncate">{pool.name}</h3>
                      <p className="text-xs mt-1 text-[#4c4b5a]">{pool.post_count} pages</p>
                    </div>
                  </div>
                ))}
              </Masonry>
              {visiblePools.length < filteredPools.length && <InfiniteSentinel onVisible={loadMoreComics} />}
            </>
          )}
        </div>
      )}
    </div>
  );
}