/** Root application shell orchestrating Library, Discover (Feeds), Comics, Settings, overlays, and global Tauri events. */
import React, { useState, useEffect, useRef, useCallback } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { Upload } from "lucide-react";
import type {
  AppConfig, E621Post, PoolInfo, SyncStatus, DeletedPostInfo,
  MaintenanceProgress, ZipExportProgress, PoolSyncProgress,
} from "./types";
import { useToast } from "./hooks/useToast";
import { useAppLock } from "./hooks/useAppLock";
import { useLibraryData } from "./hooks/useLibraryData";
import { useSyncState } from "./hooks/useSyncState";
import { useFeedsState } from "./hooks/useFeedsState";
import { useImportFiles } from "./hooks/useImportFiles";
import { useViewerPlayback } from "./hooks/useViewerPlayback";
import { useItemActions } from "./hooks/useItemActions";
import { useKeyboardShortcuts } from "./hooks/useKeyboardShortcuts";
import { useUpdater } from "./hooks/useUpdater";
import { useComicsState } from "./hooks/useComicsState";
import { useFollowedArtists } from "./hooks/useFollowedArtists";

import { ToastContainer } from "./components/ToastContainer";
import { AutoscrollWidget } from "./components/AutoscrollWidget";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { LockScreen } from "./components/LockScreen";
import { WelcomeScreen } from "./components/WelcomeScreen";
import { CredentialsScreen } from "./components/CredentialsScreen";
import { TopNavHeader } from "./components/TopNavHeader";
import { LibraryPanel } from "./components/LibraryPanel";
import { FeedsPanel } from "./components/FeedsPanel";
import { ComicsPanel } from "./components/ComicsPanel";
import { SettingsPanel } from "./components/SettingsPanel";
import { ViewerOverlay } from "./components/ViewerOverlay";
import { FeedViewerOverlay } from "./components/FeedViewerOverlay";
import { UnavailableModal } from "./components/UnavailableModal";
import { BulkTagModal } from "./components/BulkTagModal";
import { EditModal } from "./components/EditModal";
import { ImportModal } from "./components/ImportModal";
import { ConfirmModal } from "./components/ConfirmModal";
import type { ConfirmOpts } from "./components/ConfirmModal";
import { ImageContextMenu } from "./components/ImageContextMenu";
import { TrashModal } from "./components/TrashModal";
import { TaskProgressDock } from "./components/TaskProgressDock";
import type { ActiveProgressTask } from "./components/TaskProgressDock";
import { SafeShutdownModal } from "./components/SafeShutdownModal";
import { ShortcutsModal } from "./components/ShortcutsModal";
import { FooterBar } from "./components/FooterBar";
import { DebugOverlay } from "./components/DebugOverlay";

type SettingsTab = "general" | "credentials" | "security" | "maintenance" | "stats";

function FavoritesViewerInner() {
  const { toasts, toast, dismissToast } = useToast();
  const lock = useAppLock(toast);
  const trashDeltaRef = useRef<((delta: number) => void) | null>(null);
  const handleTrashDelta = useCallback((delta: number) => {
    trashDeltaRef.current?.(delta);
  }, []);
  const lib = useLibraryData(lock.safeMode, toast, handleTrashDelta);
  const sync = useSyncState(lib.loadData, toast, lock.safeMode);

  // Persist settings to backend (debounced so resize drags / typing don't flood disk writes)
  const persistTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const persistSettings = useCallback(() => {
    if (persistTimerRef.current) clearTimeout(persistTimerRef.current);
    persistTimerRef.current = setTimeout(async () => {
      try {
        const settings: Record<string, string> = {};
        const keys = [
          "grid_columns", "preferred_sort_order", "items_per_page",
          "blacklist_tags", "feed_detail_width", "library_detail_width", "e621_feeds",
        ];
        keys.forEach((key) => {
          const val = localStorage.getItem(key);
          if (val !== null) settings[key] = val;
        });
        await invoke("save_app_settings", { json: JSON.stringify(settings) });
      } catch (e) {
        console.warn("Failed to persist settings:", e);
      }
    }, 400);
  }, []);
  useEffect(() => () => { if (persistTimerRef.current) clearTimeout(persistTimerRef.current); }, []);

  // ─── Top-level shell & progress state ───
  const [activeTab, setActiveTab] = useState("viewer");
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("general");
  const [showSettings, setShowSettings] = useState(false);
  const [showShortcutsModal, setShowShortcutsModal] = useState(false);
  const [confirmModal, setConfirmModal] = useState<ConfirmOpts | null>(null);
  const [pendingCloseTasks, setPendingCloseTasks] = useState<string[] | null>(null);
  const [shuttingDown, setShuttingDown] = useState(false);
  const [syncingAll, setSyncingAll] = useState(false);
  const [zipProgress, setZipProgress] = useState<ZipExportProgress | null>(null);
  const [autoPoolProgress, setAutoPoolProgress] = useState<PoolSyncProgress | null>(null);
  const [thumbBackfillProgress, setThumbBackfillProgress] = useState<MaintenanceProgress | null>(null);
  const [healthRepairProgress, setHealthRepairProgress] = useState<MaintenanceProgress | null>(null);
  const [devToolsEnabled, setDevToolsEnabled] = useState(() => localStorage.getItem("dev_tools_enabled") === "true");
  const [debugOverlayEnabled, setDebugOverlayEnabled] = useState(false);
  const [blacklist, setBlacklist] = useState(() => localStorage.getItem("blacklist_tags") || "");

  const libraryGridRef = useRef<HTMLDivElement>(null);
  const prevHealthRepairRunningRef = useRef(false);
  const lastSyncErrorRef = useRef<string | null>(null);
  const prevSyncRunningRef = useRef(false);

  useEffect(() => { localStorage.setItem("blacklist_tags", blacklist); }, [blacklist]);
  useEffect(() => { localStorage.setItem("dev_tools_enabled", String(devToolsEnabled)); }, [devToolsEnabled]);
  useEffect(() => {
    invoke<boolean>("get_diagnostics_enabled").then((v) => setDebugOverlayEnabled(!!v)).catch(() => {});
  }, [lib.libraryRoot]);

  const reloadLibrary = useCallback(async () => { await lib.loadData(false); }, [lib]);

  // ─── Domain hooks ───
  const feedsState = useFeedsState({
    e621CredInfo: sync.e621CredInfo,
    credWarned: sync.credWarned,
    setCredWarned: sync.setCredWarned,
    safeMode: lock.safeMode,
    blacklist,
    persistSettings,
    downloadE621Ids: lib.downloadE621Ids,
    reloadLibrary,
    toast,
  });
  const comics = useComicsState(lib.itemsPerPage, lib.libraryRoot, lock.safeMode, lock.isLocked, toast);
  const followedArtists = useFollowedArtists({
    e621CredInfo: sync.e621CredInfo,
    isLocked: lock.isLocked,
    libraryRoot: lib.libraryRoot,
    onSubscriptionsChanged: feedsState.invalidateSubscriptionFeeds,
    toast,
  });
  const updater = useUpdater(toast);
  const importer = useImportFiles({
    libraryRoot: lib.libraryRoot,
    isLocked: lock.isLocked,
    reloadLibrary,
    toast,
  });
  const playback = useViewerPlayback({
    activeTab,
    items: lib.items,
    itemsRef: lib.itemsRef,
    itemCount: lib.itemCount,
    currentIndex: lib.currentIndex,
    setCurrentIndex: lib.setCurrentIndex,
    currentItem: lib.currentItem,
    hasMoreItems: lib.hasMoreItems,
    hasMoreRef: lib.hasMoreRef,
    loadMoreItems: lib.loadMoreItems,
    libraryDetailOpen: lib.libraryDetailOpen,
    globalMute: lock.globalMute,
    feedViewerOverlay: feedsState.feedViewerOverlay,
    setFeedViewerOverlay: feedsState.setFeedViewerOverlay,
    feedSlideshow: feedsState.feedSlideshow,
    feedPostIndex: feedsState.feedPostIndex,
    setFeedPostIndex: feedsState.setFeedPostIndex,
    selectedFeedPost: feedsState.selectedFeedPost,
    setSelectedFeedPost: feedsState.setSelectedFeedPost,
    setFeedFadeIn: feedsState.setFeedFadeIn,
    getCurrentFeedPosts: feedsState.getCurrentFeedPosts,
  });
  const actions = useItemActions({
    safeMode: lock.safeMode,
    currentItem: lib.currentItem,
    itemsRef: lib.itemsRef,
    setItems: lib.setItems,
    setCurrentIndex: lib.setCurrentIndex,
    selectedItemIds: lib.selectedItemIds,
    setSelectedItemIds: lib.setSelectedItemIds,
    reloadLibrary,
    setConfirmModal,
    setZipProgress,
    toast,
  });
  trashDeltaRef.current = (delta: number) => actions.setTrashCount((prev) => Math.max(0, prev + delta));

  // Pool badges on current item change
  useEffect(() => {
    if (!lib.currentItem || lib.currentItem.source !== "e621") { lib.setCurrentPostPools([]); return; }
    let cancelled = false;
    invoke<PoolInfo[]>("get_post_pools", { sourceId: lib.currentItem.source_id, safeMode: lock.safeMode })
      .then((pools) => { if (!cancelled) lib.setCurrentPostPools(pools); })
      .catch(() => { if (!cancelled) lib.setCurrentPostPools([]); });
    return () => { cancelled = true; };
  }, [lib.currentItem?.item_id, lock.safeMode]);

  // Settings persistence & dark background
  useEffect(() => { try { localStorage.setItem("preferred_sort_order", lib.sortOrder); } catch { /* ignore */ } }, [lib.sortOrder]);
  useEffect(() => { persistSettings(); }, [blacklist, lib.sortOrder, lib.gridColumns, lib.itemsPerPage, feedsState.feedDetailWidth]);
  useEffect(() => {
    document.documentElement.style.backgroundColor = "#0f0f17";
    document.body.style.backgroundColor = "#0f0f17";
    return () => { document.documentElement.style.backgroundColor = ""; document.body.style.backgroundColor = ""; };
  }, []);

  // Reload on tag / sort / source / safeMode changes
  useEffect(() => {
    if (!lib.pendingTagSearchRef.current) return;
    lib.pendingTagSearchRef.current = false;
    lib.setSelectedItemIds(new Set());
    lib.setHasMoreItems(true);
    lib.setLastClickedIndex(null);
    if (libraryGridRef.current) libraryGridRef.current.scrollTop = 0;
    lib.loadData(false, { resetView: true });
  }, [lib.selectedTags, lib.loadData]);

  const firstMountRef = useRef(true);
  useEffect(() => {
    const key = `${lib.sortOrder}|${lib.filterSource}|${lock.safeMode}`;
    if (lib.filterKeyRef.current === key) return;
    lib.filterKeyRef.current = key;
    if (firstMountRef.current) { firstMountRef.current = false; return; }
    if (lock.isLocked || !lib.libraryRoot) return;
    if (!lib.initialLoading) {
      lib.loadRequestIdRef.current++;
      lib.hasMoreRef.current = true;
      lib.setSelectedItemIds(new Set());
      lib.setHasMoreItems(true);
      lib.setLastClickedIndex(null);
      if (libraryGridRef.current) libraryGridRef.current.scrollTop = 0;
      lib.loadData(false, { resetView: true });
      invoke<number>("get_trash_count", { safeMode: lock.safeMode }).then(actions.setTrashCount).catch(() => {});
    }
  }, [lib.sortOrder, lib.filterSource, lock.safeMode, lock.isLocked, lib.libraryRoot]);

  // Clear visible library/discover/comics data immediately on lock so NSFW items can never flash on Safe Mode unlock,
  // and load the library once unlocked with the active safeMode.
  const prevLockedRef = useRef<boolean | null>(null);
  useEffect(() => {
    if (!lock.lockChecked) return;
    const wasLocked = prevLockedRef.current;
    prevLockedRef.current = lock.isLocked;

    if (lock.isLocked) {
      lib.loadRequestIdRef.current++;
      lib.setItems([]);
      lib.itemsRef.current = [];
      lib.setCurrentIndex(0);
      lib.setLibraryDetailOpen(false);
      lib.setCurrentPostPools([]);
      lib.setSelectedItemIds(new Set());
      lib.setTagSuggestions([]);
      lib.setShowSuggestions(false);
      feedsState.clearFeedResults();
      comics.resetComics();
      actions.setTrashedItems([]);
      actions.setTrashCount(0);
      return;
    }

    if (wasLocked === true && lib.libraryRoot) {
      lib.loadRequestIdRef.current++;
      lib.hasMoreRef.current = true;
      lib.setHasMoreItems(true);
      lib.loadData(false, { resetView: true });
      invoke<number>("get_trash_count", { safeMode: lock.safeMode }).then(actions.setTrashCount).catch(() => {});
      invoke<PoolInfo[]>("load_pools_cache", { safeMode: lock.safeMode })
        .then((cached) => { if (Array.isArray(cached)) comics.setPools(cached); })
        .catch(() => {});
    }
  }, [lock.lockChecked, lock.isLocked, lock.safeMode, lib.libraryRoot]);

  // Initial app bootstrap
  useEffect(() => {
    let cancelled = false;
    (async () => {
      let locked = false;
      try {
        locked = await invoke<boolean>("has_app_lock");
        lock.setHasLock(locked);
        if (!locked) { lock.setIsLocked(false); lock.setGlobalMute(false); }
        lock.setLockChecked(true);
      } catch {
        locked = false;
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
            if (saved["feed_detail_width"]) { feedsState.setFeedDetailWidth(Number(saved["feed_detail_width"])); localStorage.setItem("feed_detail_width", saved["feed_detail_width"]); }
            if (saved["library_detail_width"]) { lib.setLibraryDetailWidth(Number(saved["library_detail_width"])); localStorage.setItem("library_detail_width", saved["library_detail_width"]); }
            if (saved["e621_feeds"]) localStorage.setItem("e621_feeds", saved["e621_feeds"]);
          } catch (e) { console.warn("Failed to restore settings from library:", e); }
          await invoke("auto_clean_trash").catch(() => {});
          // Never preload NSFW library items while the lock screen is active
          if (!locked) {
            await lib.loadData(false);
          }
        } else {
          lib.setInitialLoading(false);
        }
        feedsState.loadFeeds();
        await sync.refreshE621CredInfo();
        await sync.refreshFaCreds();
        await sync.refreshTwitterCreds();
        if (!locked && root) {
          try {
            const cachedPools = await invoke<PoolInfo[]>("load_pools_cache", { safeMode: false });
            if (cachedPools && cachedPools.length > 0 && !cancelled) comics.setPools(cachedPools);
          } catch { console.warn("No pools cache found"); }
          invoke<number>("get_trash_count", { safeMode: false }).then(actions.setTrashCount).catch(() => {});
        }
      } catch (error) {
        if (!cancelled) console.error("Failed to initialize:", error);
      } finally {
        if (!cancelled) lib.setInitialLoading(false);
      }
    })();
    return () => { cancelled = true; };
  }, []);

  const safeModeRef = useRef(lock.safeMode);
  safeModeRef.current = lock.safeMode;

  // Backend progress & auto-synced pools events
  useEffect(() => {
    let active = true;
    const unlisteners: (() => void)[] = [];
    const sub = <T,>(event: string, cb: (payload: T) => void) => {
      listen<T>(event, (e) => { if (active) cb(e.payload); })
        .then((fn) => { if (active) unlisteners.push(fn); else fn(); })
        .catch(() => {});
    };

    sub<ZipExportProgress>("zip-export-progress", setZipProgress);
    sub<PoolSyncProgress>("pool-sync-progress", (p) => setAutoPoolProgress(p.running ? p : null));
    sub<PoolInfo[]>("pools-updated", () => {
      invoke<PoolInfo[]>("load_pools_cache", { safeMode: safeModeRef.current })
        .then((p) => { if (active && Array.isArray(p)) { comics.poolsRef.current = p; comics.setPools(p); } })
        .catch(() => {});
    });
    sub<string[]>("app-close-requested", (p) => { if (Array.isArray(p) && p.length > 0) setPendingCloseTasks(p); });
    sub<MaintenanceProgress>("thumb-backfill-progress", setThumbBackfillProgress);
    sub<MaintenanceProgress>("health-repair-progress", (p) => {
      const wasRunning = prevHealthRepairRunningRef.current;
      prevHealthRepairRunningRef.current = p.running;
      setHealthRepairProgress(p);
      if (wasRunning && !p.running) lib.loadData(false);
    });

    return () => { active = false; unlisteners.forEach((fn) => fn()); };
  }, []);

  // Keyboard shortcuts
  const toggleSettings = useCallback((v: boolean | ((prev: boolean) => boolean)) => {
    setShowSettings((prev) => {
      const next = typeof v === "function" ? v(prev) : v;
      if (next && !prev) setSettingsTab("general");
      return next;
    });
  }, []);

  useKeyboardShortcuts({
    isLocked: lock.isLocked, hasCurrentItem: !!lib.currentItem,
    activeTab, viewerOverlay: playback.viewerOverlay, feedViewerOverlay: feedsState.feedViewerOverlay,
    showSettings, showShortcutsModal, showEditModal: actions.showEditModal, showTrashModal: actions.showTrashModal,
    showAddFeedModal: feedsState.showAddFeedModal, showImportModal: importer.showImportModal,
    showBulkTagModal: lib.showBulkTagModal,
    selectedPool: comics.selectedPool, comicReadingMode: comics.readingMode,
    selectedFeedId: feedsState.selectedFeedId, feedDetailOpen: feedsState.feedDetailOpen,
    selectedFeedPost: feedsState.selectedFeedPost,
    libraryDetailOpen: lib.libraryDetailOpen, confirmModal,
    selectedItemIds: lib.selectedItemIds, hasLock: lock.hasLock,
    setShowSettings: toggleSettings, setShowShortcutsModal,
    setShowEditModal: actions.setShowEditModal, setShowTrashModal: actions.setShowTrashModal,
    setShowAddFeedModal: feedsState.setShowAddFeedModal,
    setShowImportModal: importer.setShowImportModal,
    setShowBulkTagModal: lib.setShowBulkTagModal,
    setViewerOverlay: playback.setViewerOverlay, setFeedViewerOverlay: feedsState.setFeedViewerOverlay,
    setConfirmModal: ((v: unknown) => { if (v === null || typeof v === "object") setConfirmModal(v as ConfirmOpts | null); }) as (v: unknown) => void,
    setLibraryDetailOpen: lib.setLibraryDetailOpen,
    setFeedDetailOpen: feedsState.setFeedDetailOpen,
    setSelectedFeedPost: ((v: unknown) => { feedsState.setSelectedFeedPost(v as E621Post | null); }) as (v: unknown) => void,
    setFeedPostIndex: feedsState.setFeedPostIndex,
    setComicScale: comics.setComicScale,
    setAutoMuteVideos: playback.setAutoMuteVideos, setWaitForVideoEnd: playback.setWaitForVideoEnd,
    pokeHud: playback.pokeHud,
    goToPrev: (manual: boolean) => playback.goToPrev(manual),
    goToNext: (manual: boolean) => playback.goToNext(manual),
    openEditModal: actions.openEditModal, closePool: comics.closePool,
    goToPrevComicPage: comics.goToPrevComicPage, goToNextComicPage: comics.goToNextComicPage,
    deselectAll: lib.deselectAll, selectAll: lib.selectAll,
    goToPrevFeedPost: feedsState.goToPrevFeedPost, goToNextFeedPost: feedsState.goToNextFeedPost,
    ensureFavorite: feedsState.ensureFavorite as (feedId: number, post: unknown) => Promise<void>,
    setIsLockedTrue: lock.setIsLockedTrue,
    detailVideoRef: playback.detailVideoRef, fullscreenVideoRef: playback.fullscreenVideoRef,
    feedDetailVideoRef: playback.feedDetailVideoRef, feedFullscreenVideoRef: playback.feedFullscreenVideoRef,
    savedVideoTimeRef: playback.savedVideoTimeRef, savedFeedVideoTimeRef: playback.savedFeedVideoTimeRef,
    isVideo: playback.isVideo,
    selectedFeedPostData: feedsState.selectedFeedPost as unknown as { file: { ext: string } } | null,
  });

  // Maintenance & sync polling (keep active across settings tab switches and modal close)
  useEffect(() => {
    const anyRunning = sync.deletedCheckStatus?.running || sync.metaUpdateStatus?.running || sync.faUpgradeStatus?.running;
    if (!anyRunning) return;
    const tick = async () => {
      try {
        if (sync.deletedCheckStatus?.running) {
          const st = await invoke<MaintenanceProgress>("maintenance_deleted_check_status");
          sync.setDeletedCheckStatus(st);
          if (!st.running) {
            try { sync.setDeletedResults(await invoke<DeletedPostInfo[]>("maintenance_get_deleted_results")); } catch { /* ignore */ }
            lib.loadData(false);
          }
        }
      } catch { /* ignore */ }
      try { if (sync.metaUpdateStatus?.running) { const st = await invoke<MaintenanceProgress>("maintenance_metadata_update_status"); sync.setMetaUpdateStatus(st); if (!st.running) lib.loadData(false); } } catch { /* ignore */ }
      try { if (sync.faUpgradeStatus?.running) { const st = await invoke<MaintenanceProgress>("maintenance_fa_upgrade_status"); sync.setFaUpgradeStatus(st); if (!st.running) lib.loadData(false); } } catch { /* ignore */ }
    };
    tick();
    const t = setInterval(tick, 1000);
    return () => clearInterval(t);
  }, [sync.deletedCheckStatus?.running, sync.metaUpdateStatus?.running, sync.faUpgradeStatus?.running, lib.loadData]);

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
        if (sync.syncWasRunningRef.current && !st.running) await lib.loadData(false);
        sync.syncWasRunningRef.current = st.running;
      } catch { /* ignore */ }
    };
    tick();
    const t = setInterval(tick, 1000);
    return () => clearInterval(t);
  }, [showSettings, sync.syncStatus?.running, lib.loadData, toast]);

  useEffect(() => {
    if (showSettings && !lock.isLocked) {
      invoke<number>("get_trash_count", { safeMode: lock.safeMode }).then(actions.setTrashCount).catch(() => {});
    }
  }, [showSettings, lock.isLocked, lock.safeMode]);

  // ─── Shell-level actions ───
  const openExternalUrl = useCallback(async (url: string) => {
    if (!url.startsWith("http://") && !url.startsWith("https://")) return;
    try { await openUrl(url); } catch (e) { toast("Failed to open link: " + (e instanceof Error ? e.message : String(e)), "error"); }
  }, [toast]);

  const handleSyncAll = useCallback(async () => {
    if (syncingAll) return;
    setSyncingAll(true);
    try {
      const result = await sync.syncAll();
      if (result.sources.length === 0) { toast("No accounts configured. Add credentials in Settings to sync.", "info"); return; }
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

  const changeLibraryRootFull = useCallback(async () => {
    const dir = await openDialog({ directory: true, multiple: false });
    if (!dir || Array.isArray(dir)) return;
    await invoke("set_library_root", { libraryRoot: dir });
    lock.setSafeMode(false);
    const locked = await invoke<boolean>("has_app_lock").catch(() => false);
    lock.setHasLock(locked);
    if (locked) {
      setShowSettings(false);
      lock.setIsLockedTrue();
    } else {
      lock.setIsLocked(false);
      lock.setGlobalMute(false);
    }
    lib.loadRequestIdRef.current++;
    lib.setItems([]);
    lib.itemsRef.current = [];
    lib.setCurrentIndex(0);
    lib.setTotalDatabaseItems(0);
    lib.setLibraryDetailOpen(false);
    lib.setCurrentPostPools([]);
    lib.setSelectedItemIds(new Set());
    actions.setTrashedItems([]);
    actions.setTrashCount(0);
    comics.resetComics();
    feedsState.resetFeeds(false);
    sync.setE621CredInfo({ username: null, has_api_key: false });
    sync.setApiUsername(""); sync.setApiKey("");
    sync.setFaCredsSet(false); sync.setFaUsername(null); sync.setFaTargetUsername("");
    sync.setTwitterCredsSet(false);
    sync.setCredWarned(false); sync.setCredScreenDismissed(false);
    await lib.refreshLibraryRoot();
    try {
      const settingsJson = await invoke<string>("load_app_settings");
      const saved = JSON.parse(settingsJson || "{}");
      if (saved["grid_columns"]) { lib.setGridColumns(Number(saved["grid_columns"])); localStorage.setItem("grid_columns", saved["grid_columns"]); }
      if (saved["preferred_sort_order"]) { lib.setSortOrder(saved["preferred_sort_order"]); localStorage.setItem("preferred_sort_order", saved["preferred_sort_order"]); }
      if (saved["items_per_page"]) { lib.setItemsPerPage(Number(saved["items_per_page"])); localStorage.setItem("items_per_page", saved["items_per_page"]); }
      if (saved["blacklist_tags"] !== undefined) { setBlacklist(saved["blacklist_tags"]); localStorage.setItem("blacklist_tags", saved["blacklist_tags"]); }
      if (saved["feed_detail_width"]) { feedsState.setFeedDetailWidth(Number(saved["feed_detail_width"])); localStorage.setItem("feed_detail_width", saved["feed_detail_width"]); }
      if (saved["library_detail_width"]) { lib.setLibraryDetailWidth(Number(saved["library_detail_width"])); localStorage.setItem("library_detail_width", saved["library_detail_width"]); }
      if (saved["e621_feeds"]) localStorage.setItem("e621_feeds", saved["e621_feeds"]);
    } catch { /* ignore */ }
    feedsState.loadFeeds();
    await sync.refreshE621CredInfo();
    await sync.refreshFaCreds();
    await sync.refreshTwitterCreds();
    await invoke("auto_clean_trash").catch(() => {});
    if (!locked) {
      await lib.loadData(false, { resetView: true });
      try { const cachedPools = await invoke<PoolInfo[]>("load_pools_cache", { safeMode: false }); if (cachedPools?.length) comics.setPools(cachedPools); } catch { /* ignore */ }
      invoke<number>("get_trash_count", { safeMode: false }).then(actions.setTrashCount).catch(() => {});
    }
  }, [lib, sync, comics, feedsState, actions, lock]);

  const unloadLibrary = useCallback(async () => {
    await invoke("clear_library_root");
    lock.setHasLock(false);
    lock.setSafeMode(false);
    lock.setIsLocked(false);
    lock.setGlobalMute(false);
    lib.loadRequestIdRef.current++;
    lib.setLibraryRoot(""); lib.setItems([]); lib.itemsRef.current = [];
    lib.setCurrentIndex(0); lib.setTotalDatabaseItems(0);
    lib.setLibraryDetailOpen(false); lib.setCurrentPostPools([]); lib.setSelectedItemIds(new Set());
    comics.resetComics();
    feedsState.resetFeeds(true);
    followedArtists.clearSubscriptions();
    actions.setTrashedItems([]); actions.setTrashCount(0);
    sync.setE621CredInfo({ username: null, has_api_key: false });
    sync.setApiUsername(""); sync.setApiKey("");
    sync.setFaCredsSet(false); sync.setFaUsername(null); sync.setFaTargetUsername("");
    sync.setTwitterCredsSet(false);
    sync.setCredWarned(false); sync.setCredScreenDismissed(false);
  }, [lib, sync, comics, feedsState, actions, lock]);

  const resetLibrarySearch = useCallback(() => {
    lib.setSearchTags("");
    lib.setSelectedItemIds(new Set());
    lib.setHasMoreItems(true);
    lib.setLastClickedIndex(null);
    if (libraryGridRef.current) libraryGridRef.current.scrollTop = 0;
    lib.loadData(false, { resetView: true });
  }, [lib]);

  const shouldHideAutoscroll = showSettings || actions.showEditModal || actions.showTrashModal || activeTab === "comics";

  const activeDockTasks: ActiveProgressTask[] = playback.viewerOverlay || feedsState.feedViewerOverlay
    ? []
    : ([
        actions.exportingZip && zipProgress
          ? { id: "zip-export", kind: "zip" as const, title: "Exporting ZIP", current: zipProgress.current, total: zipProgress.total, detail: zipProgress.filename }
          : null,
        autoPoolProgress?.running
          ? { id: "comic-auto-sync", kind: "comics" as const, title: "Syncing Comics", current: autoPoolProgress.current, total: autoPoolProgress.total, detail: autoPoolProgress.message }
          : null,
        updater.downloadingUpdate && updater.updateDownloadProgress
          ? {
              id: "app-update", kind: "update" as const, title: "Downloading Update",
              current: updater.updateDownloadProgress.downloaded_bytes,
              total: updater.updateDownloadProgress.total_bytes,
              progressLabel: updater.updateDownloadProgress.total_bytes > 0
                ? `${(updater.updateDownloadProgress.downloaded_bytes / (1024 * 1024)).toFixed(1)} / ${(updater.updateDownloadProgress.total_bytes / (1024 * 1024)).toFixed(1)} MB`
                : `${(updater.updateDownloadProgress.downloaded_bytes / (1024 * 1024)).toFixed(1)} MB`,
              detail: updater.updateDownloadProgress.filename,
            }
          : null,
        thumbBackfillProgress?.running
          ? { id: "thumb-backfill", kind: "thumbs" as const, title: "Generating Thumbnails", current: thumbBackfillProgress.current, total: thumbBackfillProgress.total, detail: thumbBackfillProgress.message }
          : null,
        healthRepairProgress?.running
          ? { id: "health-repair", kind: "update" as const, title: "Repairing Library", current: healthRepairProgress.current, total: healthRepairProgress.total, detail: healthRepairProgress.message }
          : null,
        sync.faStatus?.running
          ? {
              id: "fa-sync",
              kind: "update" as const,
              title: sync.faStatus.needs_user_action
                ? "FurAffinity — Action Needed"
                : (sync.faStatus.total_to_fetch ?? 0) > 0
                ? "Downloading FurAffinity"
                : "Scanning FurAffinity",
              current: (sync.faStatus.total_to_fetch ?? 0) > 0 ? (sync.faStatus.processed ?? 0) : 0,
              total: sync.faStatus.total_to_fetch ?? 0,
              progressLabel:
                (sync.faStatus.total_to_fetch ?? 0) > 0
                  ? undefined
                  : (sync.faStatus.pages_scanned ?? 0) > 0
                  ? `Page ${sync.faStatus.pages_scanned}`
                  : "Starting…",
              detail: sync.faStatus.current_message,
              highlight: !!sync.faStatus.needs_user_action,
              actionLabel: sync.faStatus.needs_user_action ? "Focus FurAffinity Window" : undefined,
              onAction: sync.faStatus.needs_user_action ? sync.focusFaWindow : undefined,
            }
          : null,
      ].filter(Boolean) as ActiveProgressTask[]);

  // ─── RENDER ───
  return (
    <div className="h-screen flex flex-col overflow-hidden bg-[#0f0f17] text-white">
      {(!lock.lockChecked || (lock.isLocked && lock.hasLock)) && (
        <LockScreen
          lockChecked={lock.lockChecked} pinInput={lock.pinInput} pinError={lock.pinError}
          setPinInput={lock.setPinInput} setPinError={lock.setPinError} handleUnlock={lock.handleUnlock}
        />
      )}

      {lock.lockChecked && !lock.isLocked && !lib.libraryRoot && !lib.initialLoading && (
        <WelcomeScreen changeLibraryRoot={changeLibraryRootFull} />
      )}

      {lock.lockChecked && !lock.isLocked && !lib.initialLoading && lib.libraryRoot && !sync.e621CredInfo.has_api_key && !showSettings && !sync.credScreenDismissed && (
        <CredentialsScreen
          apiUsername={sync.apiUsername} apiKey={sync.apiKey}
          verifying={sync.verifyingE621} authError={sync.e621AuthError}
          setApiUsername={sync.setApiUsername} setApiKey={sync.setApiKey}
          clearAuthError={() => sync.setE621AuthError(null)}
          saveE621Credentials={sync.saveE621Credentials} openExternalUrl={openExternalUrl}
          onSkip={() => { sync.setE621AuthError(null); sync.setCredScreenDismissed(true); }}
        />
      )}

      <TopNavHeader
        activeTab={activeTab} setActiveTab={setActiveTab}
        selectedTags={lib.selectedTags} setSelectedTags={lib.setSelectedTags}
        searchTags={lib.searchTags} setSearchTags={lib.setSearchTags}
        pendingTagSearchRef={lib.pendingTagSearchRef} toggleTag={lib.toggleTag}
        showSuggestions={lib.showSuggestions} setShowSuggestions={lib.setShowSuggestions}
        tagSuggestions={lib.tagSuggestions}
        selectedSuggestionIndex={lib.selectedSuggestionIndex} setSelectedSuggestionIndex={lib.setSelectedSuggestionIndex}
        suggestionTimeoutRef={lib.suggestionTimeoutRef} fetchTagSuggestions={lib.fetchTagSuggestions}
        resetLibrarySearch={resetLibrarySearch}
        sortOrder={lib.sortOrder} setSortOrder={lib.setSortOrder}
        filterSource={lib.filterSource} setFilterSource={lib.setFilterSource}
        comicSearchInput={comics.comicSearchInput} setComicSearchInput={comics.setComicSearchInput}
        bookmarkedOnly={comics.bookmarkedOnly} setBookmarkedOnly={comics.setBookmarkedOnly}
        bookmarkedCount={comics.bookmarkedCount}
        feeds={feedsState.feeds} selectedFeedId={feedsState.selectedFeedId} setSelectedFeedId={feedsState.setSelectedFeedId}
        feedPosts={feedsState.feedPosts} feedSearchInput={feedsState.feedSearchInput} setFeedSearchInput={feedsState.setFeedSearchInput}
        fetchFeedPosts={feedsState.fetchFeedPosts} searchFeedPosts={feedsState.searchFeedPosts}
        syncingAll={syncingAll}
        anySyncRunning={!!sync.syncStatus?.running || !!sync.faStatus?.running || !!sync.twitterStatus?.running}
        handleSyncAll={handleSyncAll} openImportModal={importer.openImportModal} openSettings={() => setShowSettings(true)}
      />

      <FeedViewerOverlay
        visible={feedsState.feedViewerOverlay}
        selectedFeedPost={feedsState.selectedFeedPost} selectedFeedId={feedsState.selectedFeedId}
        feedPostIndex={feedsState.feedPostIndex} totalPosts={feedsState.getCurrentFeedPosts().length}
        feedFullscreenVideoSrc={feedsState.feedFullscreenVideoSrc} feedFadeIn={feedsState.feedFadeIn}
        feedSlideshow={feedsState.feedSlideshow} setFeedSlideshow={feedsState.setFeedSlideshow}
        slideshowSpeed={playback.slideshowSpeed} setSlideshowSpeed={playback.setSlideshowSpeed}
        showSpeedSlider={playback.showSpeedSlider} setShowSpeedSlider={playback.setShowSpeedSlider}
        autoMuteVideos={playback.autoMuteVideos} setAutoMuteVideos={playback.setAutoMuteVideos}
        waitForVideoEnd={playback.waitForVideoEnd} setWaitForVideoEnd={playback.setWaitForVideoEnd}
        globalMute={lock.globalMute}
        showHud={playback.showHud} setShowHud={playback.setShowHud}
        pokeHud={playback.pokeHud} scheduleHudHide={playback.scheduleHudHide}
        hudHoverRef={playback.hudHoverRef} feedHudLastMouseRef={playback.feedHudLastMouseRef}
        feedFullscreenVideoRef={playback.feedFullscreenVideoRef} savedFeedVideoTimeRef={playback.savedFeedVideoTimeRef}
        speedSliderRef={playback.speedSliderRef} feedActionBusy={feedsState.feedActionBusy}
        setFeedImageLoading={feedsState.setFeedImageLoading} setFeedViewerOverlay={feedsState.setFeedViewerOverlay}
        ensureFavorite={feedsState.ensureFavorite}
        goToPrevFeedPost={feedsState.goToPrevFeedPost} goToNextFeedPost={feedsState.goToNextFeedPost}
      />

      <ViewerOverlay
        currentItem={lib.currentItem as { url: string; thumbUrl?: string; ext?: string } | null}
        viewerOverlay={playback.viewerOverlay} fadeIn={playback.fadeIn} setImageLoading={playback.setImageLoading}
        isVideo={playback.isVideo} isSlideshow={playback.isSlideshow} setIsSlideshow={playback.setIsSlideshow}
        slideshowSpeed={playback.slideshowSpeed} setSlideshowSpeed={playback.setSlideshowSpeed}
        autoMuteVideos={playback.autoMuteVideos} setAutoMuteVideos={playback.setAutoMuteVideos}
        waitForVideoEnd={playback.waitForVideoEnd} setWaitForVideoEnd={playback.setWaitForVideoEnd}
        globalMute={lock.globalMute} showHud={playback.showHud} pokeHud={playback.pokeHud}
        scheduleHudHide={playback.scheduleHudHide} hudHoverRef={playback.hudHoverRef}
        goToPrev={playback.goToPrev} goToNext={playback.goToNext} setViewerOverlay={playback.setViewerOverlay}
        currentIndex={lib.currentIndex} itemCount={lib.itemCount}
        fullscreenVideoRef={playback.fullscreenVideoRef} savedVideoTimeRef={playback.savedVideoTimeRef}
      />

      {activeTab === "viewer" && (
        <LibraryPanel
          items={lib.items} currentIndex={lib.currentIndex} currentItem={lib.currentItem}
          itemCount={lib.itemCount} gridScrollRef={libraryGridRef}
          initialLoading={lib.initialLoading} isSearching={lib.isSearching} isLoadingMore={lib.isLoadingMore}
          hasMoreItems={lib.hasMoreItems} libraryDetailOpen={lib.libraryDetailOpen}
          libraryDetailWidth={lib.libraryDetailWidth} currentPostPools={lib.currentPostPools}
          selectedItemIds={lib.selectedItemIds} showBulkTagModal={lib.showBulkTagModal}
          bulkTagInput={lib.bulkTagInput} bulkTagMode={lib.bulkTagMode}
          gridColumns={lib.gridColumns} fadeIn={playback.fadeIn} imageLoading={playback.imageLoading}
          isSlideshow={playback.isSlideshow} slideshowSpeed={playback.slideshowSpeed}
          autoMuteVideos={playback.autoMuteVideos} waitForVideoEnd={playback.waitForVideoEnd}
          globalMute={lock.globalMute} viewerOverlay={playback.viewerOverlay} showSpeedSlider={playback.showSpeedSlider}
          setLibraryDetailOpen={lib.setLibraryDetailOpen} setSelectedItemIds={lib.setSelectedItemIds}
          setShowBulkTagModal={lib.setShowBulkTagModal} setBulkTagInput={lib.setBulkTagInput}
          setBulkTagMode={lib.setBulkTagMode} setShowSettings={setShowSettings}
          setImageLoading={playback.setImageLoading} setIsSlideshow={playback.setIsSlideshow}
          setSlideshowSpeed={playback.setSlideshowSpeed} setAutoMuteVideos={playback.setAutoMuteVideos}
          setWaitForVideoEnd={playback.setWaitForVideoEnd} setShowSpeedSlider={playback.setShowSpeedSlider}
          setViewerOverlay={playback.setViewerOverlay} setActiveTab={setActiveTab}
          setConfirmModal={setConfirmModal as (v: unknown) => void}
          onImageContextMenu={actions.openImageMenu} loadMoreItems={lib.loadMoreItems}
          goToPrev={playback.goToPrev} goToNext={playback.goToNext}
          handleItemSelect={lib.handleItemSelect} handleGridClick={lib.handleGridClick}
          handleLibraryDetailResize={lib.handleLibraryDetailResize}
          selectAll={lib.selectAll} deselectAll={lib.deselectAll}
          openEditModal={actions.openEditModal} bulkTrash={lib.bulkTrash}
          exportSelectedZip={() => actions.exportItemsAsZip(Array.from(lib.selectedItemIds))}
          exportingZip={actions.exportingZip} zipProgress={zipProgress}
          deleteCurrentItem={actions.deleteCurrentItem} openPool={comics.openPool}
          toggleTagAndSearch={lib.toggleTagAndSearch}
          detailVideoRef={playback.detailVideoRef} fullscreenVideoRef={playback.fullscreenVideoRef}
          savedVideoTimeRef={playback.savedVideoTimeRef} speedSliderRef={playback.speedSliderRef}
          openExternalUrl={openExternalUrl} isVideo={playback.isVideo} safeMode={lock.safeMode}
          isFollowedArtist={followedArtists.isFollowed}
          busyFollowArtists={followedArtists.busyArtists}
          onToggleFollowArtist={followedArtists.toggleFollowArtist}
          onJumpToLocalItem={(targetItemId, targetSourceId) => {
            const idx = lib.items.findIndex((it) => it.item_id === targetItemId);
            if (idx >= 0) lib.handleItemSelect(idx, targetItemId);
            else {
              lib.pendingTagSearchRef.current = true;
              lib.setSelectedTags([`id:${targetSourceId}`]);
              lib.setSearchTags("");
              toast(`Jumping to related post #${targetSourceId}`, "info");
            }
          }}
          toast={toast}
        />
      )}

      {activeTab === "feeds" && (
        <FeedsPanel
          feeds={feedsState.feeds} feedPosts={feedsState.feedPosts}
          loadingFeeds={feedsState.loadingFeeds} feedPaging={feedsState.feedPaging}
          selectedFeedId={feedsState.selectedFeedId}
          feedSearchInput={feedsState.feedSearchInput} feedSearchQuery={feedsState.feedSearchQuery}
          feedSearchResults={feedsState.feedSearchResults}
          feedSearchLoading={feedsState.feedSearchLoading}
          feedSearchLoadingMore={feedsState.feedSearchLoadingMore}
          feedSearchDone={feedsState.feedSearchPaging.done}
          feedDetailOpen={feedsState.feedDetailOpen} feedDetailWidth={feedsState.feedDetailWidth}
          selectedFeedPost={feedsState.selectedFeedPost} feedPostIndex={feedsState.feedPostIndex}
          feedSlideshow={feedsState.feedSlideshow} feedFadeIn={feedsState.feedFadeIn}
          feedImageLoading={feedsState.feedImageLoading} feedViewerOverlay={feedsState.feedViewerOverlay}
          showSpeedSlider={playback.showSpeedSlider} feedActionBusy={feedsState.feedActionBusy}
          gridColumns={lib.gridColumns} slideshowSpeed={playback.slideshowSpeed}
          autoMuteVideos={playback.autoMuteVideos} waitForVideoEnd={playback.waitForVideoEnd}
          globalMute={lock.globalMute} e621CredInfo={sync.e621CredInfo}
          downloadedE621Ids={lib.downloadE621Ids()}
          feedDrag={feedsState.feedDrag} showAddFeedModal={feedsState.showAddFeedModal}
          newFeedName={feedsState.newFeedName} newFeedQuery={feedsState.newFeedQuery}
          editingFeedId={feedsState.editingFeedId}
          setFeedSearchInput={feedsState.setFeedSearchInput} setFeedSearchQuery={feedsState.setFeedSearchQuery}
          setFeedSearchResults={feedsState.setFeedSearchResults} setSelectedFeedId={feedsState.setSelectedFeedId}
          setFeedDetailOpen={feedsState.setFeedDetailOpen} setFeedDetailWidth={feedsState.setFeedDetailWidth}
          setSelectedFeedPost={feedsState.setSelectedFeedPost} setFeedPostIndex={feedsState.setFeedPostIndex}
          setFeedSlideshow={feedsState.setFeedSlideshow} setFeedFadeIn={feedsState.setFeedFadeIn}
          setFeedImageLoading={feedsState.setFeedImageLoading} setFeedViewerOverlay={feedsState.setFeedViewerOverlay}
          setShowSpeedSlider={playback.setShowSpeedSlider} setShowAddFeedModal={feedsState.setShowAddFeedModal}
          setNewFeedName={feedsState.setNewFeedName} setNewFeedQuery={feedsState.setNewFeedQuery}
          setEditingFeedId={feedsState.setEditingFeedId} setFeedDrag={feedsState.setFeedDrag}
          setSlideshowSpeed={playback.setSlideshowSpeed} setAutoMuteVideos={playback.setAutoMuteVideos}
          setWaitForVideoEnd={playback.setWaitForVideoEnd}
          fetchFeedPosts={feedsState.fetchFeedPosts} searchFeedPosts={feedsState.searchFeedPosts}
          removeFeed={feedsState.removeFeed} invalidateFeed={feedsState.invalidateFeed}
          saveFeeds={feedsState.saveFeeds} ensureFavorite={feedsState.ensureFavorite}
          goToPrevFeedPost={feedsState.goToPrevFeedPost} goToNextFeedPost={feedsState.goToNextFeedPost}
          openExternalUrl={openExternalUrl}
          feedsContainerRef={feedsState.feedsContainerRef} feedPillRefs={feedsState.feedPillRefs}
          speedSliderRef={playback.speedSliderRef} feedDetailVideoRef={playback.feedDetailVideoRef}
          feedFullscreenVideoRef={playback.feedFullscreenVideoRef} savedFeedVideoTimeRef={playback.savedFeedVideoTimeRef}
          feedDragStartRef={feedsState.feedDragStartRef} feedDragRef={feedsState.feedDragRef}
          feedDragCleanupRef={feedsState.feedDragCleanupRef as React.MutableRefObject<(() => void) | null>}
          toast={toast}
          isFollowedArtist={followedArtists.isFollowed}
          busyFollowArtists={followedArtists.busyArtists}
          onToggleFollowArtist={followedArtists.toggleFollowArtist}
          followedArtistCount={followedArtists.artistCount}
        />
      )}

      {activeTab === "comics" && (
        <ComicsPanel
          activeTab={activeTab} selectedPool={comics.selectedPool}
          autoPoolSyncing={!!autoPoolProgress?.running}
          poolPosts={comics.poolPosts} poolPostsLoading={comics.poolPostsLoading}
          poolPostsTotal={comics.poolPostsTotal} poolPostsLoadingMore={comics.poolPostsLoadingMore}
          filteredPools={comics.filteredPools} visiblePools={comics.visiblePools}
          bookmarkedOnly={comics.bookmarkedOnly} setBookmarkedOnly={comics.setBookmarkedOnly}
          comicScale={comics.comicScale} comicAutoscroll={comics.comicAutoscroll}
          comicAutoscrollSpeed={comics.comicAutoscrollSpeed} readingMode={comics.readingMode}
          currentPageIndex={comics.currentPageIndex} comicProgress={comics.comicProgress}
          setComicScale={comics.setComicScale} setComicAutoscroll={comics.setComicAutoscroll}
          setComicAutoscrollSpeed={comics.setComicAutoscrollSpeed} setReadingMode={comics.setReadingMode}
          updateCurrentPage={comics.updateCurrentPage} toggleBookmarkPage={comics.toggleBookmarkPage}
          goToPrevComicPage={comics.goToPrevComicPage} goToNextComicPage={comics.goToNextComicPage}
          loadMoreComics={comics.loadMoreComics} openPool={comics.openPool}
          closePool={comics.closePool} loadMorePoolPosts={comics.loadMorePoolPosts}
          comicContainerRef={comics.comicContainerRef}
        />
      )}

      <SettingsPanel
        toast={toast} showSettings={showSettings} settingsTab={settingsTab}
        setSettingsTab={setSettingsTab} setShowSettings={setShowSettings} safeMode={lock.safeMode}
        isFollowedArtist={followedArtists.isFollowed}
        onStatsSearchTag={(tag) => {
          setActiveTab("viewer");
          lib.pendingTagSearchRef.current = true;
          lib.setSelectedTags((prev) => (prev.includes(tag) ? prev : [...prev, tag]));
        }}
        libraryRoot={lib.libraryRoot} trashCount={actions.trashCount}
        sortOrder={lib.sortOrder} setSortOrder={lib.setSortOrder}
        itemsPerPage={lib.itemsPerPage} gridColumns={lib.gridColumns}
        blacklist={blacklist} setBlacklist={setBlacklist} setGridColumns={lib.setGridColumns}
        changeLibraryRoot={changeLibraryRootFull} unloadLibrary={unloadLibrary}
        handlePageSizeChange={lib.handlePageSizeChange} loadTrash={actions.loadTrash}
        e621CredInfo={sync.e621CredInfo} apiUsername={sync.apiUsername} setApiUsername={sync.setApiUsername}
        apiKey={sync.apiKey} setApiKey={sync.setApiKey} verifyingE621={sync.verifyingE621}
        e621AuthError={sync.e621AuthError} setE621AuthError={sync.setE621AuthError}
        isEditingE621={sync.isEditingE621} setIsEditingE621={sync.setIsEditingE621}
        faCreds={sync.faCreds} setFaCreds={sync.setFaCreds} faCredsSet={sync.faCredsSet}
        setFaCredsSet={sync.setFaCredsSet} faUsername={sync.faUsername}
        faTargetUsername={sync.faTargetUsername} setFaTargetUsername={sync.setFaTargetUsername}
        faLoggingIn={sync.faLoggingIn} isEditingFA={sync.isEditingFA} setIsEditingFA={sync.setIsEditingFA}
        openFaLoginWindow={sync.openFaLoginWindow} saveFaTargetUsername={sync.saveFaTargetUsername}
        focusFaWindow={sync.focusFaWindow} faFullMode={sync.faFullMode} setFaFullMode={sync.setFaFullMode}
        twitterUsername={sync.twitterUsername} setTwitterUsername={sync.setTwitterUsername}
        twitterPassword={sync.twitterPassword} setTwitterPassword={sync.setTwitterPassword}
        twitterCredsSet={sync.twitterCredsSet} setTwitterCredsSet={sync.setTwitterCredsSet}
        isEditingTwitter={sync.isEditingTwitter} setIsEditingTwitter={sync.setIsEditingTwitter}
        saveE621Credentials={sync.saveE621Credentials} testE621Connection={sync.testE621Connection}
        refreshE621CredInfo={sync.refreshE621CredInfo} refreshFaCreds={sync.refreshFaCreds}
        refreshTwitterCreds={sync.refreshTwitterCreds}
        hasLock={lock.hasLock} lockNewPin={lock.lockNewPin} setLockNewPin={lock.setLockNewPin}
        lockConfirmPin={lock.lockConfirmPin} setLockConfirmPin={lock.setLockConfirmPin}
        lockRemovePin={lock.lockRemovePin} setLockRemovePin={lock.setLockRemovePin}
        safePinInput={lock.safePinInput} setSafePinInput={lock.setSafePinInput}
        handleSetLock={lock.handleSetLock} handleRemoveLock={lock.handleRemoveLock}
        syncMaxNew={sync.syncMaxNew} setSyncMaxNew={sync.setSyncMaxNew}
        syncFullMode={sync.syncFullMode} setSyncFullMode={sync.setSyncFullMode}
        syncStatus={sync.syncStatus} faLimit={sync.faLimit} setFaLimit={sync.setFaLimit}
        faStatus={sync.faStatus} twitterLimit={sync.twitterLimit} setTwitterLimit={sync.setTwitterLimit}
        twitterStatus={sync.twitterStatus} deletedCheckStatus={sync.deletedCheckStatus}
        metaUpdateStatus={sync.metaUpdateStatus} faUpgradeStatus={sync.faUpgradeStatus}
        deletedResults={sync.deletedResults} unfavoritingDeleted={sync.unfavoritingDeleted}
        unfavoriteProgress={sync.unfavoriteProgress}
        startSync={sync.startSync} cancelSync={sync.cancelSync} loadUnavailable={sync.loadUnavailable}
        startFaSync={sync.startFaSync} cancelFaSync={sync.cancelFaSync}
        startTwitterSync={sync.startTwitterSync} cancelTwitterSync={sync.cancelTwitterSync}
        startDeletedCheck={sync.startDeletedCheck} startMetadataUpdate={sync.startMetadataUpdate}
        startFaUpgrade={sync.startFaUpgrade} cancelDeletedCheck={sync.cancelDeletedCheck}
        cancelMetadataUpdate={sync.cancelMetadataUpdate} cancelFaUpgrade={sync.cancelFaUpgrade}
        unfavoriteDeletedPosts={sync.unfavoriteDeletedPosts}
        thumbBackfillStatus={thumbBackfillProgress} setThumbBackfillStatus={setThumbBackfillProgress}
        healthRepairStatus={healthRepairProgress} setHealthRepairStatus={setHealthRepairProgress}
        devToolsEnabled={devToolsEnabled} setDevToolsEnabled={setDevToolsEnabled}
        debugOverlayEnabled={debugOverlayEnabled} setDebugOverlayEnabled={setDebugOverlayEnabled}
        autoCheckUpdates={updater.autoCheckUpdates} setAutoCheckUpdates={updater.setAutoCheckUpdates}
        updateInfo={updater.updateInfo} checkingUpdate={updater.checkingUpdate}
        downloadingUpdate={updater.downloadingUpdate} downloadedUpdate={updater.downloadedUpdate}
        checkForUpdates={updater.checkForUpdates} downloadRecommendedUpdate={updater.downloadRecommendedUpdate}
        openExternalUrl={openExternalUrl} setConfirmModal={setConfirmModal as (v: unknown) => void}
      />

      <UnavailableModal
        open={sync.showUnavailable} onClose={() => sync.setShowUnavailable(false)}
        unavailableList={sync.unavailableList} onClear={sync.clearUnavailable}
        openExternalUrl={openExternalUrl}
      />

      <EditModal
        showEditModal={actions.showEditModal} editingRating={actions.editingRating}
        editingSources={actions.editingSources} editingTags={actions.editingTags}
        newTagInput={actions.newTagInput} newSourceInput={actions.newSourceInput}
        setShowEditModal={actions.setShowEditModal} setEditingRating={actions.setEditingRating}
        setEditingSources={actions.setEditingSources} setEditingTags={actions.setEditingTags}
        setNewTagInput={actions.setNewTagInput} setNewSourceInput={actions.setNewSourceInput}
        saveMetadata={actions.saveMetadata}
      />

      <TrashModal
        isOpen={actions.showTrashModal} onClose={() => actions.setShowTrashModal(false)}
        trashedItems={actions.trashedItems} onEmptyTrash={actions.handleEmptyTrash} onRestore={actions.handleRestore}
      />

      <BulkTagModal
        open={lib.showBulkTagModal} mode={lib.bulkTagMode}
        selectedCount={lib.selectedItemIds.size} tagInput={lib.bulkTagInput} setTagInput={lib.setBulkTagInput}
        onClose={() => lib.setShowBulkTagModal(false)}
        onConfirm={() => { if (lib.bulkTagMode === "add") lib.bulkAddTag(); else lib.bulkRemoveTag(); }}
      />

      <ImportModal
        showImportModal={importer.showImportModal} importFiles={importer.importFiles}
        importTagInput={importer.importTagInput} importTags={importer.importTags}
        importRating={importer.importRating} importSourceInput={importer.importSourceInput}
        importSources={importer.importSources} importLoading={importer.importLoading}
        setShowImportModal={importer.setShowImportModal} setImportFiles={importer.setImportFiles}
        setImportTagInput={importer.setImportTagInput} setImportTags={importer.setImportTags}
        setImportRating={importer.setImportRating} setImportSourceInput={importer.setImportSourceInput}
        setImportSources={importer.setImportSources}
        selectImportFiles={importer.selectImportFiles} handleImport={importer.handleImport}
      />

      <ConfirmModal confirmModal={confirmModal} setConfirmModal={setConfirmModal as (v: ConfirmOpts | null) => void} />

      {importer.isDraggingFiles && (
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
        pendingTasks={pendingCloseTasks} shuttingDown={shuttingDown}
        onKeepRunning={() => setPendingCloseTasks(null)}
        onConfirmClose={async () => {
          setShuttingDown(true);
          try { await invoke("confirm_safe_shutdown"); } catch { setShuttingDown(false); }
        }}
      />
      <ShortcutsModal isOpen={showShortcutsModal} onClose={() => setShowShortcutsModal(false)} />

      <ImageContextMenu
        menu={actions.imageMenu} selectedCount={lib.selectedItemIds.size}
        isInSelection={!!actions.imageMenu && lib.selectedItemIds.has(actions.imageMenu.item.item_id)}
        onClose={actions.closeImageMenu} onCopy={actions.copyImage}
        onOpenFile={actions.openLibraryFile} onRevealFile={actions.revealLibraryFile}
        onEdit={actions.editItemFromMenu} onExportZip={actions.exportItemsAsZip}
        onOpenExternalUrl={openExternalUrl} onTrash={actions.trashItemFromMenu}
      />

      <DebugOverlay
        enabled={debugOverlayEnabled && !lock.isLocked && !playback.viewerOverlay && !feedsState.feedViewerOverlay}
        safeMode={lock.safeMode}
        onDisable={async () => {
          setDebugOverlayEnabled(false);
          try { await invoke("set_diagnostics_enabled", { enabled: false }); } catch { /* ignore */ }
        }}
        toast={toast}
      />

      <FooterBar
        activeTab={activeTab} selectedPool={comics.selectedPool}
        poolPostsLength={comics.poolPosts.length} poolPostsTotal={comics.poolPostsTotal}
        visiblePoolsLength={comics.visiblePools.length} filteredPoolsLength={comics.filteredPools.length}
        itemCount={lib.itemCount} totalDatabaseItems={lib.totalDatabaseItems}
        trashCount={actions.trashCount} updateInfo={updater.updateInfo}
        onOpenUpdates={() => { setSettingsTab("general"); setShowSettings(true); }}
        onOpenShortcuts={() => setShowShortcutsModal(true)}
        onLoadTrash={actions.loadTrash}
      />

      <AutoscrollWidget
        active={true} autoscroll={playback.autoscroll} setAutoscroll={playback.setAutoscroll}
        autoscrollSpeed={playback.autoscrollSpeed} setAutoscrollSpeed={playback.setAutoscrollSpeed}
        hidden={shouldHideAutoscroll}
        rightOffset={
          activeTab === "viewer" && lib.libraryDetailOpen && lib.currentItem
            ? lib.libraryDetailWidth + 6
            : activeTab === "feeds" && feedsState.feedDetailOpen && feedsState.selectedFeedPost
            ? feedsState.feedDetailWidth + 6
            : 0
        }
      />

      <ToastContainer toasts={toasts} onDismiss={dismissToast} />
      <TaskProgressDock tasks={activeDockTasks} />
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
