import React, { useState, useEffect, useRef, useCallback } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { openUrl } from "@tauri-apps/plugin-opener";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import {
  Search, Upload, Rss, BookOpen, Bookmark, Database, Settings, X, Star,
  ChevronLeft, ChevronRight, Play, Pause, Volume2, VolumeX, Clock,
  Loader2, Maximize, RefreshCw,
} from "lucide-react";
import type {
  AppConfig, ItemDto, LibraryItem, E621Post, PoolInfo,
  Feed, FeedPagingState, SyncStatus, DeletedPostInfo,
  MaintenanceProgress, ZipExportProgress, PoolSyncProgress,
} from "./types";
import { FEED_PAGE_LIMIT, VIDEO_EXTENSIONS } from "./constants";
import { mapItemDto, restartVideoCleanly } from "./helpers";
import { useToast } from "./hooks/useToast";
import { useAppLock } from "./hooks/useAppLock";
import { useLibraryData } from "./hooks/useLibraryData";
import { useSyncState } from "./hooks/useSyncState";
import { useKeyboardShortcuts } from "./hooks/useKeyboardShortcuts";
import { useUpdater } from "./hooks/useUpdater";
import { useComicsState } from "./hooks/useComicsState";

import { ToastContainer } from "./components/ToastContainer";
import { AutoscrollWidget } from "./components/AutoscrollWidget";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { LockScreen } from "./components/LockScreen";
import { WelcomeScreen } from "./components/WelcomeScreen";
import { CredentialsScreen } from "./components/CredentialsScreen";
import { LibraryPanel } from "./components/LibraryPanel";
import { FeedsPanel } from "./components/FeedsPanel";
import { ComicsPanel } from "./components/ComicsPanel";
import { SettingsPanel } from "./components/SettingsPanel";
import { ViewerOverlay } from "./components/ViewerOverlay";
import { EditModal } from "./components/EditModal";
import { ImportModal } from "./components/ImportModal";
import { ConfirmModal } from "./components/ConfirmModal";
import type { ConfirmOpts } from "./components/ConfirmModal";
import { ImageContextMenu } from "./components/ImageContextMenu";
import type { ImageMenuState } from "./components/ImageContextMenu";
import { DarkSelect } from "./components/DarkSelect";
import { TrashModal } from "./components/TrashModal";
import { TaskProgressDock } from "./components/TaskProgressDock";
import type { ActiveProgressTask } from "./components/TaskProgressDock";
import { SafeShutdownModal } from "./components/SafeShutdownModal";
import { ShortcutsModal } from "./components/ShortcutsModal";
import { FooterBar } from "./components/FooterBar";
import { DebugOverlay } from "./components/DebugOverlay";

type SettingsTab = 'general' | 'credentials' | 'security' | 'maintenance' | 'stats';

function FavoritesViewerInner() {
  const { toasts, toast, dismissToast } = useToast();
  const lock = useAppLock(toast);
  const lib = useLibraryData(lock.safeMode);
  const sync = useSyncState(lib.loadData);

  // Persist settings to backend (debounced so resize drags / typing don't flood disk writes)
  const persistTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const persistSettings = useCallback(() => {
    if (persistTimerRef.current) clearTimeout(persistTimerRef.current);
    persistTimerRef.current = setTimeout(async () => {
      try {
        const settings: Record<string, string> = {};
        const keys = ["grid_columns", "preferred_sort_order", "items_per_page", "blacklist_tags", "feed_detail_width", "library_detail_width", "e621_feeds"];
        keys.forEach(key => { const val = localStorage.getItem(key); if (val !== null) settings[key] = val; });
        await invoke("save_app_settings", { json: JSON.stringify(settings) });
      } catch (e) { console.warn("Failed to persist settings:", e); }
    }, 400);
  }, []);
  useEffect(() => () => { if (persistTimerRef.current) clearTimeout(persistTimerRef.current); }, []);

  // ─── Tab state ───
  const [activeTab, setActiveTab] = useState('viewer');
  const [settingsTab, setSettingsTab] = useState<SettingsTab>('general');
  const [imageMenu, setImageMenu] = useState<ImageMenuState>(null);
  const [syncingAll, setSyncingAll] = useState(false);
  const [exportingZip, setExportingZip] = useState(false);
  const [zipProgress, setZipProgress] = useState<ZipExportProgress | null>(null);
  const [autoPoolProgress, setAutoPoolProgress] = useState<PoolSyncProgress | null>(null);
  const [thumbBackfillProgress, setThumbBackfillProgress] = useState<MaintenanceProgress | null>(null);
  const [healthRepairProgress, setHealthRepairProgress] = useState<MaintenanceProgress | null>(null);
  const prevHealthRepairRunningRef = useRef(false);

  // ─── Feeds ───
  const [feeds, setFeeds] = useState<Feed[]>([]);
  const [feedPosts, setFeedPosts] = useState<Record<number, E621Post[]>>({});
  const [loadingFeeds, setLoadingFeeds] = useState<Record<number, boolean>>({});
  const [feedPaging, setFeedPaging] = useState<Record<number, FeedPagingState>>({});
  const [newFeedQuery, setNewFeedQuery] = useState('');
  const [newFeedName, setNewFeedName] = useState('');
  const [selectedFeedId, setSelectedFeedId] = useState<number | null>(null);
  const [showAddFeedModal, setShowAddFeedModal] = useState(false);
  const [editingFeedId, setEditingFeedId] = useState<number | null>(null);
  const [feedSearchInput, setFeedSearchInput] = useState('');
  const [feedSearchQuery, setFeedSearchQuery] = useState('');
  const [feedSearchResults, setFeedSearchResults] = useState<E621Post[]>([]);
  const [feedSearchLoading, setFeedSearchLoading] = useState(false);
  const [feedSearchLoadingMore, setFeedSearchLoadingMore] = useState(false);
  const [feedSearchPaging, setFeedSearchPaging] = useState<FeedPagingState>({ beforeId: null, page: 1, done: false });
  const feedSearchLoadingRef = useRef(false);
  const feedSearchPagingRef = useRef<FeedPagingState>({ beforeId: null, page: 1, done: false });
  useEffect(() => { feedSearchPagingRef.current = feedSearchPaging; }, [feedSearchPaging]);
  const [feedFullscreenVideoSrc, setFeedFullscreenVideoSrc] = useState("");
  const [selectedFeedPost, setSelectedFeedPost] = useState<E621Post | null>(null);
  const [feedPostIndex, setFeedPostIndex] = useState(0);
  const [feedDetailOpen, setFeedDetailOpen] = useState(false);
  const [feedDetailWidth, setFeedDetailWidth] = useState(() => Number(localStorage.getItem('feed_detail_width') || 500));
  const [feedSlideshow, setFeedSlideshow] = useState(false);
  const [feedFadeIn, setFeedFadeIn] = useState(true);
  const [feedImageLoading, setFeedImageLoading] = useState(true);
  const [feedViewerOverlay, setFeedViewerOverlay] = useState(false);
  const [feedActionBusy, setFeedActionBusy] = useState<Record<number, boolean>>({});
  const [feedDrag, setFeedDrag] = useState<{
    id: number; ghostX: number; ghostY: number; ghostWidth: number; ghostHeight: number; ghostLabel: string; insertIndex: number;
  } | null>(null);
  const feedPillRefs = useRef<Map<number, HTMLElement>>(new Map());
  const feedDragStartRef = useRef<{ x: number; y: number; id: number; index: number } | null>(null);
  const feedDragCleanupRef = useRef<(() => void) | null>(null);
  const feedDragRef = useRef(feedDrag);
  useEffect(() => { feedDragRef.current = feedDrag; }, [feedDrag]);
  const feedsContainerRef = useRef<HTMLDivElement>(null);
  const libraryGridRef = useRef<HTMLDivElement>(null);
  const lastSyncErrorRef = useRef<string | null>(null);
  const prevSyncRunningRef = useRef(false);
  const loadingFeedsRef = useRef<Record<number, boolean>>({});
  const feedPagingRef = useRef<Record<number, FeedPagingState>>({});
  useEffect(() => { loadingFeedsRef.current = loadingFeeds; }, [loadingFeeds]);
  useEffect(() => { feedPagingRef.current = feedPaging; }, [feedPaging]);

  const loadFeeds = useCallback(() => {
    try { const stored = localStorage.getItem('e621_feeds'); if (stored) setFeeds(JSON.parse(stored)); }
    catch (e) { console.warn("Failed to load feeds from localStorage:", e); }
  }, []);

  const [blacklist, setBlacklist] = useState(() => localStorage.getItem('blacklist_tags') || "");

  useEffect(() => { localStorage.setItem('blacklist_tags', blacklist); }, [blacklist]);

  const saveFeeds = useCallback((newFeeds: Feed[]) => {
    localStorage.setItem("e621_feeds", JSON.stringify(newFeeds));
    setFeeds(newFeeds);
    persistSettings();
  }, [persistSettings]);

  const invalidateFeed = useCallback((feedId: number) => {
    setFeedPosts(prev => { const copy = { ...prev }; delete copy[feedId]; return copy; });
    setFeedPaging(prev => { const copy = { ...prev }; delete copy[feedId]; return copy; });
  }, []);

  const removeFeed = useCallback((feedId: number) => {
    saveFeeds(feeds.filter(f => f.id !== feedId));
    invalidateFeed(feedId);
  }, [feeds, saveFeeds, invalidateFeed]);

  const usesNumericOrderPaging = (q: string) =>
    /\border:(?!id(?:_desc)?\b)\S+/i.test(q);

  const fetchFeedPosts = useCallback(async (feedId: number, query: string, opts?: { reset?: boolean }) => {
    const reset = opts?.reset ?? false;
    const keepDetailOpen = feedDetailOpen;
    if (!sync.e621CredInfo.username || !sync.e621CredInfo.has_api_key) {
      if (!sync.credWarned) { toast("Set e621 credentials in Settings first.", "error"); sync.setCredWarned(true); }
      return;
    }
    if (loadingFeedsRef.current[feedId]) return;
    const currentPaging = feedPagingRef.current[feedId];
    if (!reset && (currentPaging?.done || /\border:random\b/i.test(query))) return;
    loadingFeedsRef.current = { ...loadingFeedsRef.current, [feedId]: true };
    setLoadingFeeds(prev => ({ ...prev, [feedId]: true }));
    try {
      const numericMode = usesNumericOrderPaging(query);
      const nextPageNum = reset ? 1 : ((currentPaging?.page ?? 1) + 1);
      const pageParam = reset
        ? "1"
        : numericMode
        ? String(nextPageNum)
        : currentPaging?.beforeId
        ? `b${currentPaging.beforeId}`
        : String(nextPageNum);
      const safeQuery = lock.safeMode ? query.split(/\s+/).filter(t => !/^-?rating:/.test(t)).concat("rating:s").join(" ") : query;
      const data = await invoke<{ posts: E621Post[] }>("e621_fetch_posts", { tags: safeQuery, limit: FEED_PAGE_LIMIT, page: pageParam });
      const rawPosts = data.posts || [];
      const blTags = blacklist?.toLowerCase().split(/[\s\n]+/).filter(Boolean) || [];
      const filteredPosts = rawPosts.filter((post) => {
        if (blTags.length === 0) return true;
        const pTags = [...post.tags.general, ...post.tags.species, ...post.tags.character, ...post.tags.artist, ...post.tags.copyright, ...post.tags.meta, ...post.tags.lore];
        return !pTags.some((t) => blTags.includes(t));
      });
      let addedNew = 0;
      setFeedPosts(prev => {
        const existing = reset ? [] : (prev[feedId] || []);
        const prevCount = existing.length;
        const uniqueMap = new Map<number, E621Post>();
        [...existing, ...filteredPosts].forEach((p) => uniqueMap.set(p.id, p));
        const merged = Array.from(uniqueMap.values());
        addedNew = merged.length - prevCount;
        return { ...prev, [feedId]: merged };
      });
      const minId = rawPosts.reduce((m, p) => Math.min(m, p.id), Number.POSITIVE_INFINITY);
      const nextBeforeId = minId !== Number.POSITIVE_INFINITY
        ? (reset ? minId : Math.min(minId, currentPaging?.beforeId ?? minId))
        : (currentPaging?.beforeId ?? null);
      // Do not mark done prematurely when a page has slightly fewer than FEED_PAGE_LIMIT items
      // due to deleted/hidden posts on e621; only stop when e621 returns 0 posts or no new posts.
      const isDone = rawPosts.length === 0 || (!reset && addedNew === 0 && rawPosts.length < FEED_PAGE_LIMIT / 2);
      const nextPaging: FeedPagingState = { beforeId: nextBeforeId, page: nextPageNum, done: isDone };
      feedPagingRef.current = { ...feedPagingRef.current, [feedId]: nextPaging };
      setFeedPaging(prev => ({ ...prev, [feedId]: nextPaging }));
      if (reset && keepDetailOpen) {
        setFeedPostIndex(0);
        setSelectedFeedPost(filteredPosts[0] ?? null);
      }
    } catch (e) {
      console.error('Error fetching feed:', e);
      toast("Error fetching feed: " + (e instanceof Error ? e.message : String(e)), "error");
    } finally {
      loadingFeedsRef.current = { ...loadingFeedsRef.current, [feedId]: false };
      setLoadingFeeds(prev => ({ ...prev, [feedId]: false }));
    }
  }, [sync.e621CredInfo, sync.credWarned, lock.safeMode, blacklist, feedDetailOpen, toast]);

  const searchFeedPosts = useCallback(async (query: string, opts?: { loadMore?: boolean }) => {
    const loadMore = opts?.loadMore ?? false;
    if (!sync.e621CredInfo.username || !sync.e621CredInfo.has_api_key) {
      if (!sync.credWarned) { toast("Set e621 credentials in Settings first.", "error"); sync.setCredWarned(true); }
      return;
    }
    const q = query.trim();
    if (!q) return;
    if (loadMore) {
      if (feedSearchLoadingRef.current || feedSearchPagingRef.current.done || /\border:random\b/i.test(q)) return;
      feedSearchLoadingRef.current = true;
      setFeedSearchLoadingMore(true);
    } else {
      const keepDetailOpen = feedDetailOpen;
      setFeedSearchQuery(q);
      setFeedSearchLoading(true);
      setFeedSearchResults([]);
      setSelectedFeedId(null);
      setFeedPostIndex(0);
      feedSearchLoadingRef.current = true;
      const initialPaging: FeedPagingState = { beforeId: null, page: 1, done: false };
      feedSearchPagingRef.current = initialPaging;
      setFeedSearchPaging(initialPaging);
      void keepDetailOpen;
    }

    const keepDetailOpen = feedDetailOpen;
    try {
      const numericMode = usesNumericOrderPaging(q);
      const prevPaging = feedSearchPagingRef.current;
      const nextPageNum = loadMore ? ((prevPaging.page ?? 1) + 1) : 1;
      const pageParam = !loadMore
        ? "1"
        : numericMode
        ? String(nextPageNum)
        : prevPaging.beforeId
        ? `b${prevPaging.beforeId}`
        : String(nextPageNum);
      const safeQuery = lock.safeMode ? q.split(/\s+/).filter(t => !/^-?rating:/.test(t)).concat("rating:s").join(" ") : q;
      const data = await invoke<{ posts: E621Post[] }>("e621_fetch_posts", { tags: safeQuery, limit: FEED_PAGE_LIMIT, page: pageParam });
      const rawPosts = data.posts || [];
      const blTags = blacklist?.toLowerCase().split(/[\s\n]+/).filter(Boolean) || [];
      const filteredPosts = rawPosts.filter((post) => {
        if (blTags.length === 0) return true;
        const pTags = [...post.tags.general, ...post.tags.species, ...post.tags.character, ...post.tags.artist, ...post.tags.copyright, ...post.tags.meta, ...post.tags.lore];
        return !pTags.some((t) => blTags.includes(t));
      });
      let addedNew = 0;
      setFeedSearchResults(prev => {
        const base = loadMore ? prev : [];
        const uniqueMap = new Map<number, E621Post>();
        [...base, ...filteredPosts].forEach((p) => uniqueMap.set(p.id, p));
        const merged = Array.from(uniqueMap.values());
        addedNew = merged.length - base.length;
        return merged;
      });
      const minId = rawPosts.reduce((m, p) => Math.min(m, p.id), Number.POSITIVE_INFINITY);
      const nextBeforeId = minId !== Number.POSITIVE_INFINITY
        ? (!loadMore ? minId : Math.min(minId, prevPaging.beforeId ?? minId))
        : prevPaging.beforeId;
      const isDone = rawPosts.length === 0 || (loadMore && addedNew === 0 && rawPosts.length < FEED_PAGE_LIMIT / 2);
      const nextPaging: FeedPagingState = { beforeId: nextBeforeId, page: nextPageNum, done: isDone };
      feedSearchPagingRef.current = nextPaging;
      setFeedSearchPaging(nextPaging);
      if (!loadMore && keepDetailOpen) setSelectedFeedPost(filteredPosts[0] ?? null);
    } catch (e) {
      if (!loadMore && keepDetailOpen) setSelectedFeedPost(null);
      toast("Search error: " + (e instanceof Error ? e.message : String(e)), "error");
    } finally {
      feedSearchLoadingRef.current = false;
      setFeedSearchLoading(false);
      setFeedSearchLoadingMore(false);
    }
  }, [sync.e621CredInfo, sync.credWarned, lock.safeMode, blacklist, feedDetailOpen, toast]);

  const ensureFavorite = useCallback(async (feedId: number, post: E621Post) => {
    const id = post.id;
    const isFav = post.is_favorited;
    try {
      setFeedActionBusy(prev => ({ ...prev, [id]: true }));
      if (isFav) {
        await invoke("e621_unfavorite", { postId: id });
        const upd = (p: E621Post) => p.id === id ? { ...p, is_favorited: false } : p;
        if (feedId === -1) setFeedSearchResults(prev => prev.map(upd));
        else setFeedPosts(prev => ({ ...prev, [feedId]: (prev[feedId] || []).map(upd) }));
        setSelectedFeedPost(prev => prev && prev.id === id ? { ...prev, is_favorited: false } : prev);
      } else {
        if (!lib.downloadE621Ids().has(id)) {
          if (!post.file.url) throw new Error("This post has no original file URL (deleted/blocked).");
          await invoke("add_e621_post", { post: {
            id: post.id, file_url: post.file.url, file_ext: post.file.ext, file_md5: post.file.md5,
            rating: post.rating, fav_count: post.fav_count, score_total: post.score.total,
            created_at: post.created_at, sources: post.sources || [], pools: post.pools || [],
            tags: { general: post.tags.general, species: post.tags.species, character: post.tags.character, artist: post.tags.artist, meta: post.tags.meta, lore: post.tags.lore, copyright: post.tags.copyright },
          }});
          await lib.loadData(false);
        }
        await invoke("e621_favorite", { postId: id });
        const upd = (p: E621Post) => p.id === id ? { ...p, is_favorited: true } : p;
        if (feedId === -1) setFeedSearchResults(prev => prev.map(upd));
        else setFeedPosts(prev => ({ ...prev, [feedId]: (prev[feedId] || []).map(upd) }));
        setSelectedFeedPost(prev => prev && prev.id === id ? { ...prev, is_favorited: true } : prev);
      }
    } catch (e) {
      toast(e instanceof Error ? e.message : String(e), "error");
    } finally {
      setFeedActionBusy(prev => ({ ...prev, [id]: false }));
    }
  }, [lib, toast]);

  const goToNextFeedPost = useCallback(() => {
    setFeedFadeIn(false);
    setTimeout(() => {
      setFeedPostIndex(prev => {
        const posts = getCurrentFeedPosts();
        if (posts.length === 0) return 0;
        const nextIndex = (prev + 1) % posts.length;
        setSelectedFeedPost(posts[nextIndex]);
        return nextIndex;
      });
      requestAnimationFrame(() => setFeedFadeIn(true));
    }, 200);
  }, [feedSearchInput, feedSearchResults, selectedFeedId, feedPosts]);

  const goToPrevFeedPost = useCallback(() => {
    setFeedFadeIn(false);
    setTimeout(() => {
      setFeedPostIndex(prev => {
        const posts = getCurrentFeedPosts();
        if (posts.length === 0) return 0;
        const prevIndex = (prev - 1 + posts.length) % posts.length;
        setSelectedFeedPost(posts[prevIndex]);
        return prevIndex;
      });
      requestAnimationFrame(() => setFeedFadeIn(true));
    }, 200);
  }, [feedSearchInput, feedSearchResults, selectedFeedId, feedPosts]);

  const getCurrentFeedPosts = useCallback(() => {
    return feedSearchInput && feedSearchInput.trim() === feedSearchQuery && feedSearchResults.length > 0 ? feedSearchResults
      : (selectedFeedId && feedPosts[selectedFeedId]) ? feedPosts[selectedFeedId] : [];
  }, [feedSearchInput, feedSearchQuery, feedSearchResults, selectedFeedId, feedPosts]);

  // Auto-select first post when switching feeds
  const prevFeedIdRef = useRef(selectedFeedId);
  const pendingFeedSelectRef = useRef<number | null>(null);
  useEffect(() => {
    if (selectedFeedId === null || feedSearchInput) return;
    const feedChanged = prevFeedIdRef.current !== selectedFeedId;
    prevFeedIdRef.current = selectedFeedId;
    if (feedChanged && feedDetailOpen) pendingFeedSelectRef.current = selectedFeedId;
    if (pendingFeedSelectRef.current !== selectedFeedId) return;
    const posts = feedPosts[selectedFeedId];
    if (posts && posts.length > 0) { setFeedPostIndex(0); setSelectedFeedPost(posts[0]); pendingFeedSelectRef.current = null; }
  }, [selectedFeedId, feedPosts, feedSearchInput, feedDetailOpen]);

  // ─── Slideshow UI ───
  const [fadeIn, setFadeIn] = useState(true);
  const [imageLoading, setImageLoading] = useState(true);
  const [isSlideshow, setIsSlideshow] = useState(false);
  const [slideshowSpeed, setSlideshowSpeed] = useState(5000);
  const [autoMuteVideos, setAutoMuteVideos] = useState(false);
  const [waitForVideoEnd, setWaitForVideoEnd] = useState(true);
  const [viewerOverlay, setViewerOverlay] = useState(false);
  const [showHud, setShowHud] = useState(true);
  const hudHoverRef = useRef(false);
  const hudTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const feedHudLastMouseRef = useRef<{ x: number; y: number } | null>(null);
  const [showSpeedSlider, setShowSpeedSlider] = useState(false);
  const speedSliderRef = useRef<HTMLDivElement>(null);
  const savedVideoTimeRef = useRef(0);
  const savedFeedVideoTimeRef = useRef(0);

  const scheduleHudHide = useCallback(() => {
    if (hudTimerRef.current) clearTimeout(hudTimerRef.current);
    hudTimerRef.current = setTimeout(() => { if (!hudHoverRef.current) setShowHud(false); }, 2500);
  }, []);

  const pokeHud = useCallback(() => { setShowHud(true); scheduleHudHide(); }, [scheduleHudHide]);

  useEffect(() => {
    if (viewerOverlay || feedViewerOverlay) {
      hudHoverRef.current = false;
      feedHudLastMouseRef.current = null;
      pokeHud();
    } else {
      hudHoverRef.current = false;
      if (hudTimerRef.current) clearTimeout(hudTimerRef.current);
    }
  }, [viewerOverlay, feedViewerOverlay, pokeHud]);
  useEffect(() => { return () => { if (hudTimerRef.current) clearTimeout(hudTimerRef.current); }; }, []);
  useEffect(() => {
    if (!showSpeedSlider) return;
    const handleClickOutside = (e: MouseEvent) => { if (speedSliderRef.current && !speedSliderRef.current.contains(e.target as Node)) setShowSpeedSlider(false); };
    document.addEventListener('mousedown', handleClickOutside);
    return () => document.removeEventListener('mousedown', handleClickOutside);
  }, [showSpeedSlider]);

  // Slideshow timer
  useEffect(() => {
    if (!isSlideshow || lib.itemCount === 0) return;
    if (waitForVideoEnd && lib.currentItem && (["mp4", "webm"].includes((lib.currentItem.ext || "").toLowerCase()))) return;
    const timeout = setTimeout(() => {
      setFadeIn(false);
      setTimeout(() => {
        lib.setCurrentIndex(prev => { const len = lib.itemsRef.current.length; return len === 0 ? 0 : (prev + 1) % len; });
        requestAnimationFrame(() => setFadeIn(true));
      }, 200);
    }, slideshowSpeed);
    return () => clearTimeout(timeout);
  }, [isSlideshow, slideshowSpeed, waitForVideoEnd, lib.currentIndex, lib.itemCount]);

  // Feed slideshow timer
  useEffect(() => {
    const posts = getCurrentFeedPosts();
    if (!feedSlideshow || posts.length === 0 || !selectedFeedPost) return;
    const ext = (selectedFeedPost.file.ext || '').toLowerCase();
    if (waitForVideoEnd && (ext === 'mp4' || ext === 'webm')) return;
    const timeout = setTimeout(() => {
      setFeedFadeIn(false);
      setTimeout(() => {
        const nextIndex = (feedPostIndex + 1) % posts.length;
        setFeedPostIndex(nextIndex);
        setSelectedFeedPost(posts[nextIndex]);
        requestAnimationFrame(() => setFeedFadeIn(true));
      }, 200);
    }, slideshowSpeed);
    return () => clearTimeout(timeout);
  }, [feedSlideshow, slideshowSpeed, waitForVideoEnd, selectedFeedPost, feedPostIndex, getCurrentFeedPosts]);

  // ─── Pools / Comics & Updater ───
  const comics = useComicsState(lib.itemsPerPage, toast);
  const updater = useUpdater(toast);
  const [devToolsEnabled, setDevToolsEnabled] = useState(() => localStorage.getItem('dev_tools_enabled') === 'true');
  const [debugOverlayEnabled, setDebugOverlayEnabled] = useState(false);

  useEffect(() => {
    invoke<boolean>("get_diagnostics_enabled")
      .then((v) => setDebugOverlayEnabled(!!v))
      .catch(() => {});
  }, [lib.libraryRoot]);
  useEffect(() => { localStorage.setItem('dev_tools_enabled', String(devToolsEnabled)); }, [devToolsEnabled]);
  const [showShortcutsModal, setShowShortcutsModal] = useState(false);

  // ─── Trash ───
  const [showTrashModal, setShowTrashModal] = useState(false);
  const [trashedItems, setTrashedItems] = useState<LibraryItem[]>([]);
  const [trashCount, setTrashCount] = useState(0);

  const loadTrash = useCallback(async () => {
    const rows = await invoke<ItemDto[]>("get_trashed_items", { safeMode: lock.safeMode });
    setTrashedItems(rows.map(mapItemDto));
    setShowTrashModal(true);
  }, [lock.safeMode]);

  const handleRestore = useCallback(async (itemId: number) => {
    await invoke("restore_item", { itemId });
    setTrashedItems(prev => prev.filter(i => i.item_id !== itemId));
    setTrashCount(prev => Math.max(0, prev - 1));
    lib.loadData(false);
  }, [lib]);

  const handleEmptyTrash = useCallback(() => {
    setConfirmModal({ title: "Empty Trash", message: "Permanently delete all items in trash? This cannot be undone.", okLabel: "Delete Forever", onConfirm: async () => { await invoke("empty_trash"); setTrashedItems([]); setTrashCount(0); } });
  }, []);

  // ─── Import ───
  const [showImportModal, setShowImportModal] = useState(false);
  const [importFiles, setImportFiles] = useState<string[]>([]);
  const [importTagInput, setImportTagInput] = useState('');
  const [importTags, setImportTags] = useState<string[]>([]);
  const [importRating, setImportRating] = useState<string>('s');
  const [importSourceInput, setImportSourceInput] = useState('');
  const [importSources, setImportSources] = useState<string[]>([]);
  const [importLoading, setImportLoading] = useState(false);
  const [isDraggingFiles, setIsDraggingFiles] = useState(false);

  const importModalOpenRef = useRef(false);
  useEffect(() => { importModalOpenRef.current = showImportModal; }, [showImportModal]);

  useEffect(() => {
    if (!lib.libraryRoot || lock.isLocked) return;
    let active = true;
    let unlisten: (() => void) | null = null;
    const allowedExts = new Set(["png", "jpg", "jpeg", "gif", "webp", "avif", "mp4", "webm", "mov"]);

    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (!active) return;
        const payload = event.payload;
        if (payload.type === "enter" || payload.type === "over") {
          setIsDraggingFiles(true);
        } else if (payload.type === "leave") {
          setIsDraggingFiles(false);
        } else if (payload.type === "drop") {
          setIsDraggingFiles(false);
          const supported = (payload.paths || []).filter((p) => {
            const ext = p.split(".").pop()?.toLowerCase() ?? "";
            return allowedExts.has(ext);
          });
          if (supported.length === 0) {
            toast("No supported image or video files found.", "info");
            return;
          }
          if (importModalOpenRef.current) {
            setImportFiles((prev) => Array.from(new Set([...prev, ...supported])));
          } else {
            setImportFiles(Array.from(new Set(supported)));
            setImportTags([]);
            setImportTagInput("");
            setImportRating("s");
            setImportSources([]);
            setImportSourceInput("");
            setShowImportModal(true);
          }
        }
      })
      .then((fn) => {
        if (active) unlisten = fn;
        else fn();
      })
      .catch(() => {});

    return () => {
      active = false;
      setIsDraggingFiles(false);
      if (unlisten) unlisten();
    };
  }, [lib.libraryRoot, lock.isLocked, toast]);

  const selectImportFiles = useCallback(async () => {
    const files = await openDialog({ multiple: true, filters: [{ name: 'Images', extensions: ['png', 'jpg', 'jpeg', 'gif', 'webp', 'avif'] }, { name: 'Videos', extensions: ['mp4', 'webm'] }, { name: 'All Files', extensions: ['*'] }] });
    if (!files) return;
    const paths = Array.isArray(files) ? files : [files];
    setImportFiles(prev => { const set = new Set(prev); paths.forEach(p => set.add(p)); return Array.from(set); });
  }, []);

  const openImportModal = useCallback(async () => {
    const files = await openDialog({ multiple: true, filters: [{ name: 'Images', extensions: ['png', 'jpg', 'jpeg', 'gif', 'webp', 'avif'] }, { name: 'Videos', extensions: ['mp4', 'webm'] }, { name: 'All Files', extensions: ['*'] }] });
    if (!files) return;
    const paths = Array.isArray(files) ? files : [files];
    if (paths.length === 0) return;
    setImportFiles(paths); setImportTags([]); setImportTagInput(''); setImportRating('s'); setImportSources([]); setImportSourceInput(''); setShowImportModal(true);
  }, []);

  const handleImport = useCallback(async () => {
    if (importFiles.length === 0) return;
    setImportLoading(true);
    try {
      const result = await invoke<number>("import_local_files", { filePaths: importFiles, tags: importTags, rating: importRating, sources: importSources });
      toast(`Imported ${result} file(s).`, "success");
      setShowImportModal(false); setImportFiles([]); setImportTags([]); setImportRating('s'); setImportSources([]); setImportTagInput(''); setImportSourceInput('');
      await lib.loadData(false);
    } catch (e) { toast("Import failed: " + (e instanceof Error ? e.message : String(e)), "error"); }
    finally { setImportLoading(false); }
  }, [importFiles, importTags, importRating, importSources, lib, toast]);

  // ─── Edit modal ───
  const [showEditModal, setShowEditModal] = useState(false);
  const [editingTags, setEditingTags] = useState<string[]>([]);
  const [newTagInput, setNewTagInput] = useState('');
  const [editingSources, setEditingSources] = useState<string[]>([]);
  const [editingRating, setEditingRating] = useState('s');
  const [newSourceInput, setNewSourceInput] = useState('');

  const openEditModal = useCallback(() => {
    if (!lib.currentItem) return;
    setEditingTags([...(lib.currentItem.tags || [])]);
    setEditingSources([...(lib.currentItem.sources || [])]);
    setEditingRating(lib.currentItem.rating || 's');
    setNewTagInput(''); setNewSourceInput('');
    setShowEditModal(true);
  }, [lib.currentItem]);

  const saveMetadata = useCallback(async () => {
    if (!lib.currentItem) return;
    try {
      await invoke("update_item_tags", { itemId: lib.currentItem.item_id, tags: editingTags });
      await invoke("update_item_rating", { itemId: lib.currentItem.item_id, rating: editingRating });
      await invoke("update_item_sources", { itemId: lib.currentItem.item_id, sources: editingSources });
      lib.setItems(prev => prev.map(item => item.item_id === lib.currentItem!.item_id ? { ...item, tags: editingTags, rating: editingRating, sources: editingSources } : item));
      setShowEditModal(false);
    } catch (error) { console.error("Failed to save metadata:", error); toast("Failed to save: " + String(error), "error"); }
  }, [lib.currentItem, editingTags, editingRating, editingSources, lib.setItems, toast]);

  const deleteCurrentItem = useCallback(async () => {
    if (!lib.currentItem) return;
    const deletedId = lib.currentItem.item_id;
    await invoke("trash_item", { itemId: deletedId });
    setTrashCount(prev => prev + 1);
    lib.setItems(prev => { const next = prev.filter(i => i.item_id !== deletedId); lib.itemsRef.current = next; return next; });
    lib.setCurrentIndex(ci => {
      const len = lib.itemsRef.current.length;
      return len === 0 ? 0 : Math.min(ci, len - 1);
    });
  }, [lib]);

  // ─── Confirm modal & safe shutdown prompt ───
  const [confirmModal, setConfirmModal] = useState<ConfirmOpts | null>(null);
  const [pendingCloseTasks, setPendingCloseTasks] = useState<string[] | null>(null);
  const [shuttingDown, setShuttingDown] = useState(false);

  // ─── Library detail / navigation ───
  const ext = (lib.currentItem?.ext || "").toLowerCase();
  const isVideo = ext === 'mp4' || ext === 'webm';
  const detailVideoRef = useRef<HTMLVideoElement | null>(null);
  const fullscreenVideoRef = useRef<HTMLVideoElement | null>(null);
  const feedDetailVideoRef = useRef<HTMLVideoElement | null>(null);
  const feedFullscreenVideoRef = useRef<HTMLVideoElement | null>(null);

  useEffect(() => {
    const video = feedFullscreenVideoRef.current;
    if (!video) return;
    const shouldMute = lock.globalMute || autoMuteVideos;
    video.muted = shouldMute;
    if (!shouldMute && video.volume === 0) {
      video.volume = 1.0;
    }
  }, [lock.globalMute, autoMuteVideos, feedViewerOverlay, selectedFeedPost?.id]);

  useEffect(() => {
    const video = feedFullscreenVideoRef.current;
    return () => {
      if (video) {
        video.pause();
        video.removeAttribute("src");
        video.load();
      }
    };
  }, [selectedFeedPost?.id, feedViewerOverlay]);

  // Proxy fullscreen Discover video through local MediaServer so looping plays smoothly from disk/RAM
  useEffect(() => {
    if (!feedViewerOverlay || !selectedFeedPost) {
      setFeedFullscreenVideoSrc("");
      return;
    }
    const isVid = selectedFeedPost.file.ext === 'webm' || selectedFeedPost.file.ext === 'mp4';
    if (!isVid) {
      setFeedFullscreenVideoSrc("");
      return;
    }
    const mediaUrl = selectedFeedPost.file.url || selectedFeedPost.sample.url;
    if (!mediaUrl) {
      setFeedFullscreenVideoSrc("");
      return;
    }
    let active = true;
    invoke<string>("proxy_remote_media", { url: mediaUrl })
      .then(async (localPath) => {
        if (!active) return;
        try {
          const httpUrl = await invoke<string | null>("get_media_url", { path: localPath });
          if (active && httpUrl) {
            setFeedFullscreenVideoSrc(httpUrl);
            return;
          }
        } catch { /* fall through */ }
        if (active) setFeedFullscreenVideoSrc(mediaUrl);
      })
      .catch(() => {
        if (active) setFeedFullscreenVideoSrc(mediaUrl);
      });
    return () => { active = false; };
  }, [feedViewerOverlay, selectedFeedPost?.id]);

  // Auto-load more when near end in single view
  useEffect(() => {
    const threshold = Math.max(0, lib.itemCount - 50);
    if (lib.hasMoreItems && lib.currentIndex >= threshold && lib.itemCount > 0) {
      lib.loadMoreItems();
    }
  }, [lib.currentIndex, lib.itemCount, lib.hasMoreItems, lib.loadMoreItems]);

  // Image preloading (only when viewing an item in detail pane or fullscreen, bounded cache)
  const imageCacheRef = useRef<Set<string>>(new Set());
  useEffect(() => {
    if (lib.itemCount === 0 || (!lib.libraryDetailOpen && !viewerOverlay)) return;
    const preloadIndexes = [lib.currentIndex, (lib.currentIndex + 1) % lib.itemCount, (lib.currentIndex + 2) % lib.itemCount, (lib.currentIndex - 1 + lib.itemCount) % lib.itemCount];
    const images: HTMLImageElement[] = [];
    preloadIndexes.forEach(idx => {
      const item = lib.items[idx];
      if (!item || imageCacheRef.current.has(item.url) || ["mp4", "webm"].includes((item.ext || "").toLowerCase())) return;
      const img = new Image();
      img.src = item.url;
      img.onload = () => {
        const cache = imageCacheRef.current;
        cache.add(item.url);
        if (cache.size > 64) {
          const oldest = cache.values().next().value;
          if (oldest !== undefined) cache.delete(oldest);
        }
      };
      images.push(img);
    });
    return () => { images.forEach(img => { img.onload = null; img.onerror = null; img.src = "data:,"; }); };
  }, [lib.currentIndex, lib.itemCount, lib.items, lib.libraryDetailOpen, viewerOverlay]);

  // Pool pools on item change
  useEffect(() => {
    if (!lib.currentItem || lib.currentItem.source !== 'e621') { lib.setCurrentPostPools([]); return; }
    let cancelled = false;
    invoke<PoolInfo[]>("get_post_pools", { sourceId: lib.currentItem.source_id }).then(pools => { if (!cancelled) lib.setCurrentPostPools(pools); }).catch(() => { if (!cancelled) lib.setCurrentPostPools([]); });
    return () => { cancelled = true; };
  }, [lib.currentItem?.item_id]);

  // Autoscroll
  const autoscrollTargetRef = useRef<HTMLElement | null>(null);
  const [autoscroll, setAutoscroll] = useState(false);
  const [autoscrollSpeed, setAutoscrollSpeed] = useState(1);
  useEffect(() => {
    if (!autoscroll) return;
    let frameId: number;
    let lastTime = performance.now();
    const scroll = (now: number) => {
      const delta = (now - lastTime) / 16.667;
      lastTime = now;
      if (!autoscrollTargetRef.current) { const candidates = document.querySelectorAll('.overflow-y-auto'); for (const el of candidates) { if (el.scrollHeight > el.clientHeight) { autoscrollTargetRef.current = el as HTMLElement; break; } } }
      if (autoscrollTargetRef.current) autoscrollTargetRef.current.scrollBy(0, Math.round(autoscrollSpeed * delta));
      else window.scrollBy(0, Math.round(autoscrollSpeed * delta));
      frameId = requestAnimationFrame(scroll);
    };
    frameId = requestAnimationFrame(scroll);
    return () => { cancelAnimationFrame(frameId); autoscrollTargetRef.current = null; };
  }, [autoscroll, autoscrollSpeed, activeTab]);

  // Sort order/blacklist persist
  useEffect(() => { try { localStorage.setItem('preferred_sort_order', lib.sortOrder); } catch { /* ignore */ } }, [lib.sortOrder]);
  useEffect(() => { persistSettings(); }, [blacklist]);
  useEffect(() => { persistSettings(); }, [lib.sortOrder]);
  useEffect(() => { persistSettings(); }, [lib.gridColumns]);
  useEffect(() => { persistSettings(); }, [lib.itemsPerPage]);
  useEffect(() => { persistSettings(); }, [feedDetailWidth]);
  useEffect(() => { document.documentElement.style.backgroundColor = '#0f0f17'; document.body.style.backgroundColor = '#0f0f17'; return () => { document.documentElement.style.backgroundColor = ''; document.body.style.backgroundColor = ''; }; }, []);

  // Tag search effect
  useEffect(() => {
    if (!lib.pendingTagSearchRef.current) return;
    lib.pendingTagSearchRef.current = false;
    lib.setSelectedItemIds(new Set());
    lib.setHasMoreItems(true);
    lib.setLastClickedIndex(null);
    if (libraryGridRef.current) libraryGridRef.current.scrollTop = 0;
    lib.loadData(false, { resetView: true });
  }, [lib.selectedTags, lib.loadData]);

  // Reload on filter change
  const firstMountRef = useRef(true);
  useEffect(() => {
    const key = `${lib.sortOrder}|${lib.filterSource}|${lock.safeMode}`;
    if (lib.filterKeyRef.current === key) return;
    lib.filterKeyRef.current = key;
    if (firstMountRef.current) { firstMountRef.current = false; return; }
    if (!lib.initialLoading) {
      lib.loadRequestIdRef.current++;
      lib.hasMoreRef.current = true;
      lib.setSelectedItemIds(new Set());
      lib.setHasMoreItems(true);
      lib.setLastClickedIndex(null);
      if (libraryGridRef.current) libraryGridRef.current.scrollTop = 0;
      lib.loadData(false, { resetView: true });
    }
  }, [lib.sortOrder, lib.filterSource, lock.safeMode]);

  // Init effect
  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const locked = await invoke<boolean>("has_app_lock");
        lock.setHasLock(locked);
        if (!locked) {
          lock.setIsLocked(false);
          lock.setGlobalMute(false);
        }
        lock.setLockChecked(true);
      } catch {
        lock.setIsLocked(false);
        lock.setGlobalMute(false);
        lock.setLockChecked(true);
      }
      lib.setInitialLoading(true);
      try {
        const cfg = await invoke<AppConfig>("get_config");
        const root = cfg.library_root || "";
        lib.setLibraryRoot(root);
        if (root) {
          try {
            const settingsJson = await invoke<string>("load_app_settings");
            const saved = JSON.parse(settingsJson || "{}");
            if (saved["grid_columns"]) { lib.setGridColumns(Number(saved["grid_columns"])); localStorage.setItem("grid_columns", saved["grid_columns"]); }
            if (saved["preferred_sort_order"]) { lib.setSortOrder(saved["preferred_sort_order"]); localStorage.setItem("preferred_sort_order", saved["preferred_sort_order"]); }
            if (saved["items_per_page"]) { lib.setItemsPerPage(Number(saved["items_per_page"])); localStorage.setItem("items_per_page", saved["items_per_page"]); }
            if (saved["blacklist_tags"] !== undefined) { setBlacklist(saved["blacklist_tags"]); localStorage.setItem("blacklist_tags", saved["blacklist_tags"]); }
            if (saved["feed_detail_width"]) { setFeedDetailWidth(Number(saved["feed_detail_width"])); localStorage.setItem("feed_detail_width", saved["feed_detail_width"]); }
            if (saved["library_detail_width"]) { lib.setLibraryDetailWidth(Number(saved["library_detail_width"])); localStorage.setItem("library_detail_width", saved["library_detail_width"]); }
            if (saved["e621_feeds"]) localStorage.setItem("e621_feeds", saved["e621_feeds"]);
          } catch (e) { console.warn("Failed to restore settings from library:", e); }
          await invoke("auto_clean_trash").catch(() => {});
          await lib.loadData(false);
        } else { lib.setInitialLoading(false); }
        loadFeeds();
        await sync.refreshE621CredInfo();
        await sync.refreshFaCreds();
        await sync.refreshTwitterCreds();
        try { const cachedPools = await invoke<PoolInfo[]>("load_pools_cache"); if (cachedPools && cachedPools.length > 0 && !cancelled) comics.setPools(cachedPools); } catch { console.warn("No pools cache found"); }
      } catch (error) { if (!cancelled) console.error("Failed to initialize:", error); }
      finally { if (!cancelled) lib.setInitialLoading(false); }
    })();
    invoke<number>("get_trash_count").then(setTrashCount).catch(() => {});
    return () => { cancelled = true; };
  }, []);

  // Backend progress & auto-synced pools events
  useEffect(() => {
    let active = true;
    const unlisteners: (() => void)[] = [];

    listen<ZipExportProgress>("zip-export-progress", (e) => {
      if (active) setZipProgress(e.payload);
    }).then(fn => { if (active) unlisteners.push(fn); else fn(); }).catch(() => {});

    listen<PoolSyncProgress>("pool-sync-progress", (e) => {
      if (active) setAutoPoolProgress(e.payload.running ? e.payload : null);
    }).then(fn => { if (active) unlisteners.push(fn); else fn(); }).catch(() => {});

    listen<PoolInfo[]>("pools-updated", (e) => {
      if (active && Array.isArray(e.payload)) {
        comics.poolsRef.current = e.payload;
        comics.setPools(e.payload);
      }
    }).then(fn => { if (active) unlisteners.push(fn); else fn(); }).catch(() => {});

    listen<string[]>("app-close-requested", (e) => {
      if (active && Array.isArray(e.payload) && e.payload.length > 0) {
        setPendingCloseTasks(e.payload);
      }
    }).then(fn => { if (active) unlisteners.push(fn); else fn(); }).catch(() => {});

    listen<MaintenanceProgress>("thumb-backfill-progress", (e) => {
      if (active) setThumbBackfillProgress(e.payload);
    }).then(fn => { if (active) unlisteners.push(fn); else fn(); }).catch(() => {});

    listen<MaintenanceProgress>("health-repair-progress", (e) => {
      if (!active) return;
      const wasRunning = prevHealthRepairRunningRef.current;
      prevHealthRepairRunningRef.current = e.payload.running;
      setHealthRepairProgress(e.payload);
      if (wasRunning && !e.payload.running) {
        lib.loadData(false);
      }
    }).then(fn => { if (active) unlisteners.push(fn); else fn(); }).catch(() => {});

    return () => {
      active = false;
      unlisteners.forEach(fn => fn());
    };
  }, []);

  // Fullscreen exit handler
  useEffect(() => {
    const handler = () => {
      if (!document.fullscreenElement) {
        if (viewerOverlay && fullscreenVideoRef.current && isVideo) savedVideoTimeRef.current = fullscreenVideoRef.current.currentTime;
        if (feedViewerOverlay && feedFullscreenVideoRef.current) savedFeedVideoTimeRef.current = feedFullscreenVideoRef.current.currentTime;
        if (viewerOverlay) setViewerOverlay(false);
        if (feedViewerOverlay) setFeedViewerOverlay(false);
        if (isVideo) { setTimeout(() => { if (detailVideoRef.current) { if (savedVideoTimeRef.current > 0) { detailVideoRef.current.currentTime = savedVideoTimeRef.current; savedVideoTimeRef.current = 0; } detailVideoRef.current.play().catch(() => {}); } }, 300); }
        const isFeedVideo = selectedFeedPost && (selectedFeedPost.file.ext === 'webm' || selectedFeedPost.file.ext === 'mp4');
        if (isFeedVideo) { setTimeout(() => { if (feedDetailVideoRef.current) { if (savedFeedVideoTimeRef.current > 0) { feedDetailVideoRef.current.currentTime = savedFeedVideoTimeRef.current; savedFeedVideoTimeRef.current = 0; } feedDetailVideoRef.current.play().catch(() => {}); } }, 300); }
      }
    };
    document.addEventListener('fullscreenchange', handler);
    return () => document.removeEventListener('fullscreenchange', handler);
  }, [viewerOverlay, feedViewerOverlay, isVideo, selectedFeedPost]);

  // ─── Keyboard shortcuts ───
  const [showSettings, setShowSettings] = useState(false);
  const toggleSettings = useCallback((v: boolean | ((prev: boolean) => boolean)) => {
    setShowSettings(prev => {
      const next = typeof v === 'function' ? v(prev) : v;
      if (next && !prev) setSettingsTab('general');
      return next;
    });
  }, []);
  useKeyboardShortcuts({
    activeTab, viewerOverlay, feedViewerOverlay,
    showSettings, showShortcutsModal, showEditModal, showTrashModal, showAddFeedModal, showImportModal,
    showBulkTagModal: lib.showBulkTagModal,
    selectedPool: comics.selectedPool, comicReadingMode: comics.readingMode,
    selectedFeedId, feedDetailOpen, selectedFeedPost,
    libraryDetailOpen: lib.libraryDetailOpen, confirmModal,
    selectedItemIds: lib.selectedItemIds, hasLock: lock.hasLock,
    setShowSettings: toggleSettings, setShowShortcutsModal,
    setShowEditModal, setShowTrashModal, setShowAddFeedModal, setShowImportModal,
    setShowBulkTagModal: lib.setShowBulkTagModal,
    setViewerOverlay, setFeedViewerOverlay,
    setConfirmModal: ((v: unknown) => { if (v === null || typeof v === 'object') setConfirmModal(v as ConfirmOpts | null); }) as (v: unknown) => void,
    setLibraryDetailOpen: lib.setLibraryDetailOpen,
    setFeedDetailOpen,
    setSelectedFeedPost: ((v: unknown) => { setSelectedFeedPost(v as E621Post | null); }) as (v: unknown) => void,
    setFeedPostIndex,
    setComicScale: comics.setComicScale,
    setAutoMuteVideos,
    setWaitForVideoEnd,
    pokeHud, goToPrev: (manual: boolean) => goToPrev(manual),
    goToNext: (manual: boolean) => goToNext(manual),
    openEditModal, closePool: comics.closePool,
    goToPrevComicPage: comics.goToPrevComicPage,
    goToNextComicPage: comics.goToNextComicPage,
    deselectAll: lib.deselectAll, selectAll: lib.selectAll,
    goToPrevFeedPost, goToNextFeedPost,
    ensureFavorite: ensureFavorite as (feedId: number, post: unknown) => Promise<void>,
    setIsLockedTrue: lock.setIsLockedTrue,
    detailVideoRef, fullscreenVideoRef, feedDetailVideoRef, feedFullscreenVideoRef,
    savedVideoTimeRef, savedFeedVideoTimeRef, isVideo,
    selectedFeedPostData: selectedFeedPost as unknown as { file: { ext: string } } | null,
  });

  // goToPrev/goToNext for keyboard shortcuts
  const goToNext = useCallback((manual = false) => {
    if (viewerOverlay && manual) pokeHud();
    const len = lib.itemsRef.current.length;
    if (len === 0) return;
    if (lib.currentIndex >= len - 1 && lib.hasMoreRef.current) { lib.loadMoreItems(); return; }
    if (viewerOverlay) {
      setFadeIn(false);
      setTimeout(() => { lib.setCurrentIndex(prev => { const l = lib.itemsRef.current.length; return l === 0 ? 0 : (prev + 1) % l; }); requestAnimationFrame(() => setFadeIn(true)); }, 200);
    } else { lib.setCurrentIndex(prev => { const l = lib.itemsRef.current.length; return l === 0 ? 0 : (prev + 1) % l; }); }
  }, [viewerOverlay, pokeHud, lib]);

  const goToPrev = useCallback((manual = false) => {
    if (viewerOverlay && manual) pokeHud();
    if (viewerOverlay) {
      setFadeIn(false);
      setTimeout(() => { lib.setCurrentIndex(prev => { const len = lib.itemsRef.current.length; return len === 0 ? 0 : (prev - 1 + len) % len; }); requestAnimationFrame(() => setFadeIn(true)); }, 200);
    } else { lib.setCurrentIndex(prev => { const len = lib.itemsRef.current.length; return len === 0 ? 0 : (prev - 1 + len) % len; }); }
  }, [viewerOverlay, pokeHud, lib]);

  // Maintenance polling
  useEffect(() => {
    if (settingsTab !== 'maintenance') return;
    const anyRunning = sync.deletedCheckStatus?.running || sync.metaUpdateStatus?.running || sync.faUpgradeStatus?.running;
    if (!anyRunning) return;
    const tick = async () => {
      try {
        if (sync.deletedCheckStatus?.running) {
          const st = await invoke<MaintenanceProgress>("maintenance_deleted_check_status");
          sync.setDeletedCheckStatus(st);
          if (!st.running) { try { const results = await invoke<DeletedPostInfo[]>("maintenance_get_deleted_results"); sync.setDeletedResults(results); } catch { /* ignore */ } lib.loadData(false); }
        }
      } catch { /* ignore */ }
      try { if (sync.metaUpdateStatus?.running) { const st = await invoke<MaintenanceProgress>("maintenance_metadata_update_status"); sync.setMetaUpdateStatus(st); if (!st.running) lib.loadData(false); } } catch { /* ignore */ }
      try { if (sync.faUpgradeStatus?.running) { const st = await invoke<MaintenanceProgress>("maintenance_fa_upgrade_status"); sync.setFaUpgradeStatus(st); if (!st.running) lib.loadData(false); } } catch { /* ignore */ }
    };
    tick();
    const t = setInterval(tick, 1000);
    return () => clearInterval(t);
  }, [settingsTab, sync.deletedCheckStatus?.running, sync.metaUpdateStatus?.running, sync.faUpgradeStatus?.running, lib.loadData]);

  // e621 sync status polling (settings open or sync running)
  useEffect(() => {
    if (!showSettings && !sync.syncStatus?.running) return;
    const tick = async () => {
      try {
        const st = await invoke<SyncStatus>("e621_sync_status");
        sync.setSyncStatus(st);
        const wasRunning = prevSyncRunningRef.current;
        prevSyncRunningRef.current = st.running;
        if (st.running && !wasRunning) lastSyncErrorRef.current = null;
        if (st.last_error && st.last_error !== lastSyncErrorRef.current) {
          lastSyncErrorRef.current = st.last_error;
          toast("e621 sync: " + st.last_error, "error");
        }
        if (!st.last_error) lastSyncErrorRef.current = null;
        if (sync.syncWasRunningRef.current && !st.running) { await lib.loadData(false); }
        sync.syncWasRunningRef.current = st.running;
      } catch { /* ignore */ }
    };
    tick();
    const t = setInterval(tick, 1000);
    return () => clearInterval(t);
  }, [showSettings, sync.syncStatus?.running, lib.loadData, toast]);

  // Trash count refresh
  useEffect(() => { if (showSettings) invoke<number>("get_trash_count").then(setTrashCount).catch(() => {}); }, [showSettings]);

  // Open external URL
  const openExternalUrl = useCallback(async (url: string) => {
    if (!url.startsWith('http://') && !url.startsWith('https://')) {
      console.warn("Not opening non-HTTP URL:", url);
      return;
    }
    try { await openUrl(url); } catch (e) { console.error("Failed to open URL:", url, e); toast("Failed to open link: " + (e instanceof Error ? e.message : String(e)), "error"); }
  }, [toast]);

  const openImageMenu = useCallback((item: LibraryItem, e: React.MouseEvent) => {
    const isVid = VIDEO_EXTENSIONS.includes((item.ext || "").toLowerCase());
    setImageMenu({ x: e.clientX, y: e.clientY, item, isVideo: isVid });
  }, []);

  const closeImageMenu = useCallback(() => setImageMenu(null), []);

  const copyImage = useCallback(async (itemId: number) => {
    setImageMenu(null);
    try {
      await invoke("copy_library_image", { itemId });
      toast("Image copied to clipboard.", "success");
    } catch (e) {
      toast("Failed to copy image: " + (e instanceof Error ? e.message : String(e)), "error");
    }
  }, [toast]);

  const openLibraryFile = useCallback(async (itemId: number) => {
    setImageMenu(null);
    try {
      await invoke("open_library_file", { itemId });
    } catch (e) {
      toast("Failed to open file: " + (e instanceof Error ? e.message : String(e)), "error");
    }
  }, [toast]);

  const revealLibraryFile = useCallback(async (itemId: number) => {
    setImageMenu(null);
    try {
      await invoke("reveal_library_file", { itemId });
    } catch (e) {
      toast("Failed to reveal file: " + (e instanceof Error ? e.message : String(e)), "error");
    }
  }, [toast]);

  const exportItemsAsZip = useCallback(async (itemIds: number[]) => {
    setImageMenu(null);
    const ids = itemIds.length > 0 ? itemIds : Array.from(lib.selectedItemIds);
    if (ids.length === 0 || exportingZip) return;

    const defaultName = ids.length === 1 ? "tailburrow-export.zip" : `tailburrow-export-${ids.length}.zip`;
    const chosen = await saveDialog({
      title: "Export Selected Files as ZIP",
      defaultPath: defaultName,
      filters: [{ name: "ZIP Archive", extensions: ["zip"] }],
    });
    if (!chosen) return;
    const destPath = chosen.toLowerCase().endsWith(".zip") ? chosen : `${chosen}.zip`;

    setExportingZip(true);
    setZipProgress({ current: 0, total: ids.length, filename: "Preparing archive…" });
    try {
      const count = await invoke<number>("export_items_zip", { itemIds: ids, destPath });
      const fileName = destPath.split(/[/\\]/).pop() || destPath;
      toast(`Exported ${count} file${count === 1 ? "" : "s"} to ${fileName}.`, "success");
    } catch (e) {
      toast("ZIP export failed: " + (e instanceof Error ? e.message : String(e)), "error");
    } finally {
      setExportingZip(false);
      setZipProgress(null);
    }
  }, [lib.selectedItemIds, exportingZip, toast]);

  const editItemFromMenu = useCallback((item: LibraryItem) => {
    setImageMenu(null);
    const idx = lib.itemsRef.current.findIndex(i => i.item_id === item.item_id);
    if (idx !== -1) lib.setCurrentIndex(idx);
    setEditingTags([...(item.tags || [])]);
    setEditingSources([...(item.sources || [])]);
    setEditingRating(item.rating || 's');
    setNewTagInput('');
    setNewSourceInput('');
    setShowEditModal(true);
  }, [lib]);

  const trashItemFromMenu = useCallback(async (item: LibraryItem) => {
    setImageMenu(null);
    try {
      await invoke("trash_item", { itemId: item.item_id });
      setTrashCount(prev => prev + 1);
      lib.setSelectedItemIds(prev => {
        if (!prev.has(item.item_id)) return prev;
        const next = new Set(prev);
        next.delete(item.item_id);
        return next;
      });
      lib.setItems(prev => {
        const next = prev.filter(i => i.item_id !== item.item_id);
        lib.itemsRef.current = next;
        return next;
      });
      lib.setCurrentIndex(ci => {
        const len = lib.itemsRef.current.length;
        return len === 0 ? 0 : Math.min(ci, len - 1);
      });
    } catch (e) {
      toast("Failed to move item to trash: " + (e instanceof Error ? e.message : String(e)), "error");
    }
  }, [lib, toast]);

  const handleSyncAll = useCallback(async () => {
    if (syncingAll) return;
    setSyncingAll(true);
    try {
      const result = await sync.syncAll();
      if (result.sources.length === 0) {
        toast("No accounts configured. Add credentials in Settings to sync.", "info");
        return;
      }
      const added = (result.e621?.added ?? 0) + (result.fa?.imported ?? 0) + (result.twitter?.imported ?? 0);
      const details: string[] = [];
      if (result.e621) details.push(`e621: ${result.e621.added} added, ${result.e621.skipped} skipped, ${result.e621.failed} failed`);
      if (result.fa) details.push(`FurAffinity: ${result.fa.imported} added, ${result.fa.upgraded} upgraded`);
      if (result.twitter) details.push(`Twitter: ${result.twitter.imported} added`);
      const prefix = result.errors.length > 0 ? "Sync completed with errors" : "Sync complete";
      const errorSuffix = result.errors.length > 0 ? ` ${result.errors[0]}` : "";
      toast(`${prefix} — ${added} added. ${details.join(" • ")}${errorSuffix}`, result.errors.length > 0 ? "error" : "success");
    } catch (e) {
      toast("Sync failed: " + (e instanceof Error ? e.message : String(e)), "error");
    } finally {
      setSyncingAll(false);
    }
  }, [syncingAll, sync, toast]);

  // Change library root (extended version with more cleanup)
  const changeLibraryRootFull = useCallback(async () => {
    const dir = await openDialog({ directory: true, multiple: false });
    if (!dir || Array.isArray(dir)) return;
    await invoke("set_library_root", { libraryRoot: dir });
    await lib.refreshLibraryRoot();
    comics.resetComics();
    setFeeds([]);
    setFeedPosts({});
    setFeedPaging({});
    setFeedSearchResults([]);
    setFeedSearchQuery('');
    setSelectedFeedId(null);
    setSelectedFeedPost(null);
    setFeedSearchInput('');
    sync.setE621CredInfo({ username: null, has_api_key: false });
    sync.setApiUsername('');
    sync.setApiKey('');
    sync.setCredWarned(false);
    sync.setCredScreenDismissed(false);
    await sync.refreshE621CredInfo();
    await lib.loadData(false);
    try { const cachedPools = await invoke<PoolInfo[]>("load_pools_cache"); if (cachedPools?.length) comics.setPools(cachedPools); } catch { /* no cache for new library */ }
  }, [lib, sync]);

  const unloadLibrary = useCallback(async () => {
    await invoke("clear_library_root");
    lib.setLibraryRoot("");
    lib.setItems([]);
    lib.itemsRef.current = [];
    lib.setCurrentIndex(0);
    lib.setTotalDatabaseItems(0);
    lib.setLibraryDetailOpen(false);
    lib.setCurrentPostPools([]);
    lib.setSelectedItemIds(new Set());
    comics.resetComics();
    setFeeds([]);
    setFeedPosts({});
    setFeedPaging({});
    setFeedSearchResults([]);
    setFeedSearchQuery('');
    setSelectedFeedId(null);
    setSelectedFeedPost(null);
    setFeedDetailOpen(false);
    setFeedSearchInput('');
    setTrashedItems([]);
    setTrashCount(0);
    sync.setE621CredInfo({ username: null, has_api_key: false });
    sync.setApiUsername('');
    sync.setApiKey('');
    sync.setFaCredsSet(false);
    sync.setTwitterCredsSet(false);
    sync.setCredWarned(false);
    sync.setCredScreenDismissed(false);
  }, [lib, sync]);

  const shouldHideAutoscroll = showSettings || showEditModal || showTrashModal || activeTab === 'comics';

  // ─── RENDER ───
  return (
    <div className="h-screen flex flex-col overflow-hidden bg-[#0f0f17] text-white">
      {/* Lock Screen */}
      {(!lock.lockChecked || (lock.isLocked && lock.hasLock)) && (
        <LockScreen
          lockChecked={lock.lockChecked}
          pinInput={lock.pinInput}
          pinError={lock.pinError}
          setPinInput={lock.setPinInput}
          setPinError={lock.setPinError}
          handleUnlock={lock.handleUnlock}
        />
      )}

      {/* Welcome Screen */}
      {lock.lockChecked && !lock.isLocked && !lib.libraryRoot && !lib.initialLoading && (
        <WelcomeScreen changeLibraryRoot={lib.changeLibraryRoot} />
      )}

      {/* Credentials Required Screen */}
      {lock.lockChecked && !lock.isLocked && !lib.initialLoading && lib.libraryRoot && !sync.e621CredInfo.has_api_key && !showSettings && !sync.credScreenDismissed && (
        <CredentialsScreen
          apiUsername={sync.apiUsername}
          apiKey={sync.apiKey}
          verifying={sync.verifyingE621}
          authError={sync.e621AuthError}
          setApiUsername={sync.setApiUsername}
          setApiKey={sync.setApiKey}
          clearAuthError={() => sync.setE621AuthError(null)}
          saveE621Credentials={sync.saveE621Credentials}
          openExternalUrl={openExternalUrl}
          onSkip={() => { sync.setE621AuthError(null); sync.setCredScreenDismissed(true); }}
        />
      )}

      {/* Header */}
      <div className="border-b flex-shrink-0 border-[#1d1b2d] bg-[#161621]">
        <div className="px-3 lg:px-4">
          <div className="flex items-center gap-2 lg:gap-4 py-2">
            <div className="flex gap-1 flex-shrink-0">
              <button onClick={() => setActiveTab('viewer')} title="Library" aria-label="Library" className={`px-2.5 lg:px-3 py-1.5 font-medium border-b-2 transition flex items-center gap-1.5 text-sm ${activeTab === 'viewer' ? 'border-[#967abc] text-[#967abc]' : 'border-transparent text-[#9e98aa] hover:text-white'}`}><Database className="w-4 h-4 lg:w-3.5 lg:h-3.5" /><span className="hidden lg:inline">Library</span></button>
              <button onClick={() => { setActiveTab('feeds'); if (feeds.length > 0 && !selectedFeedId && !feedSearchInput) { const f = feeds[0]; setSelectedFeedId(f.id); if (!feedPosts[f.id] || feedPosts[f.id].length === 0) fetchFeedPosts(f.id, f.query, { reset: true }); } }} title="Discover" aria-label="Discover" className={`px-2.5 lg:px-3 py-1.5 font-medium border-b-2 transition flex items-center gap-1.5 text-sm ${activeTab === 'feeds' ? 'border-[#967abc] text-[#967abc]' : 'border-transparent text-[#9e98aa] hover:text-white'}`}><Rss className="w-4 h-4 lg:w-3.5 lg:h-3.5" /><span className="hidden lg:inline">Discover</span></button>
              <button onClick={() => setActiveTab('comics')} title="Comics" aria-label="Comics" className={`px-2.5 lg:px-3 py-1.5 font-medium border-b-2 transition flex items-center gap-1.5 text-sm ${activeTab === 'comics' ? 'border-[#967abc] text-[#967abc]' : 'border-transparent text-[#9e98aa] hover:text-white'}`}><BookOpen className="w-4 h-4 lg:w-3.5 lg:h-3.5" /><span className="hidden lg:inline">Comics</span></button>
            </div>

            <div className="flex flex-1 items-center gap-2 min-w-0">
              {(activeTab === 'viewer' || activeTab === 'comics') ? (
                <>
                  <div className="flex-1 min-w-[120px] relative">
                    {activeTab === 'comics' ? (
                      <><Search className="absolute left-3 top-2 w-3.5 h-3.5 text-[#4c4b5a]" />
                      <input type="text" placeholder="Search comics by name or pool:12345" value={comics.comicSearchInput} onChange={(e) => comics.setComicSearchInput(e.target.value)}
                        className="w-full pl-9 pr-3 py-1.5 text-sm rounded-xl focus:outline-none bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc] text-white placeholder-[#4c4b5a]" /></>
                    ) : (
                      <div className="w-full relative flex items-center flex-wrap gap-1 min-h-[34px] pl-9 pr-3 py-1 rounded-xl bg-[#1c1b26] border border-[#1d1b2d] focus-within:border-[#967abc] transition-colors">
                        <Search className="absolute left-3 top-1/2 -translate-y-1/2 w-3.5 h-3.5 text-[#4c4b5a] pointer-events-none" />
                        {lib.selectedTags.map(tag => {
                          const isNegative = tag.startsWith('-');
                          const isOr = tag.startsWith('~');
                          const chipClass = isNegative
                            ? 'bg-red-500/20 text-red-400 border-red-500/30'
                            : isOr
                            ? 'bg-sky-500/20 text-sky-300 border-sky-500/30'
                            : 'bg-[#967abc]/25 text-[#967abc] border-[#967abc]/30';
                          return (
                            <span key={tag} className={`flex items-center gap-1 px-2 py-0.5 rounded-full text-xs border cursor-pointer select-none ${chipClass}`}
                              onClick={() => {
                                if (isOr) return;
                                lib.pendingTagSearchRef.current = true;
                                lib.setSelectedTags(prev => prev.map(t => t === tag ? (isNegative ? tag.slice(1) : `-${tag}`) : t));
                              }}>
                              {isNegative && <span className="font-bold mr-0.5">−</span>}
                              {isOr && <span className="font-bold mr-0.5">~</span>}
                              {isNegative || isOr ? tag.slice(1) : tag}
                              <button onClick={(e) => { e.stopPropagation(); lib.pendingTagSearchRef.current = true; lib.toggleTag(tag); }} className="transition-colors"><X className="w-3 h-3" /></button>
                            </span>
                          );
                        })}
                        <div className="flex-1 min-w-[80px] relative">
                          <input
                            type="text"
                            placeholder={lib.selectedTags.length === 0 ? "Search tags, ~or, score:>50, artist:..., has:pool" : ""}
                            title="Operators: -tag, ~tag1 ~tag2 (OR), wildcard*, score:>50, score:10..100, favs:>20, artist:name, species:name, type:video, ext:png, has:pool, pool:123"
                            value={lib.searchTags}
                            onPaste={(e) => {
                              const pasted = e.clipboardData.getData("text");
                              if (/\s/.test(pasted)) {
                                e.preventDefault();
                                const combined = `${lib.searchTags} ${pasted}`.trim();
                                const tokens = combined
                                  .split(/\s+/)
                                  .map((t) => t.trim().toLowerCase())
                                  .filter(Boolean);
                                if (tokens.length > 0) {
                                  lib.pendingTagSearchRef.current = true;
                                  lib.setSelectedTags((prev) => {
                                    const next = [...prev];
                                    for (const tok of tokens) {
                                      if (!next.includes(tok)) next.push(tok);
                                    }
                                    return next;
                                  });
                                }
                                lib.setSearchTags("");
                                lib.setShowSuggestions(false);
                              }
                            }}
                            onChange={(e) => {
                              const val = e.target.value;
                              if (/\s/.test(val)) {
                                const parts = val.split(/\s+/);
                                const endsWithSpace = /\s$/.test(val);
                                const trailing = endsWithSpace ? "" : (parts.pop() ?? "");
                                const committed = parts.map((t) => t.trim().toLowerCase()).filter(Boolean);
                                if (committed.length > 0) {
                                  lib.pendingTagSearchRef.current = true;
                                  lib.setSelectedTags((prev) => {
                                    const next = [...prev];
                                    for (const tok of committed) {
                                      if (!next.includes(tok)) next.push(tok);
                                    }
                                    return next;
                                  });
                                }
                                lib.setSearchTags(trailing);
                                lib.setShowSuggestions(false);
                              }
                              else { lib.setSearchTags(val); if (lib.suggestionTimeoutRef.current) clearTimeout(lib.suggestionTimeoutRef.current); lib.suggestionTimeoutRef.current = setTimeout(() => lib.fetchTagSuggestions(val.trim()), 400); }
                            }}
                            onFocus={() => { if (lib.searchTags.trim().length >= 2) lib.fetchTagSuggestions(lib.searchTags.trim()); }}
                            onBlur={() => { setTimeout(() => lib.setShowSuggestions(false), 200); }}
                            onKeyDown={(e) => {
                              if (lib.showSuggestions && lib.tagSuggestions.length > 0) {
                                if (e.key === 'ArrowDown') { e.preventDefault(); lib.setSelectedSuggestionIndex(prev => Math.min(prev + 1, lib.tagSuggestions.length - 1)); return; }
                                if (e.key === 'ArrowUp') { e.preventDefault(); lib.setSelectedSuggestionIndex(prev => Math.max(prev - 1, -1)); return; }
                                if (e.key === 'Tab' && lib.selectedSuggestionIndex >= 0) { e.preventDefault(); const tag = lib.tagSuggestions[lib.selectedSuggestionIndex].name; if (!lib.selectedTags.includes(tag)) { lib.pendingTagSearchRef.current = true; lib.setSelectedTags(prev => [...prev, tag]); } lib.setSearchTags(''); lib.setShowSuggestions(false); return; }
                              }
                              if (e.key === 'Enter') {
                                e.preventDefault();
                                const raw = lib.selectedSuggestionIndex >= 0 && lib.showSuggestions
                                  ? lib.tagSuggestions[lib.selectedSuggestionIndex].name
                                  : lib.searchTags.trim().toLowerCase();
                                const tokens = raw.split(/\s+/).filter(Boolean);
                                if (tokens.length > 0) {
                                  lib.pendingTagSearchRef.current = true;
                                  lib.setSelectedTags((prev) => {
                                    const next = [...prev];
                                    for (const tok of tokens) {
                                      if (!next.includes(tok)) next.push(tok);
                                    }
                                    return next;
                                  });
                                  lib.setSearchTags('');
                                } else {
                                  lib.setSearchTags(''); lib.setSelectedItemIds(new Set()); lib.setHasMoreItems(true); lib.setLastClickedIndex(null); if (libraryGridRef.current) libraryGridRef.current.scrollTop = 0; lib.loadData(false, { resetView: true });
                                }
                                lib.setShowSuggestions(false);
                              }
                              if (e.key === 'Escape') lib.setShowSuggestions(false);
                              if (e.key === 'Backspace' && lib.searchTags === '' && lib.selectedTags.length > 0) { lib.pendingTagSearchRef.current = true; lib.setSelectedTags(prev => prev.slice(0, -1)); }
                            }}
                            className="w-full bg-transparent text-sm text-white placeholder-[#4c4b5a] focus:outline-none py-0.5" />
                          {lib.showSuggestions && lib.tagSuggestions.length > 0 && (
                            <div className="absolute top-full left-0 mt-1 w-64 max-h-60 overflow-y-auto rounded-xl bg-[#161621] border border-[#1d1b2d] shadow-xl z-50">
                              {lib.tagSuggestions.map((s, i) => {
                                const typeColor = s.tag_type === 'artist' ? 'text-yellow-400' : s.tag_type === 'character' ? 'text-green-400' : s.tag_type === 'species' ? 'text-red-400' : s.tag_type === 'copyright' ? 'text-pink-400' : s.tag_type === 'meta' ? 'text-gray-400' : s.tag_type === 'lore' ? 'text-purple-300' : 'text-blue-300';
                                return (<button key={s.name} onMouseDown={(e) => { e.preventDefault(); if (!lib.selectedTags.includes(s.name)) { lib.pendingTagSearchRef.current = true; lib.setSelectedTags(prev => [...prev, s.name]); } lib.setSearchTags(''); lib.setShowSuggestions(false); }} className={`w-full text-left px-3 py-2 text-sm flex items-center justify-between transition-colors ${i === lib.selectedSuggestionIndex ? 'bg-[#967abc]/20' : 'hover:bg-[#1d1b2d]'}`}><span className={typeColor}>{s.name}</span></button>);
                              })}
                            </div>
                          )}
                        </div>
                      </div>
                    )}
                  </div>
                  {activeTab === 'comics' && (
                    <button
                      type="button"
                      onClick={() => comics.setBookmarkedOnly(!comics.bookmarkedOnly)}
                      title={comics.bookmarkedOnly ? "Showing bookmarked comics only" : "Filter to bookmarked comics"}
                      className={`px-3 py-1.5 rounded-xl text-xs font-medium border flex items-center gap-1.5 flex-shrink-0 transition-colors ${
                        comics.bookmarkedOnly
                          ? "bg-amber-500/20 border-amber-500/50 text-amber-200"
                          : "bg-[#1c1b26] border-[#1d1b2d] text-[#9e98aa] hover:text-white hover:border-[#4c4b5a]"
                      }`}
                    >
                      <Bookmark className={`w-3.5 h-3.5 ${comics.bookmarkedOnly ? "fill-current" : ""}`} />
                      <span className="hidden sm:inline">Bookmarked</span>
                      {comics.bookmarkedCount > 0 && (
                        <span className="font-mono text-[10px] px-1.5 py-0.2 rounded-full bg-black/30">
                          {comics.bookmarkedCount}
                        </span>
                      )}
                    </button>
                  )}
                  {activeTab === 'viewer' && (
                    <>
                      <DarkSelect
                        value={lib.sortOrder}
                        onChange={(v) => lib.setSortOrder(v)}
                        className="px-3 py-1.5 text-sm"
                        options={[
                          { value: "default", label: "Default" },
                          { value: "random", label: "Random" },
                          { value: "score", label: "Score" },
                          { value: "newest", label: "Newest" },
                          { value: "oldest", label: "Oldest" },
                        ]}
                      />
                      <DarkSelect
                        value={lib.filterSource}
                        onChange={(v) => lib.setFilterSource(v)}
                        className="px-3 py-1.5 text-sm"
                        options={[
                          { value: "all", label: "All" },
                          { value: "e621", label: "e621" },
                          { value: "furaffinity", label: "FurAffinity" },
                          { value: "local", label: "Local Import" },
                        ]}
                      />
                    </>
                  )}
                </>
              ) : (
                <div className="flex-1 min-w-[150px] relative">
                  <Search className="absolute left-3 top-2 w-3.5 h-3.5 text-[#4c4b5a]" />
                  <input type="text" placeholder="Search e621 tags..." value={feedSearchInput} onChange={(e) => setFeedSearchInput(e.target.value)}
                    onKeyDown={(e) => { if (e.key === 'Enter' && feedSearchInput.trim()) searchFeedPosts(feedSearchInput); }}
                    className="w-full pl-9 pr-3 py-1.5 text-sm rounded-xl focus:outline-none bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc] text-white placeholder-[#4c4b5a]" />
                </div>
              )}
            </div>
            <button
              onClick={handleSyncAll}
              disabled={syncingAll || !!sync.syncStatus?.running || !!sync.faStatus?.running || !!sync.twitterStatus?.running}
              className="p-1.5 flex-shrink-0 text-[#9e98aa] hover:text-white disabled:opacity-40 disabled:cursor-not-allowed"
              title="Sync all configured accounts"
            >
              {syncingAll ? <Loader2 className="w-4 h-4 animate-spin" /> : <RefreshCw className="w-4 h-4" />}
            </button>
            <button onClick={openImportModal} className="p-1.5 flex-shrink-0 text-[#9e98aa] hover:text-white" title="Import Files"><Upload className="w-4 h-4" /></button>
            <button onClick={() => setShowSettings(true)} className="p-1.5 flex-shrink-0 text-[#9e98aa] hover:text-white" title="Settings"><Settings className="w-4 h-4" /></button>
          </div>
        </div>
      </div>

      {/* Feed Fullscreen Overlay */}
      {feedViewerOverlay && selectedFeedPost && (
        <div
          className={`fixed inset-0 z-50 bg-black ${showHud ? "" : "cursor-none"}`}
          onMouseMove={(e) => {
            const last = feedHudLastMouseRef.current;
            if (last && Math.abs(e.clientX - last.x) < 3 && Math.abs(e.clientY - last.y) < 3) return;
            feedHudLastMouseRef.current = { x: e.clientX, y: e.clientY };
            pokeHud();
          }}
          onMouseDown={pokeHud}
          onWheel={pokeHud}
          onTouchStart={pokeHud}
        >
          <div className="relative w-full h-full">
            <div className={`absolute inset-y-0 left-0 w-1/5 z-10 ${showHud ? "cursor-pointer" : "cursor-none"}`} onClick={goToPrevFeedPost} />
            <div className={`absolute inset-y-0 right-0 w-1/5 z-10 ${showHud ? "cursor-pointer" : "cursor-none"}`} onClick={goToNextFeedPost} />
            <div className="w-full h-full flex items-center justify-center relative">
              {selectedFeedPost.file.ext !== 'webm' && selectedFeedPost.file.ext !== 'mp4' && (
                <div className="absolute inset-0 scale-110 blur-2xl opacity-15" style={{ backgroundImage: `url(${selectedFeedPost.preview.url || selectedFeedPost.sample.url || selectedFeedPost.file.url || ''})`, backgroundSize: 'cover', backgroundPosition: 'center' }} />
              )}
              {selectedFeedPost.file.ext === 'webm' || selectedFeedPost.file.ext === 'mp4' ? (
                feedFullscreenVideoSrc ? (
                <video ref={feedFullscreenVideoRef} key={`${selectedFeedPost.id}-${feedFullscreenVideoSrc}`} src={feedFullscreenVideoSrc} controls={showHud} autoPlay playsInline muted={lock.globalMute || autoMuteVideos}
                  className="w-full h-full object-contain"
                  onLoadedMetadata={(e) => { const vid = e.target as HTMLVideoElement; const shouldMute = lock.globalMute || autoMuteVideos; vid.muted = shouldMute; if (!shouldMute) vid.volume = 1.0; if (savedFeedVideoTimeRef.current > 0) { vid.currentTime = savedFeedVideoTimeRef.current; savedFeedVideoTimeRef.current = 0; } }}
                  onLoadedData={() => setFeedImageLoading(false)} onError={() => setFeedImageLoading(false)}
                  onEnded={(e) => { if (waitForVideoEnd && feedSlideshow) goToNextFeedPost(); else restartVideoCleanly(e.currentTarget); }} />
                ) : (
                  <div className="animate-spin rounded-full h-8 w-8 border-b-2 border-[#967abc]" />
                )
              ) : (
                <img key={selectedFeedPost.id} src={selectedFeedPost.sample.url || selectedFeedPost.file.url || ''} alt=""
                  className={`w-full h-full object-contain transition-opacity duration-200 ${feedFadeIn ? "opacity-100" : "opacity-0"}`}
                  onLoad={() => setFeedImageLoading(false)} referrerPolicy="no-referrer" />
              )}
            </div>
            <div className={`absolute bottom-6 left-1/2 -translate-x-1/2 z-20 transition-all duration-300 ease-out ${showHud ? "opacity-100 translate-y-0" : "opacity-0 translate-y-4 pointer-events-none"}`}
              onMouseEnter={() => { hudHoverRef.current = true; setShowHud(true); }} onMouseLeave={() => { hudHoverRef.current = false; scheduleHudHide(); }}>
              <div className="relative z-20 px-6 py-4 bg-[#12121c]/90 rounded-2xl border border-[#2a283d] shadow-2xl" onClick={(e) => e.stopPropagation()}>
                <div className="flex items-center justify-center gap-1.5">
                  <button onClick={goToPrevFeedPost} className="p-1.5 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded"><ChevronLeft className="w-4 h-4" /></button>
                  <button onClick={() => setFeedSlideshow(!feedSlideshow)} className="p-1.5 bg-[#967abc] hover:bg-[#967abc]/80 rounded">{feedSlideshow ? <Pause className="w-4 h-4" /> : <Play className="w-4 h-4" />}</button>
                  <div className="relative" ref={speedSliderRef}>
                    <button onClick={() => setShowSpeedSlider(prev => !prev)} className="p-1.5 rounded bg-[#1d1b2d] hover:bg-[#4c4b5a] text-xs font-mono text-[#9e98aa] hover:text-white transition-colors">{slideshowSpeed / 1000}s</button>
                    {showSpeedSlider && (
                      <div className="absolute bottom-full left-1/2 -translate-x-1/2 mb-2 flex items-center gap-2 px-3 py-2 rounded-xl bg-gray-900/95 backdrop-blur border border-gray-700/50 shadow-xl animate-in fade-in zoom-in-95 duration-100">
                        <input type="range" min={1} max={15} step={1} value={slideshowSpeed / 1000} onChange={(e) => setSlideshowSpeed(Number(e.target.value) * 1000)} className="w-28 h-1.5 cursor-pointer accent-[#967abc]" />
                        <span className="text-[10px] font-mono text-[#9e98aa] w-6 text-right">{slideshowSpeed / 1000}s</span>
                      </div>
                    )}
                  </div>
                  <button onClick={() => setAutoMuteVideos(v => !v)} className={`p-1.5 rounded ${autoMuteVideos ? 'bg-[#967abc] hover:bg-[#967abc]/80' : 'bg-[#1d1b2d] hover:bg-[#4c4b5a]'}`}>{autoMuteVideos ? <VolumeX className="w-4 h-4" /> : <Volume2 className="w-4 h-4" />}</button>
                  <button onClick={() => setWaitForVideoEnd(v => !v)} className={`p-1.5 rounded ${waitForVideoEnd ? 'bg-[#967abc] hover:bg-[#967abc]/80' : 'bg-[#1d1b2d] hover:bg-[#4c4b5a]'}`}><Clock className="w-4 h-4" /></button>
                  <button onClick={async () => { const isFeedVideo = selectedFeedPost.file.ext === 'webm' || selectedFeedPost.file.ext === 'mp4'; if (isFeedVideo && feedFullscreenVideoRef.current) savedFeedVideoTimeRef.current = feedFullscreenVideoRef.current.currentTime; await document.exitFullscreen(); setFeedViewerOverlay(false); }} className="p-1.5 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded"><Maximize className="w-4 h-4" /></button>
                  <button onClick={() => ensureFavorite(selectedFeedId ?? -1, selectedFeedPost)} disabled={!!feedActionBusy[selectedFeedPost.id]}
                    className={`p-1.5 rounded ${selectedFeedPost.is_favorited ? 'bg-yellow-500 text-yellow-900' : 'bg-[#1d1b2d] hover:bg-[#4c4b5a]'}`}>
                    {feedActionBusy[selectedFeedPost.id] ? <Loader2 className="w-4 h-4 animate-spin" /> : <Star className={`w-4 h-4 ${selectedFeedPost.is_favorited ? 'fill-current' : ''}`} />}
                  </button>
                  <button onClick={goToNextFeedPost} className="p-1.5 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded"><ChevronRight className="w-4 h-4" /></button>
                  <span className="text-xs text-[#4c4b5a] ml-1">{feedPostIndex + 1}/{getCurrentFeedPosts().length}</span>
                </div>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Fullscreen Overlay */}
      <ViewerOverlay
        currentItem={lib.currentItem as { url: string; thumbUrl?: string; ext?: string } | null}
        viewerOverlay={viewerOverlay}
        fadeIn={fadeIn}
        setImageLoading={setImageLoading}
        isVideo={isVideo}
        isSlideshow={isSlideshow}
        setIsSlideshow={setIsSlideshow}
        slideshowSpeed={slideshowSpeed}
        setSlideshowSpeed={setSlideshowSpeed}
        autoMuteVideos={autoMuteVideos}
        setAutoMuteVideos={setAutoMuteVideos}
        waitForVideoEnd={waitForVideoEnd}
        setWaitForVideoEnd={setWaitForVideoEnd}
        globalMute={lock.globalMute}
        showHud={showHud}
        pokeHud={pokeHud}
        scheduleHudHide={scheduleHudHide}
        hudHoverRef={hudHoverRef}
        goToPrev={goToPrev}
        goToNext={goToNext}
        setViewerOverlay={setViewerOverlay}
        currentIndex={lib.currentIndex}
        itemCount={lib.itemCount}
        fullscreenVideoRef={fullscreenVideoRef}
        savedVideoTimeRef={savedVideoTimeRef}
      />

      {/* Library Tab */}
      {activeTab === 'viewer' && (
        <LibraryPanel
          items={lib.items}
          currentIndex={lib.currentIndex}
          currentItem={lib.currentItem}
          itemCount={lib.itemCount}
          gridScrollRef={libraryGridRef}
          initialLoading={lib.initialLoading}
          isSearching={lib.isSearching}
          isLoadingMore={false}
          hasMoreItems={lib.hasMoreItems}
          libraryDetailOpen={lib.libraryDetailOpen}
          libraryDetailWidth={lib.libraryDetailWidth}
          currentPostPools={lib.currentPostPools}
          selectedItemIds={lib.selectedItemIds}
          showBulkTagModal={lib.showBulkTagModal}
          bulkTagInput={lib.bulkTagInput}
          bulkTagMode={lib.bulkTagMode}
          gridColumns={lib.gridColumns}
          fadeIn={fadeIn}
          imageLoading={imageLoading}
          isSlideshow={isSlideshow}
          slideshowSpeed={slideshowSpeed}
          autoMuteVideos={autoMuteVideos}
          waitForVideoEnd={waitForVideoEnd}
          globalMute={lock.globalMute}
          viewerOverlay={viewerOverlay}
          showSpeedSlider={showSpeedSlider}
          setLibraryDetailOpen={lib.setLibraryDetailOpen}
          setSelectedItemIds={lib.setSelectedItemIds}
          setShowBulkTagModal={lib.setShowBulkTagModal}
          setBulkTagInput={lib.setBulkTagInput}
          setBulkTagMode={lib.setBulkTagMode}
          setShowSettings={setShowSettings}
          setImageLoading={setImageLoading}
          setIsSlideshow={setIsSlideshow}
          setSlideshowSpeed={setSlideshowSpeed}
          setAutoMuteVideos={setAutoMuteVideos}
          setWaitForVideoEnd={setWaitForVideoEnd}
          setShowSpeedSlider={setShowSpeedSlider}
          setViewerOverlay={setViewerOverlay}
          setActiveTab={setActiveTab}
          setConfirmModal={setConfirmModal as (v: unknown) => void}
          onImageContextMenu={openImageMenu}
          loadMoreItems={lib.loadMoreItems}
          goToPrev={goToPrev}
          goToNext={goToNext}
          handleItemSelect={lib.handleItemSelect}
          handleGridClick={lib.handleGridClick}
          handleLibraryDetailResize={lib.handleLibraryDetailResize}
          selectAll={lib.selectAll}
          deselectAll={lib.deselectAll}
          openEditModal={openEditModal}
          bulkTrash={lib.bulkTrash}
          exportSelectedZip={() => exportItemsAsZip(Array.from(lib.selectedItemIds))}
          exportingZip={exportingZip}
          zipProgress={zipProgress}
          deleteCurrentItem={deleteCurrentItem}
          openPool={comics.openPool}
          toggleTagAndSearch={lib.toggleTagAndSearch}
          changeLibraryRoot={changeLibraryRootFull}
          detailVideoRef={detailVideoRef}
          fullscreenVideoRef={fullscreenVideoRef}
          savedVideoTimeRef={savedVideoTimeRef}
          speedSliderRef={speedSliderRef}
          openExternalUrl={openExternalUrl}
          isVideo={isVideo}
          safeMode={lock.safeMode}
          onJumpToLocalItem={(targetItemId, targetSourceId) => {
            const idx = lib.items.findIndex((it) => it.item_id === targetItemId);
            if (idx >= 0) {
              lib.handleItemSelect(idx, targetItemId);
            } else {
              // If the related post isn't in the currently paginated slice, filter directly by its e621 post ID
              lib.pendingTagSearchRef.current = true;
              lib.setSelectedTags([`id:${targetSourceId}`]);
              lib.setSearchTags("");
              toast(`Jumping to related post #${targetSourceId}`, "info");
            }
          }}
          toast={toast}
        />
      )}

      {/* Feeds Tab */}
      {activeTab === 'feeds' && (
        <FeedsPanel
          feeds={feeds}
          feedPosts={feedPosts}
          loadingFeeds={loadingFeeds}
          feedPaging={feedPaging}
          selectedFeedId={selectedFeedId}
          feedSearchInput={feedSearchInput}
          feedSearchQuery={feedSearchQuery}
          feedSearchResults={feedSearchResults}
          feedSearchLoading={feedSearchLoading}
          feedSearchLoadingMore={feedSearchLoadingMore}
          feedSearchDone={feedSearchPaging.done}
          feedDetailOpen={feedDetailOpen}
          feedDetailWidth={feedDetailWidth}
          selectedFeedPost={selectedFeedPost}
          feedPostIndex={feedPostIndex}
          feedSlideshow={feedSlideshow}
          feedFadeIn={feedFadeIn}
          feedImageLoading={feedImageLoading}
          feedViewerOverlay={feedViewerOverlay}
          showSpeedSlider={showSpeedSlider}
          feedActionBusy={feedActionBusy}
          gridColumns={lib.gridColumns}
          slideshowSpeed={slideshowSpeed}
          autoMuteVideos={autoMuteVideos}
          waitForVideoEnd={waitForVideoEnd}
          globalMute={lock.globalMute}
          e621CredInfo={sync.e621CredInfo}
          downloadedE621Ids={lib.downloadE621Ids()}
          feedDrag={feedDrag}
          showAddFeedModal={showAddFeedModal}
          newFeedName={newFeedName}
          newFeedQuery={newFeedQuery}
          editingFeedId={editingFeedId}
          setFeedSearchInput={setFeedSearchInput}
          setFeedSearchQuery={setFeedSearchQuery}
          setFeedSearchResults={setFeedSearchResults}
          setSelectedFeedId={setSelectedFeedId}
          setFeedDetailOpen={setFeedDetailOpen}
          setFeedDetailWidth={setFeedDetailWidth}
          setSelectedFeedPost={setSelectedFeedPost}
          setFeedPostIndex={setFeedPostIndex}
          setFeedSlideshow={setFeedSlideshow}
          setFeedFadeIn={setFeedFadeIn}
          setFeedImageLoading={setFeedImageLoading}
          setFeedViewerOverlay={setFeedViewerOverlay}
          setShowSpeedSlider={setShowSpeedSlider}
          setShowAddFeedModal={setShowAddFeedModal}
          setNewFeedName={setNewFeedName}
          setNewFeedQuery={setNewFeedQuery}
          setEditingFeedId={setEditingFeedId}
          setFeedDrag={setFeedDrag}
          setSlideshowSpeed={setSlideshowSpeed}
          setAutoMuteVideos={setAutoMuteVideos}
          setWaitForVideoEnd={setWaitForVideoEnd}
          fetchFeedPosts={fetchFeedPosts}
          searchFeedPosts={searchFeedPosts}
          removeFeed={removeFeed}
          invalidateFeed={invalidateFeed}
          saveFeeds={saveFeeds}
          ensureFavorite={ensureFavorite}
          goToPrevFeedPost={goToPrevFeedPost}
          goToNextFeedPost={goToNextFeedPost}
          openExternalUrl={openExternalUrl}
          feedsContainerRef={feedsContainerRef}
          feedPillRefs={feedPillRefs}
          speedSliderRef={speedSliderRef}
          feedDetailVideoRef={feedDetailVideoRef}
          feedFullscreenVideoRef={feedFullscreenVideoRef}
          savedFeedVideoTimeRef={savedFeedVideoTimeRef}
          feedDragStartRef={feedDragStartRef}
          feedDragRef={feedDragRef}
          feedDragCleanupRef={feedDragCleanupRef as React.MutableRefObject<(() => void) | null>}
          toast={toast}
        />
      )}

      {/* Comics Tab */}
      {activeTab === 'comics' && (
        <ComicsPanel
          activeTab={activeTab}
          selectedPool={comics.selectedPool}
          autoPoolSyncing={!!autoPoolProgress?.running}
          poolPosts={comics.poolPosts}
          poolPostsLoading={comics.poolPostsLoading}
          poolPostsTotal={comics.poolPostsTotal}
          poolPostsLoadingMore={comics.poolPostsLoadingMore}
          filteredPools={comics.filteredPools}
          visiblePools={comics.visiblePools}
          bookmarkedOnly={comics.bookmarkedOnly}
          setBookmarkedOnly={comics.setBookmarkedOnly}
          comicScale={comics.comicScale}
          comicAutoscroll={comics.comicAutoscroll}
          comicAutoscrollSpeed={comics.comicAutoscrollSpeed}
          readingMode={comics.readingMode}
          currentPageIndex={comics.currentPageIndex}
          comicProgress={comics.comicProgress}
          setComicScale={comics.setComicScale}
          setComicAutoscroll={comics.setComicAutoscroll}
          setComicAutoscrollSpeed={comics.setComicAutoscrollSpeed}
          setReadingMode={comics.setReadingMode}
          updateCurrentPage={comics.updateCurrentPage}
          toggleBookmarkPage={comics.toggleBookmarkPage}
          goToPrevComicPage={comics.goToPrevComicPage}
          goToNextComicPage={comics.goToNextComicPage}
          loadMoreComics={comics.loadMoreComics}
          openPool={comics.openPool}
          closePool={comics.closePool}
          loadMorePoolPosts={comics.loadMorePoolPosts}
          comicContainerRef={comics.comicContainerRef}
        />
      )}

      {/* Settings Modal */}
      <SettingsPanel
        toast={toast}
        showSettings={showSettings}
        settingsTab={settingsTab}
        setSettingsTab={setSettingsTab}
        setShowSettings={setShowSettings}
        safeMode={lock.safeMode}
        onStatsSearchTag={(tag) => {
          setActiveTab('viewer');
          lib.pendingTagSearchRef.current = true;
          lib.setSelectedTags(prev => (prev.includes(tag) ? prev : [...prev, tag]));
        }}
        libraryRoot={lib.libraryRoot}
        trashCount={trashCount}
        sortOrder={lib.sortOrder}
        setSortOrder={lib.setSortOrder}
        itemsPerPage={lib.itemsPerPage}
        gridColumns={lib.gridColumns}
        blacklist={blacklist}
        setBlacklist={setBlacklist}
        setGridColumns={lib.setGridColumns}
        changeLibraryRoot={changeLibraryRootFull}
        unloadLibrary={unloadLibrary}
        handlePageSizeChange={lib.handlePageSizeChange}
        loadTrash={loadTrash}
        e621CredInfo={sync.e621CredInfo}
        apiUsername={sync.apiUsername}
        setApiUsername={sync.setApiUsername}
        apiKey={sync.apiKey}
        setApiKey={sync.setApiKey}
        verifyingE621={sync.verifyingE621}
        e621AuthError={sync.e621AuthError}
        setE621AuthError={sync.setE621AuthError}
        isEditingE621={sync.isEditingE621}
        setIsEditingE621={sync.setIsEditingE621}
        faCreds={sync.faCreds}
        setFaCreds={sync.setFaCreds}
        faCredsSet={sync.faCredsSet}
        setFaCredsSet={sync.setFaCredsSet}
        isEditingFA={sync.isEditingFA}
        setIsEditingFA={sync.setIsEditingFA}
        twitterUsername={sync.twitterUsername}
        setTwitterUsername={sync.setTwitterUsername}
        twitterPassword={sync.twitterPassword}
        setTwitterPassword={sync.setTwitterPassword}
        twitterCredsSet={sync.twitterCredsSet}
        setTwitterCredsSet={sync.setTwitterCredsSet}
        isEditingTwitter={sync.isEditingTwitter}
        setIsEditingTwitter={sync.setIsEditingTwitter}
        saveE621Credentials={sync.saveE621Credentials}
        testE621Connection={sync.testE621Connection}
        refreshE621CredInfo={sync.refreshE621CredInfo}
        refreshFaCreds={sync.refreshFaCreds}
        refreshTwitterCreds={sync.refreshTwitterCreds}
        hasLock={lock.hasLock}
        lockNewPin={lock.lockNewPin}
        setLockNewPin={lock.setLockNewPin}
        lockConfirmPin={lock.lockConfirmPin}
        setLockConfirmPin={lock.setLockConfirmPin}
        lockRemovePin={lock.lockRemovePin}
        setLockRemovePin={lock.setLockRemovePin}
        safePinInput={lock.safePinInput}
        setSafePinInput={lock.setSafePinInput}
        handleSetLock={lock.handleSetLock}
        handleRemoveLock={lock.handleRemoveLock}
        syncMaxNew={sync.syncMaxNew}
        setSyncMaxNew={sync.setSyncMaxNew}
        syncFullMode={sync.syncFullMode}
        setSyncFullMode={sync.setSyncFullMode}
        syncStatus={sync.syncStatus}
        faLimit={sync.faLimit}
        setFaLimit={sync.setFaLimit}
        faStatus={sync.faStatus}
        twitterLimit={sync.twitterLimit}
        setTwitterLimit={sync.setTwitterLimit}
        twitterStatus={sync.twitterStatus}
        deletedCheckStatus={sync.deletedCheckStatus}
        metaUpdateStatus={sync.metaUpdateStatus}
        faUpgradeStatus={sync.faUpgradeStatus}
        deletedResults={sync.deletedResults}
        unfavoritingDeleted={sync.unfavoritingDeleted}
        unfavoriteProgress={sync.unfavoriteProgress}
        startSync={sync.startSync}
        cancelSync={sync.cancelSync}
        loadUnavailable={sync.loadUnavailable}
        startFaSync={sync.startFaSync}
        cancelFaSync={sync.cancelFaSync}
        startTwitterSync={sync.startTwitterSync}
        cancelTwitterSync={sync.cancelTwitterSync}
        startDeletedCheck={sync.startDeletedCheck}
        startMetadataUpdate={sync.startMetadataUpdate}
        startFaUpgrade={sync.startFaUpgrade}
        cancelDeletedCheck={sync.cancelDeletedCheck}
        cancelMetadataUpdate={sync.cancelMetadataUpdate}
        cancelFaUpgrade={sync.cancelFaUpgrade}
        unfavoriteDeletedPosts={sync.unfavoriteDeletedPosts}
        thumbBackfillStatus={thumbBackfillProgress}
        setThumbBackfillStatus={setThumbBackfillProgress}
        healthRepairStatus={healthRepairProgress}
        setHealthRepairStatus={setHealthRepairProgress}
        devToolsEnabled={devToolsEnabled}
        setDevToolsEnabled={setDevToolsEnabled}
        debugOverlayEnabled={debugOverlayEnabled}
        setDebugOverlayEnabled={setDebugOverlayEnabled}
        autoCheckUpdates={updater.autoCheckUpdates}
        setAutoCheckUpdates={updater.setAutoCheckUpdates}
        updateInfo={updater.updateInfo}
        checkingUpdate={updater.checkingUpdate}
        downloadingUpdate={updater.downloadingUpdate}
        downloadedUpdate={updater.downloadedUpdate}
        checkForUpdates={updater.checkForUpdates}
        downloadRecommendedUpdate={updater.downloadRecommendedUpdate}
        openExternalUrl={openExternalUrl}
        setConfirmModal={setConfirmModal as (v: unknown) => void}
      />

      {/* Unavailable Modal */}
      {sync.showUnavailable && (
        <div className="fixed inset-0 z-[51] flex items-center justify-center p-4">
          <div className="absolute inset-0 bg-black/60" onClick={() => sync.setShowUnavailable(false)} />
          <div className="relative z-10 w-full max-w-3xl rounded-xl p-5 bg-[#161621] border border-[#1d1b2d]">
            <div className="flex items-center justify-between mb-4">
              <h2 className="text-lg font-semibold">Unavailable favorites</h2>
              <div className="flex items-center gap-2">
                {sync.unavailableList.length > 0 && (
                  <button onClick={sync.clearUnavailable} className="px-3 py-1 rounded-lg text-xs font-medium bg-red-900/50 hover:bg-red-600 text-red-200 hover:text-white transition-colors">Clear</button>
                )}
                <button onClick={() => sync.setShowUnavailable(false)} className="text-[#9e98aa] hover:text-white"><X className="w-5 h-5" /></button>
              </div>
            </div>
            <div className="max-h-[60vh] overflow-y-auto space-y-3">
              {sync.unavailableList.length === 0 ? <div className="text-[#4c4b5a]">No unavailable posts recorded.</div>
                : sync.unavailableList.map((u) => (
                  <div key={`${u.source}:${u.source_id}`} className="rounded-xl p-3 bg-[#0f0f17] border border-[#1d1b2d]">
                    <div className="text-sm text-gray-200"><span className="text-[#9e98aa]">{u.source}</span> #{u.source_id} <span className="text-[#4c4b5a]">• {u.reason} • {u.seen_at}</span></div>
                    <div className="mt-2 text-xs space-y-1">{u.sources.length > 0 ? u.sources.map((s, i) => (<div key={i}><button onClick={() => openExternalUrl(s)} className="underline break-all text-[#967abc]">{s}</button></div>)) : <div className="text-[#4c4b5a]">No source links.</div>}</div>
                  </div>
                ))}
            </div>
          </div>
        </div>
      )}

      {/* Edit Modal */}
      <EditModal
        showEditModal={showEditModal}
        editingRating={editingRating}
        editingSources={editingSources}
        editingTags={editingTags}
        newTagInput={newTagInput}
        newSourceInput={newSourceInput}
        setShowEditModal={setShowEditModal}
        setEditingRating={setEditingRating}
        setEditingSources={setEditingSources}
        setEditingTags={setEditingTags}
        setNewTagInput={setNewTagInput}
        setNewSourceInput={setNewSourceInput}
        saveMetadata={saveMetadata}
      />

      {/* Trash Modal */}
      <TrashModal
        isOpen={showTrashModal}
        onClose={() => setShowTrashModal(false)}
        trashedItems={trashedItems}
        onEmptyTrash={handleEmptyTrash}
        onRestore={handleRestore}
      />

      {/* Bulk Tag Modal */}
      {lib.showBulkTagModal && (
        <div className="fixed inset-0 z-[9998] flex items-center justify-center p-4">
          <div className="absolute inset-0 bg-black/60" onClick={() => lib.setShowBulkTagModal(false)} />
          <div className="relative z-10 w-full max-w-md rounded-xl p-6 shadow-2xl animate-in fade-in zoom-in-95 duration-150 bg-[#161621] border border-[#1d1b2d]">
            <h3 className="text-lg font-bold mb-2">{lib.bulkTagMode === 'add' ? 'Add Tag to' : 'Remove Tag from'} {lib.selectedItemIds.size} Items</h3>
            <p className="text-sm text-[#9e98aa] mb-4">{lib.bulkTagMode === 'add' ? 'This tag will be added to all selected items.' : 'This tag will be removed from all selected items.'}</p>
            <input type="text" placeholder="Enter tag..." value={lib.bulkTagInput}
              onChange={(e) => lib.setBulkTagInput(e.target.value)}
              onKeyDown={(e) => { if (e.key === 'Enter') { if (lib.bulkTagMode === 'add') lib.bulkAddTag(); else lib.bulkRemoveTag(); } }}
              autoFocus className="w-full px-4 py-2.5 rounded-xl mb-4 focus:outline-none bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc] text-white placeholder-[#4c4b5a]" />
            <div className="flex justify-end gap-3">
              <button onClick={() => lib.setShowBulkTagModal(false)} className="px-4 py-2 rounded-xl transition-colors bg-[#1d1b2d] hover:bg-[#4c4b5a]">Cancel</button>
              <button onClick={() => { if (lib.bulkTagMode === 'add') lib.bulkAddTag(); else lib.bulkRemoveTag(); }} disabled={!lib.bulkTagInput.trim()}
                className={`px-4 py-2 rounded-xl font-medium transition-colors disabled:opacity-40 disabled:cursor-not-allowed ${lib.bulkTagMode === 'add' ? 'bg-[#967abc] hover:bg-[#967abc]/80 text-white' : 'bg-red-600 hover:bg-red-700 text-white'}`}>
                {lib.bulkTagMode === 'add' ? 'Add Tag' : 'Remove Tag'}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Import Modal */}
      <ImportModal
        showImportModal={showImportModal}
        importFiles={importFiles}
        importTagInput={importTagInput}
        importTags={importTags}
        importRating={importRating}
        importSourceInput={importSourceInput}
        importSources={importSources}
        importLoading={importLoading}
        setShowImportModal={setShowImportModal}
        setImportFiles={setImportFiles}
        setImportTagInput={setImportTagInput}
        setImportTags={setImportTags}
        setImportRating={setImportRating}
        setImportSourceInput={setImportSourceInput}
        setImportSources={setImportSources}
        selectImportFiles={selectImportFiles}
        handleImport={handleImport}
      />

      {/* Confirm Modal */}
      <ConfirmModal confirmModal={confirmModal} setConfirmModal={setConfirmModal as (v: ConfirmOpts | null) => void} />

      {/* Safe Shutdown & Shortcuts Modals */}
      {isDraggingFiles && (
        <div className="fixed inset-0 z-[9996] pointer-events-none flex items-center justify-center bg-[#0f0f17]/80 backdrop-blur-sm p-6">
          <div className="w-full max-w-lg rounded-2xl border-2 border-dashed border-[#967abc] bg-[#161621]/95 px-8 py-12 text-center shadow-2xl">
            <Upload className="w-12 h-12 text-[#967abc] mx-auto mb-3" />
            <p className="text-lg font-semibold text-white">Drop files to import</p>
            <p className="text-xs text-[#9e98aa] mt-1">
              Supports PNG, JPG, GIF, WebP, AVIF, MP4, WebM, and MOV
            </p>
          </div>
        </div>
      )}
      <SafeShutdownModal
        pendingTasks={pendingCloseTasks}
        shuttingDown={shuttingDown}
        onKeepRunning={() => setPendingCloseTasks(null)}
        onConfirmClose={async () => {
          setShuttingDown(true);
          try {
            await invoke("confirm_safe_shutdown");
          } catch {
            setShuttingDown(false);
          }
        }}
      />
      <ShortcutsModal isOpen={showShortcutsModal} onClose={() => setShowShortcutsModal(false)} />

      <ImageContextMenu
        menu={imageMenu}
        selectedCount={lib.selectedItemIds.size}
        isInSelection={!!imageMenu && lib.selectedItemIds.has(imageMenu.item.item_id)}
        onClose={closeImageMenu}
        onCopy={copyImage}
        onOpenFile={openLibraryFile}
        onRevealFile={revealLibraryFile}
        onEdit={editItemFromMenu}
        onExportZip={exportItemsAsZip}
        onOpenExternalUrl={openExternalUrl}
        onTrash={trashItemFromMenu}
      />

      <DebugOverlay
        enabled={debugOverlayEnabled && !viewerOverlay && !feedViewerOverlay}
        onDisable={async () => {
          setDebugOverlayEnabled(false);
          try { await invoke("set_diagnostics_enabled", { enabled: false }); } catch { /* ignore */ }
        }}
        toast={toast}
      />

      <FooterBar
        activeTab={activeTab}
        selectedPool={comics.selectedPool}
        poolPostsLength={comics.poolPosts.length}
        poolPostsTotal={comics.poolPostsTotal}
        visiblePoolsLength={comics.visiblePools.length}
        filteredPoolsLength={comics.filteredPools.length}
        itemCount={lib.itemCount}
        totalDatabaseItems={lib.totalDatabaseItems}
        trashCount={trashCount}
        updateInfo={updater.updateInfo}
        onOpenUpdates={() => { setSettingsTab("general"); setShowSettings(true); }}
        onOpenShortcuts={() => setShowShortcutsModal(true)}
        onLoadTrash={loadTrash}
      />

      <AutoscrollWidget active={true} autoscroll={autoscroll} setAutoscroll={setAutoscroll} autoscrollSpeed={autoscrollSpeed} setAutoscrollSpeed={setAutoscrollSpeed}
        hidden={shouldHideAutoscroll}
        rightOffset={(activeTab === 'viewer' && lib.libraryDetailOpen && lib.currentItem) ? lib.libraryDetailWidth + 6 : (activeTab === 'feeds' && feedDetailOpen && selectedFeedPost) ? feedDetailWidth + 6 : 0}
      />

      <ToastContainer toasts={toasts} onDismiss={dismissToast} />
      <TaskProgressDock
        tasks={viewerOverlay || feedViewerOverlay ? [] : ([
          exportingZip && zipProgress
            ? {
                id: "zip-export",
                kind: "zip" as const,
                title: "Exporting ZIP",
                current: zipProgress.current,
                total: zipProgress.total,
                detail: zipProgress.filename,
              }
            : null,
          autoPoolProgress?.running
            ? {
                id: "comic-auto-sync",
                kind: "comics" as const,
                title: "Syncing Comics",
                current: autoPoolProgress.current,
                total: autoPoolProgress.total,
                detail: autoPoolProgress.message,
              }
            : null,
          updater.downloadingUpdate && updater.updateDownloadProgress
            ? {
                id: "app-update",
                kind: "update" as const,
                title: "Downloading Update",
                current: updater.updateDownloadProgress.downloaded_bytes,
                total: updater.updateDownloadProgress.total_bytes,
                progressLabel:
                  updater.updateDownloadProgress.total_bytes > 0
                    ? `${(updater.updateDownloadProgress.downloaded_bytes / (1024 * 1024)).toFixed(1)} / ${(updater.updateDownloadProgress.total_bytes / (1024 * 1024)).toFixed(1)} MB`
                    : `${(updater.updateDownloadProgress.downloaded_bytes / (1024 * 1024)).toFixed(1)} MB`,
                detail: updater.updateDownloadProgress.filename,
              }
            : null,
          thumbBackfillProgress?.running
            ? {
                id: "thumb-backfill",
                kind: "thumbs" as const,
                title: "Generating Thumbnails",
                current: thumbBackfillProgress.current,
                total: thumbBackfillProgress.total,
                detail: thumbBackfillProgress.message,
              }
            : null,
          healthRepairProgress?.running
            ? {
                id: "health-repair",
                kind: "update" as const,
                title: "Repairing Library",
                current: healthRepairProgress.current,
                total: healthRepairProgress.total,
                detail: healthRepairProgress.message,
              }
            : null,
        ].filter(Boolean) as ActiveProgressTask[])}
      />
    </div>
  );
}

export default function FavoritesViewer() {
  return (
    <ErrorBoundary>
      <FavoritesViewerInner />
    </ErrorBoundary>
  );
}