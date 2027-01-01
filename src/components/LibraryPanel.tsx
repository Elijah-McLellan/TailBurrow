/** Library tab: masonry/grid view, bulk selection bar, and resizable detail inspector pane. */
import React, { useCallback, useEffect, useMemo, useRef } from "react";
import {
  X, Upload, Tag, Trash2, BookOpen, Pencil, Archive, Loader2,
  ChevronLeft, ChevronRight, Play, Pause, Volume2, VolumeX, Clock, Maximize,
  UserPlus, UserCheck, FolderHeart,
} from "lucide-react";
import Masonry from "react-masonry-css";
import type { CollectionDto, LibraryItem, PoolInfo, SavedSearchDto, ZipExportProgress } from "../types";
import { ARTIST_DENY_LIST } from "../constants";
import { getDisplayArtists, getSocialMediaName, restartVideoCleanly } from "../helpers";
import { normalizeArtistTag } from "../hooks/useFollowedArtists";
import { GridItem } from "./GridItem";
import { TagSection } from "./TagSection";
import { InfiniteSentinel } from "./InfiniteSentinel";
import { ResizeHandle } from "./ResizeHandle";
import { SkeletonGridItem } from "./Skeleton";
import { SwfViewer } from "./SwfViewer";
import { RelatedPostsStrip } from "./RelatedPostsStrip";
import { LibraryCollectionsBar } from "./LibraryCollectionsBar";

interface LibraryPanelProps {
  items: LibraryItem[];
  currentIndex: number;
  currentItem: LibraryItem | null;
  itemCount: number;
  gridScrollRef: React.RefObject<HTMLDivElement | null>;
  initialLoading: boolean;
  isSearching: boolean;
  isLoadingMore: boolean;
  hasMoreItems: boolean;
  libraryDetailOpen: boolean;
  libraryDetailWidth: number;
  currentPostPools: PoolInfo[];
  selectedItemIds: Set<number>;
  showBulkTagModal: boolean;
  bulkTagInput: string;
  bulkTagMode: 'add' | 'remove';
  gridColumns: number;
  fadeIn: boolean;
  imageLoading: boolean;
  isSlideshow: boolean;
  slideshowSpeed: number;
  autoMuteVideos: boolean;
  waitForVideoEnd: boolean;
  globalMute: boolean;
  viewerOverlay: boolean;
  showSpeedSlider: boolean;

  setLibraryDetailOpen: (v: boolean) => void;
  setSelectedItemIds: (v: Set<number> | ((prev: Set<number>) => Set<number>)) => void;
  setShowBulkTagModal: (v: boolean) => void;
  setBulkTagInput: (v: string) => void;
  setBulkTagMode: (v: 'add' | 'remove') => void;
  setShowSettings: (v: boolean) => void;
  setImageLoading: (v: boolean) => void;
  setIsSlideshow: (v: boolean) => void;
  setSlideshowSpeed: (v: number | ((prev: number) => number)) => void;
  setAutoMuteVideos: (v: boolean | ((prev: boolean) => boolean)) => void;
  setWaitForVideoEnd: (v: boolean | ((prev: boolean) => boolean)) => void;
  setShowSpeedSlider: (v: boolean | ((prev: boolean) => boolean)) => void;
  setViewerOverlay: (v: boolean) => void;
  setActiveTab: (v: string) => void;
  setConfirmModal: (v: unknown) => void;
  onImageContextMenu: (item: LibraryItem, e: React.MouseEvent) => void;

  loadMoreItems: () => Promise<void>;
  goToPrev: (manual: boolean) => void;
  goToNext: (manual: boolean) => void;
  handleItemSelect: (index: number, itemId?: number) => void;
  handleGridClick: (index: number, e: React.MouseEvent) => void;
  handleLibraryDetailResize: (clientX: number) => void;
  selectAll: () => void;
  deselectAll: () => void;
  openEditModal: () => void;
  bulkTrash: () => Promise<void>;
  exportSelectedZip: () => Promise<void>;
  exportingZip: boolean;
  zipProgress: ZipExportProgress | null;
  deleteCurrentItem: () => Promise<void>;
  openPool: (pool: PoolInfo) => Promise<void>;
  toggleTagAndSearch: (tag: string) => void;

  detailVideoRef: React.RefObject<HTMLVideoElement | null>;
  fullscreenVideoRef: React.RefObject<HTMLVideoElement | null>;
  savedVideoTimeRef: React.MutableRefObject<number>;
  speedSliderRef: React.RefObject<HTMLDivElement | null>;
  openExternalUrl: (url: string) => void;

  isVideo: boolean;
  safeMode: boolean;
  isFollowedArtist: (artist: string) => boolean;
  busyFollowArtists: Record<string, boolean>;
  onToggleFollowArtist: (artist: string) => Promise<void>;
  // Local Collections & Saved Searches
  collectionsBarOpen?: boolean;
  collections?: CollectionDto[];
  savedSearches?: SavedSearchDto[];
  currentItemCollectionIds?: number[];
  selectedTags?: string[];
  searchTags?: string;
  onSelectCollection?: (slug: string | null) => void;
  onApplySavedSearch?: (query: string) => void;
  onCreateCollection?: (name: string) => Promise<CollectionDto | null>;
  onDeleteCollection?: (collectionId: number, name: string) => Promise<void>;
  onCreateSavedSearch?: (name: string, query: string) => Promise<SavedSearchDto | null>;
  onDeleteSavedSearch?: (searchId: number, name: string) => Promise<void>;
  onOpenCollectionPicker?: (itemIds: number[]) => void;
  onRemoveFromCollection?: (collectionId: number, itemIds: number[], name: string) => Promise<void>;
  onJumpToLocalItem: (itemId: number, sourceId: string) => void;
  toast: (msg: string, type?: "info" | "error" | "success") => void;
}

export function LibraryPanel({
  items, currentIndex, currentItem, itemCount,
  gridScrollRef,
  initialLoading, isSearching, isLoadingMore, hasMoreItems,
  libraryDetailOpen, libraryDetailWidth, currentPostPools,
  selectedItemIds,
  gridColumns,
  fadeIn, imageLoading,
  isSlideshow, slideshowSpeed, autoMuteVideos, waitForVideoEnd, globalMute,
  viewerOverlay, showSpeedSlider,
  setLibraryDetailOpen,
  setSelectedItemIds,
  setShowBulkTagModal, setBulkTagInput, setBulkTagMode,
  setShowSettings, setImageLoading,
  setIsSlideshow, setSlideshowSpeed, setAutoMuteVideos, setWaitForVideoEnd,
  setShowSpeedSlider, setViewerOverlay, setActiveTab,
  setConfirmModal, onImageContextMenu,
  loadMoreItems, goToPrev, goToNext,
  handleItemSelect, handleGridClick, handleLibraryDetailResize,
  selectAll, deselectAll,
  openEditModal, bulkTrash, exportSelectedZip, exportingZip, zipProgress, deleteCurrentItem, openPool,
  toggleTagAndSearch,
  detailVideoRef, fullscreenVideoRef, savedVideoTimeRef,
  speedSliderRef, openExternalUrl,
  isVideo,
  safeMode,
  isFollowedArtist,
  busyFollowArtists,
  onToggleFollowArtist,
  collectionsBarOpen = false,
  collections = [],
  savedSearches = [],
  currentItemCollectionIds = [],
  selectedTags = [],
  searchTags = "",
  onSelectCollection,
  onApplySavedSearch,
  onCreateCollection,
  onDeleteCollection,
  onCreateSavedSearch,
  onDeleteSavedSearch,
  onOpenCollectionPicker,
  onRemoveFromCollection,
  onJumpToLocalItem,
  toast,
}: LibraryPanelProps) {

  const hasSelectionRef = useRef(selectedItemIds.size > 0);
  hasSelectionRef.current = selectedItemIds.size > 0;
  const pendingResumeRef = useRef(false);

  // Shared IntersectionObserver for viewport-culling off-screen GridItems so
  // scrolling deep into 30k+ libraries does not accumulate gigabytes of DOM & bitmaps.
  const visibilityCallbacksRef = useRef<Map<Element, (isNear: boolean) => void>>(new Map());
  const visibilityObserverRef = useRef<IntersectionObserver | null>(null);

  useEffect(() => {
    const root = gridScrollRef.current;
    if (!root || typeof IntersectionObserver === "undefined") return;
    const callbacks = visibilityCallbacksRef.current;
    const observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          const cb = callbacks.get(entry.target);
          if (cb) cb(entry.isIntersecting);
        }
      },
      { root, rootMargin: "1400px 0px", threshold: 0 }
    );
    visibilityObserverRef.current = observer;
    for (const el of callbacks.keys()) {
      observer.observe(el);
    }
    return () => {
      observer.disconnect();
      if (visibilityObserverRef.current === observer) {
        visibilityObserverRef.current = null;
      }
    };
  }, [gridScrollRef]);

  const observeVisibility = useCallback((el: Element, cb: (isNear: boolean) => void) => {
    visibilityCallbacksRef.current.set(el, cb);
    visibilityObserverRef.current?.observe(el);
    return () => {
      visibilityCallbacksRef.current.delete(el);
      visibilityObserverRef.current?.unobserve(el);
    };
  }, []);

  const handleGridItemSelect = useCallback((i: number, itemId: number) => {
    if (hasSelectionRef.current) {
      setSelectedItemIds(new Set());
    }
    handleItemSelect(i, itemId);
  }, [setSelectedItemIds, handleItemSelect]);

  const effectiveCols = libraryDetailOpen ? Math.max(2, gridColumns - 2) : gridColumns;
  const masonryBreakpoints = useMemo(
    () => ({ default: effectiveCols, 700: 2, 500: 1 }),
    [effectiveCols]
  );

  const shouldMuteDetailVideo = globalMute || autoMuteVideos || viewerOverlay;

  useEffect(() => {
    const video = detailVideoRef.current;
    if (!video) return;
    video.muted = shouldMuteDetailVideo;
    if (viewerOverlay) {
      if (!video.paused) video.pause();
    } else if (!shouldMuteDetailVideo && video.volume === 0) {
      video.volume = 1.0;
    }
  }, [shouldMuteDetailVideo, viewerOverlay, currentItem?.url, detailVideoRef]);

  // Explicitly tear down the GStreamer pipeline in WebKitGTK when switching videos or closing the detail pane
  useEffect(() => {
    const video = detailVideoRef.current;
    return () => {
      if (video) {
        video.pause();
        video.removeAttribute("src");
        video.load();
      }
    };
  }, [currentItem?.url, libraryDetailOpen, isVideo, detailVideoRef]);

  return (
    <div className="flex-1 flex flex-col overflow-hidden bg-[#0f0f17]">
      {onSelectCollection && onApplySavedSearch && onCreateCollection && onDeleteCollection && onCreateSavedSearch && onDeleteSavedSearch && (
        <LibraryCollectionsBar
          open={collectionsBarOpen}
          collections={collections}
          savedSearches={savedSearches}
          selectedTags={selectedTags}
          searchTags={searchTags}
          onSelectCollection={onSelectCollection}
          onApplySavedSearch={onApplySavedSearch}
          onCreateCollection={onCreateCollection}
          onDeleteCollection={onDeleteCollection}
          onCreateSavedSearch={onCreateSavedSearch}
          onDeleteSavedSearch={onDeleteSavedSearch}
        />
      )}
      <div className="flex-1 flex overflow-hidden min-h-0">
      {/* Grid */}
      <div ref={gridScrollRef} className="flex-1 min-w-0 overflow-y-auto overflow-x-hidden relative">
        <div className="p-4">
          {(initialLoading || isSearching) ? (
            <Masonry
              breakpointCols={masonryBreakpoints}
              className="flex w-auto gap-3"
              columnClassName="flex flex-col gap-3"
            >
              {Array.from({ length: effectiveCols * 3 }).map((_, i) => (
                <SkeletonGridItem key={`init-skeleton-${i}`} index={i} dark />
              ))}
            </Masonry>
          ) : itemCount > 0 ? (
            <>
              <Masonry
                breakpointCols={masonryBreakpoints}
                className="flex w-auto gap-3"
                columnClassName="flex flex-col gap-3"
              >
                {items.map((item, index) => (
                  <GridItem
                    key={item.item_id}
                    item={item}
                    index={index}
                    onSelect={handleGridItemSelect}
                    isSelected={libraryDetailOpen && index === currentIndex}
                    isMultiSelected={selectedItemIds.has(item.item_id)}
                    onMultiClick={handleGridClick}
                    onImageContextMenu={onImageContextMenu}
                    observeVisibility={observeVisibility}
                  />
                ))}
                {isLoadingMore && Array.from({ length: effectiveCols * 2 }).map((_, i) => (
                  <SkeletonGridItem key={`skeleton-${i}`} index={i} dark />
                ))}
              </Masonry>
              {hasMoreItems && <InfiniteSentinel onVisible={loadMoreItems} disabled={isLoadingMore} />}
            </>
          ) : (
            <div className="flex items-center justify-center text-[#4c4b5a] min-h-[60vh]">
              <div className="text-center">
                <Upload className="w-16 h-16 mx-auto mb-4 opacity-50" />
                <p className="text-xl font-semibold text-gray-200">Library is Ready</p>
                <p className="text-sm mt-2 mb-6 text-[#9e98aa]">
                  Your database is set up. Go to <b>Settings</b> to sync your favorites.
                </p>
                <button onClick={() => setShowSettings(true)} className="px-4 py-2 rounded-xl text-white transition-colors bg-[#1d1b2d] hover:bg-[#4c4b5a]">Open Settings</button>
              </div>
            </div>
          )}
        </div>

        {/* Bulk Action Bar */}
        {selectedItemIds.size > 0 && (
          <div className="sticky bottom-4 z-30 flex justify-center pointer-events-none">
            <div className="pointer-events-auto flex items-center gap-2 px-4 py-3 rounded-2xl bg-[#161621]/95 backdrop-blur-md border border-[#1d1b2d] shadow-2xl">
              <span className="text-sm font-medium text-white mr-1">{selectedItemIds.size} selected</span>
              <div className="w-px h-6 bg-[#1d1b2d]" />
              <button onClick={selectAll} className="px-3 py-1.5 text-xs rounded-lg bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#9e98aa] hover:text-white transition-colors">Select All</button>
              <button onClick={() => { setBulkTagMode('add'); setBulkTagInput(''); setShowBulkTagModal(true); }} className="px-3 py-1.5 text-xs rounded-lg bg-[#967abc] hover:bg-[#967abc]/80 text-white transition-colors flex items-center gap-1.5"><Tag className="w-3.5 h-3.5" />Add Tag</button>
              <button onClick={() => { setBulkTagMode('remove'); setBulkTagInput(''); setShowBulkTagModal(true); }} className="px-3 py-1.5 text-xs rounded-lg bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#9e98aa] hover:text-white transition-colors flex items-center gap-1.5"><Tag className="w-3.5 h-3.5" />Remove Tag</button>
              {onOpenCollectionPicker && (
                <button
                  onClick={() => onOpenCollectionPicker(Array.from(selectedItemIds))}
                  className="px-3 py-1.5 text-xs rounded-lg bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#d4c2ef] hover:text-white transition-colors flex items-center gap-1.5"
                >
                  <FolderHeart className="w-3.5 h-3.5 text-[#967abc]" />
                  Collection
                </button>
              )}
              <button onClick={exportSelectedZip} disabled={exportingZip} className="px-3 py-1.5 text-xs rounded-lg bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#9e98aa] hover:text-white transition-colors flex items-center gap-1.5 disabled:opacity-40 disabled:cursor-not-allowed">
                {exportingZip ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Archive className="w-3.5 h-3.5" />}
                {exportingZip
                  ? zipProgress && zipProgress.total > 0
                    ? `Exporting ${zipProgress.current}/${zipProgress.total}`
                    : "Exporting..."
                  : "Export ZIP"}
              </button>
              <button onClick={() => setConfirmModal({ title: "Bulk Trash", message: `Move ${selectedItemIds.size} selected items to trash?`, okLabel: "Move to Trash", onConfirm: bulkTrash })} className="px-3 py-1.5 text-xs rounded-lg bg-red-900/50 hover:bg-red-600 text-red-200 hover:text-white transition-colors flex items-center gap-1.5"><Trash2 className="w-3.5 h-3.5" />Trash</button>
              <div className="w-px h-6 bg-[#1d1b2d]" />
              <button onClick={deselectAll} className="p-1.5 rounded-lg hover:bg-[#1d1b2d] text-[#9e98aa] hover:text-white transition-colors" title="Clear selection"><X className="w-4 h-4" /></button>
            </div>
          </div>
        )}
      </div>

      {/* Detail Pane */}
      {libraryDetailOpen && currentItem && (
        <>
          <ResizeHandle onDrag={handleLibraryDetailResize} />
          <div style={{ width: libraryDetailWidth, maxWidth: '60vw', minWidth: 300 }} className="flex-shrink-0 flex flex-col h-full bg-[#161621] border-l border-[#1d1b2d]">
            <div className="flex-1 min-h-0 overflow-y-auto">
              {/* Media */}
              <div className="relative bg-[#0a0a12] flex items-center justify-center overflow-hidden" style={{ height: 'calc(100vh - 120px)', minHeight: '300px' }}>
                {currentItem && !isVideo && (currentItem.ext || "").toLowerCase() !== "swf" && (
                  <div className="absolute inset-0 scale-110 blur-2xl opacity-20" style={{ backgroundImage: `url(${currentItem.thumbUrl || currentItem.url})`, backgroundSize: 'cover', backgroundPosition: 'center' }} />
                )}
                <button onClick={() => setLibraryDetailOpen(false)} className="absolute top-2 right-2 z-20 p-1.5 rounded-lg text-white/40 hover:text-white hover:bg-white/10 transition-colors"><X className="w-4 h-4" /></button>
                {imageLoading && (currentItem.ext || "").toLowerCase() !== "swf" && (
                  <div className="absolute inset-0 flex items-center justify-center z-10"><div className="animate-spin rounded-full h-8 w-8 border-b-2 border-[#967abc]" /></div>
                )}
                {(currentItem.ext || "").toLowerCase() === "swf" ? (
                  <SwfViewer
                    itemId={currentItem.item_id}
                    fileRel={currentItem.file_rel}
                    source={currentItem.source}
                    sourceId={currentItem.source_id}
                    onReady={() => setImageLoading(false)}
                    openExternalUrl={openExternalUrl}
                  />
                ) : isVideo ? (
                  !viewerOverlay ? (
                    <video ref={detailVideoRef} key={currentItem.url} src={currentItem.url} controls autoPlay playsInline muted={shouldMuteDetailVideo}
                      className="max-w-full max-h-full object-contain"
                      onContextMenu={(e) => { e.preventDefault(); e.stopPropagation(); onImageContextMenu(currentItem, e); }}
                      onLoadedMetadata={(e) => {
                        const vid = e.target as HTMLVideoElement;
                        vid.muted = shouldMuteDetailVideo;
                        if (!shouldMuteDetailVideo) vid.volume = 1.0;
                        if (savedVideoTimeRef.current > 0) {
                          vid.currentTime = savedVideoTimeRef.current;
                          savedVideoTimeRef.current = 0;
                        }
                        pendingResumeRef.current = !viewerOverlay;
                        if (!viewerOverlay && vid.paused) {
                          vid.play().catch(() => {});
                        }
                      }}
                      onCanPlay={(e) => {
                        const vid = e.target as HTMLVideoElement;
                        if (pendingResumeRef.current && !viewerOverlay) {
                          pendingResumeRef.current = false;
                          if (vid.paused) vid.play().catch(() => {});
                        }
                      }}
                      onSeeked={(e) => {
                        const vid = e.target as HTMLVideoElement;
                        if (pendingResumeRef.current && !viewerOverlay) {
                          pendingResumeRef.current = false;
                          if (vid.paused) vid.play().catch(() => {});
                        }
                      }}
                      onLoadedData={() => setImageLoading(false)} onError={() => setImageLoading(false)}
                      onEnded={(e) => {
                        if (waitForVideoEnd && isSlideshow) {
                          goToNext(false);
                        } else {
                          restartVideoCleanly(e.currentTarget);
                        }
                      }}
                    />
                  ) : null
                ) : (
                  <img key={currentItem.url} src={currentItem.url} alt=""
                    className={`max-w-full max-h-full object-contain transition-opacity duration-200 ${fadeIn ? "opacity-100" : "opacity-0"}`}
                    onContextMenu={(e) => { e.preventDefault(); e.stopPropagation(); onImageContextMenu(currentItem, e); }}
                    onLoad={() => setImageLoading(false)}
                    onError={(e) => { setImageLoading(false); (e.target as HTMLImageElement).src = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='400' height='300'%3E%3Crect fill='%23374151' width='400' height='300'/%3E%3Ctext x='50%25' y='50%25' text-anchor='middle' fill='%239CA3AF' font-size='20'%3EImage not found%3C/text%3E%3C/svg%3E"; }}
                  />
                )}
              </div>

              {/* Controls */}
              <div className="sticky bottom-0 z-10 p-3 border-t border-[#1d1b2d] bg-[#161621] flex items-center justify-center gap-1.5">
                <button onClick={() => goToPrev(true)} className="p-1.5 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded transition-colors"><ChevronLeft className="w-4 h-4" /></button>
                <button onClick={() => setIsSlideshow(!isSlideshow)} className="p-1.5 bg-[#967abc] hover:bg-[#967abc]/80 rounded transition-colors">{isSlideshow ? <Pause className="w-4 h-4" /> : <Play className="w-4 h-4" />}</button>
                <div className="relative" ref={speedSliderRef}>
                  <button onClick={() => setShowSpeedSlider(prev => !prev)} className="p-1.5 rounded bg-[#1d1b2d] hover:bg-[#4c4b5a] text-xs font-mono text-[#9e98aa] hover:text-white transition-colors">{slideshowSpeed / 1000}s</button>
                  {showSpeedSlider && (
                    <div className="absolute bottom-full left-1/2 -translate-x-1/2 mb-2 flex items-center gap-2 px-3 py-2 rounded-xl bg-gray-900/95 backdrop-blur border border-gray-700/50 shadow-xl">
                      <input type="range" min={1} max={15} step={1} value={slideshowSpeed / 1000} onChange={(e) => setSlideshowSpeed(Number(e.target.value) * 1000)} className="w-28 h-1.5 cursor-pointer accent-[#967abc]" />
                      <span className="text-[10px] font-mono text-[#9e98aa] w-6 text-right">{slideshowSpeed / 1000}s</span>
                    </div>
                  )}
                </div>
                <button onClick={() => setAutoMuteVideos(v => !v)} className={`p-1.5 rounded transition-colors ${autoMuteVideos ? 'bg-[#967abc] hover:bg-[#967abc]/80' : 'bg-[#1d1b2d] hover:bg-[#4c4b5a]'}`}>{autoMuteVideos ? <VolumeX className="w-4 h-4" /> : <Volume2 className="w-4 h-4" />}</button>
                <button onClick={() => setWaitForVideoEnd(v => !v)} className={`p-1.5 rounded transition-colors ${waitForVideoEnd ? 'bg-[#967abc] hover:bg-[#967abc]/80' : 'bg-[#1d1b2d] hover:bg-[#4c4b5a]'}`}><Clock className="w-4 h-4" /></button>
                <button onClick={async () => { try { if (!document.fullscreenElement) { if (isVideo && detailVideoRef.current) { savedVideoTimeRef.current = detailVideoRef.current.currentTime; detailVideoRef.current.pause(); } await document.documentElement.requestFullscreen(); setViewerOverlay(true); } else { if (isVideo && fullscreenVideoRef.current) savedVideoTimeRef.current = fullscreenVideoRef.current.currentTime; await document.exitFullscreen(); setViewerOverlay(false); } } catch (err) { console.warn("Fullscreen failed:", err); } }} className="p-1.5 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded transition-colors"><Maximize className="w-4 h-4" /></button>
                <button onClick={deleteCurrentItem} className="p-1.5 bg-[#1d1b2d] hover:bg-red-600 rounded text-[#9e98aa] hover:text-white transition-colors"><Trash2 className="w-4 h-4" /></button>
                <button onClick={openEditModal} className="p-1.5 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded text-[#9e98aa] hover:text-white transition-colors"><Pencil className="w-4 h-4" /></button>
                <button onClick={() => goToNext(true)} className="p-1.5 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded transition-colors"><ChevronRight className="w-4 h-4" /></button>
              </div>

              {/* Info & Tags */}
              <div className="p-4">
                <div className="mb-4 pb-3 border-b border-[#1d1b2d]">
                  <div className="flex items-center justify-between gap-2 mb-2 min-w-0">
                    <div className="flex items-center gap-1.5 min-w-0">
                      <span className={`text-[10px] px-1.5 py-0.5 rounded-full font-bold uppercase tracking-wider flex-shrink-0 ${currentItem.source === 'e621' ? 'bg-blue-600' : currentItem.source === 'local' ? 'bg-emerald-600' : currentItem.source === 'twitter' ? 'bg-zinc-700' : 'bg-orange-600'}`}>
                        {currentItem.source === 'e621' ? 'E6' : currentItem.source === 'local' ? 'LC' : currentItem.source === 'twitter' ? 'X' : 'FA'}
                      </span>
                      <span className="text-sm font-medium truncate text-white">{getDisplayArtists(currentItem)}</span>
                    </div>
                    {(() => {
                      const followable = (currentItem.tags_artist || []).filter((a) => {
                        const n = normalizeArtistTag(a);
                        return n && !ARTIST_DENY_LIST.includes(n) && n !== "third-party_edit" && n !== "anonymous_artist";
                      });
                      if (followable.length === 1) {
                        const artist = followable[0];
                        const norm = normalizeArtistTag(artist);
                        const followed = isFollowedArtist(artist);
                        const busy = !!busyFollowArtists[norm];
                        return (
                          <button
                            type="button"
                            onClick={() => onToggleFollowArtist(artist)}
                            disabled={busy}
                            title={followed ? `Following ${artist} on e621 — click to unfollow` : `Follow ${artist} on e621`}
                            className={`flex items-center gap-1 px-2 py-1 rounded-lg text-[11px] font-medium flex-shrink-0 transition-colors disabled:opacity-50 ${
                              followed
                                ? "bg-emerald-500/20 border border-emerald-500/40 text-emerald-300 hover:bg-red-500/20 hover:border-red-500/40 hover:text-red-200"
                                : "bg-[#1d1b2d] hover:bg-[#967abc] text-[#d4c2ef] hover:text-white"
                            }`}
                          >
                            {busy ? (
                              <Loader2 className="w-3 h-3 animate-spin" />
                            ) : followed ? (
                              <UserCheck className="w-3 h-3" />
                            ) : (
                              <UserPlus className="w-3 h-3" />
                            )}
                            {followed ? "Following" : "Follow"}
                          </button>
                        );
                      }
                      if (followable.length > 1) {
                        const followedCount = followable.filter((a) => isFollowedArtist(a)).length;
                        if (followedCount > 0) {
                          return (
                            <span
                              className="flex items-center gap-1 px-2 py-0.5 rounded-lg text-[10px] font-medium flex-shrink-0 bg-emerald-500/15 border border-emerald-500/35 text-emerald-300"
                              title="Use the Artists tags below to follow or unfollow individual artists"
                            >
                              <UserCheck className="w-3 h-3" />
                              {followedCount}/{followable.length}
                            </span>
                          );
                        }
                      }
                      return null;
                    })()}
                  </div>
                  <div className="flex gap-3 text-xs text-[#9e98aa]">
                    <span>⭐ {currentItem.fav_count || 0}</span>
                    <span>Score: {currentItem.score.total}</span>
                    <span className={`font-bold uppercase ${currentItem.rating === 'e' ? 'text-red-400' : currentItem.rating === 'q' ? 'text-yellow-400' : 'text-green-400'}`}>{currentItem.rating === 'e' ? 'Explicit' : currentItem.rating === 'q' ? 'Questionable' : 'Safe'}</span>
                  </div>
                  {currentPostPools.length > 0 && (
                    <div className="mt-2 flex flex-wrap gap-1.5">
                      {currentPostPools.map(pool => (
                        <button key={pool.pool_id} onClick={() => { setActiveTab('comics'); openPool(pool); }} className="flex items-center gap-1 px-2 py-1 rounded-lg text-xs bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#967abc] transition-colors">
                          <BookOpen className="w-3 h-3" />{pool.name}
                        </button>
                      ))}
                    </div>
                  )}
                  {(onOpenCollectionPicker || currentItemCollectionIds.length > 0) && (
                    <div className="mt-2 flex flex-wrap items-center gap-1.5">
                      {collections
                        .filter((c) => currentItemCollectionIds.includes(c.collection_id))
                        .map((col) => (
                          <span
                            key={col.collection_id}
                            className="inline-flex items-center gap-1 px-2 py-0.5 rounded-lg text-[11px] bg-[#967abc]/20 border border-[#967abc]/35 text-[#d4c2ef]"
                          >
                            <button
                              type="button"
                              onClick={() => onSelectCollection?.(col.slug)}
                              className="flex items-center gap-1 hover:underline"
                            >
                              <FolderHeart className="w-3 h-3" />
                              {col.name}
                            </button>
                            {onRemoveFromCollection && (
                              <button
                                type="button"
                                onClick={() => onRemoveFromCollection(col.collection_id, [currentItem.item_id], col.name)}
                                title={`Remove from "${col.name}"`}
                                className="text-[#9e98aa] hover:text-red-300"
                              >
                                <X className="w-3 h-3" />
                              </button>
                            )}
                          </span>
                        ))}
                      {onOpenCollectionPicker && (
                        <button
                          type="button"
                          onClick={() => onOpenCollectionPicker([currentItem.item_id])}
                          className="inline-flex items-center gap-1 px-2 py-0.5 rounded-lg text-[11px] bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#9e98aa] hover:text-white transition-colors"
                          title="Add to collection"
                        >
                          <FolderHeart className="w-3 h-3 text-[#967abc]" />
                          + Collection
                        </button>
                      )}
                    </div>
                  )}
                  <div className="mt-2 flex flex-wrap gap-1.5 text-xs">
                    {currentItem.source === 'e621' && (<button onClick={() => openExternalUrl(`https://e621.net/posts/${currentItem.source_id}`)} className="text-[#967abc] hover:text-[#967abc]/80 underline">e621</button>)}
                    {currentItem.sources?.filter(s => currentItem.source !== 'e621' || !s.includes('e621.net/posts')).slice(0, 3).map((source, i) => (
                      <button key={i} onClick={() => openExternalUrl(source)} className="text-[#967abc] hover:text-[#967abc]/80 underline" title={source}>{getSocialMediaName(source)}</button>
                    ))}
                  </div>
                  <RelatedPostsStrip
                    itemId={currentItem.item_id}
                    source={currentItem.source}
                    safeMode={safeMode}
                    onJumpToLocalItem={onJumpToLocalItem}
                    onOpenExternalUrl={openExternalUrl}
                    onToast={toast}
                  />
                </div>

                <h3 className="text-sm font-semibold mb-3 flex items-center gap-2 text-[#9e98aa]"><Tag className="w-3.5 h-3.5" /> Tags</h3>
                <TagSection
                  title="Artists"
                  tags={currentItem.tags_artist}
                  color="text-yellow-400"
                  onTagClick={toggleTagAndSearch}
                  isFollowed={isFollowedArtist}
                  busyTags={busyFollowArtists}
                  onToggleFollow={onToggleFollowArtist}
                  denyList={ARTIST_DENY_LIST}
                />
                <TagSection title="Copyrights" tags={currentItem.tags_copyright} color="text-pink-400" onTagClick={toggleTagAndSearch} />
                <TagSection title="Characters" tags={currentItem.tags_character} color="text-green-400" onTagClick={toggleTagAndSearch} />
                <TagSection title="Species" tags={currentItem.tags_species} color="text-red-400" onTagClick={toggleTagAndSearch} />
                <TagSection title="General" tags={currentItem.tags_general} color="text-blue-300" onTagClick={toggleTagAndSearch} />
                <TagSection title="Meta" tags={currentItem.tags_meta} color="text-gray-400" onTagClick={toggleTagAndSearch} />
                <TagSection title="Lore" tags={currentItem.tags_lore} color="text-purple-300" onTagClick={toggleTagAndSearch} />
              </div>
            </div>
          </div>
        </>
      )}
      </div>
    </div>
  );
}
