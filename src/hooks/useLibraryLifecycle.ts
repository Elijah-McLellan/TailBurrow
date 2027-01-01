/** App bootstrap, settings restore, library switching, and library unloading lifecycle hook. */
import { useEffect, useCallback } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import type { AppConfig, PoolInfo } from "../types";

export function useLibraryLifecycle(opts: {
  lock: {
    setHasLock: (v: boolean) => void;
    setIsLocked: (v: boolean) => void;
    setGlobalMute: (v: boolean) => void;
    setLockChecked: (v: boolean) => void;
    setSafeMode: (v: boolean) => void;
    setIsLockedTrue: () => void;
  };
  lib: {
    setInitialLoading: (v: boolean) => void;
    setLibraryRoot: (v: string) => void;
    setGridColumns: (v: number) => void;
    setSortOrder: (v: string) => void;
    setItemsPerPage: (v: number) => void;
    setLibraryDetailWidth: (v: number) => void;
    loadRequestIdRef: React.MutableRefObject<number>;
    setItems: (v: never[]) => void;
    itemsRef: React.MutableRefObject<unknown[]>;
    setCurrentIndex: (v: number) => void;
    setTotalDatabaseItems: (v: number) => void;
    setLibraryDetailOpen: (v: boolean) => void;
    setCurrentPostPools: (v: PoolInfo[]) => void;
    setSelectedItemIds: (v: Set<number>) => void;
    refreshLibraryRoot: () => Promise<void>;
    loadData: (append: boolean, opts?: { resetView?: boolean }) => Promise<void>;
  };
  feedsState: {
    setFeedDetailWidth: (v: number) => void;
    loadFeeds: () => void;
    resetFeeds: (closeDetail?: boolean) => void;
  };
  sync: {
    setE621CredInfo: (v: { username: string | null; has_api_key: boolean }) => void;
    setApiUsername: (v: string) => void;
    setApiKey: (v: string) => void;
    setFaCredsSet: (v: boolean) => void;
    setFaUsername: (v: string | null) => void;
    setFaTargetUsername: (v: string) => void;
    setTwitterCredsSet: (v: boolean) => void;
    setTwitterUsername: (v: string | null) => void;
    setCredWarned: (v: boolean) => void;
    setCredScreenDismissed: (v: boolean) => void;
    refreshE621CredInfo: () => Promise<void>;
    refreshFaCreds: () => Promise<void>;
    refreshTwitterCreds: () => Promise<void>;
  };
  comics: {
    setPools: (v: PoolInfo[]) => void;
    resetComics: () => void;
  };
  actions: {
    setTrashedItems: (v: never[]) => void;
    setTrashCount: (v: number) => void;
  };
  followedArtists: {
    clearSubscriptions: () => void;
  };
  collectionsState: {
    resetCollections: () => void;
  };
  setBlacklist: (v: string) => void;
  setShowSettings: (v: boolean) => void;
}) {
  const {
    lock,
    lib,
    feedsState,
    sync,
    comics,
    actions,
    followedArtists,
    collectionsState,
    setBlacklist,
    setShowSettings,
  } = opts;

  const restoreLibrarySettings = useCallback(async () => {
    try {
      const settingsJson = await invoke<string>("load_app_settings");
      const saved = JSON.parse(settingsJson || "{}");
      if (saved["grid_columns"]) {
        lib.setGridColumns(Number(saved["grid_columns"]));
        localStorage.setItem("grid_columns", saved["grid_columns"]);
      }
      if (saved["preferred_sort_order"]) {
        lib.setSortOrder(saved["preferred_sort_order"]);
        localStorage.setItem("preferred_sort_order", saved["preferred_sort_order"]);
      }
      if (saved["items_per_page"]) {
        lib.setItemsPerPage(Number(saved["items_per_page"]));
        localStorage.setItem("items_per_page", saved["items_per_page"]);
      }
      if (saved["blacklist_tags"] !== undefined) {
        setBlacklist(saved["blacklist_tags"]);
        localStorage.setItem("blacklist_tags", saved["blacklist_tags"]);
      }
      if (saved["feed_detail_width"]) {
        feedsState.setFeedDetailWidth(Number(saved["feed_detail_width"]));
        localStorage.setItem("feed_detail_width", saved["feed_detail_width"]);
      }
      if (saved["library_detail_width"]) {
        lib.setLibraryDetailWidth(Number(saved["library_detail_width"]));
        localStorage.setItem("library_detail_width", saved["library_detail_width"]);
      }
      if (saved["e621_feeds"]) localStorage.setItem("e621_feeds", saved["e621_feeds"]);
    } catch (e) {
      console.warn("Failed to restore settings from library:", e);
    }
  }, [lib, feedsState, setBlacklist]);

  // Initial app bootstrap
  useEffect(() => {
    let cancelled = false;
    (async () => {
      let locked = false;
      try {
        locked = await invoke<boolean>("has_app_lock");
        lock.setHasLock(locked);
        if (!locked) {
          lock.setIsLocked(false);
          lock.setGlobalMute(false);
        }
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
          await restoreLibrarySettings();
          await invoke("auto_clean_trash").catch(() => {});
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
          } catch {
            console.warn("No pools cache found");
          }
          invoke<number>("get_trash_count", { safeMode: false }).then(actions.setTrashCount).catch(() => {});
        }
      } catch (error) {
        if (!cancelled) console.error("Failed to initialize:", error);
      } finally {
        if (!cancelled) lib.setInitialLoading(false);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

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
    followedArtists.clearSubscriptions();
    collectionsState.resetCollections();
    sync.setE621CredInfo({ username: null, has_api_key: false });
    sync.setApiUsername("");
    sync.setApiKey("");
    sync.setFaCredsSet(false);
    sync.setFaUsername(null);
    sync.setFaTargetUsername("");
    sync.setTwitterCredsSet(false);
    sync.setTwitterUsername(null);
    sync.setCredWarned(false);
    sync.setCredScreenDismissed(false);
    await lib.refreshLibraryRoot();
    await restoreLibrarySettings();
    feedsState.loadFeeds();
    await sync.refreshE621CredInfo();
    await sync.refreshFaCreds();
    await sync.refreshTwitterCreds();
    await invoke("auto_clean_trash").catch(() => {});
    if (!locked) {
      await lib.loadData(false, { resetView: true });
      try {
        const cachedPools = await invoke<PoolInfo[]>("load_pools_cache", { safeMode: false });
        if (cachedPools?.length) comics.setPools(cachedPools);
      } catch {
        /* ignore */
      }
      invoke<number>("get_trash_count", { safeMode: false }).then(actions.setTrashCount).catch(() => {});
    }
  }, [lib, sync, comics, feedsState, actions, lock, followedArtists, collectionsState, restoreLibrarySettings, setShowSettings]);

  const unloadLibrary = useCallback(async () => {
    await invoke("clear_library_root");
    lock.setHasLock(false);
    lock.setSafeMode(false);
    lock.setIsLocked(false);
    lock.setGlobalMute(false);
    lib.loadRequestIdRef.current++;
    lib.setLibraryRoot("");
    lib.setItems([]);
    lib.itemsRef.current = [];
    lib.setCurrentIndex(0);
    lib.setTotalDatabaseItems(0);
    lib.setLibraryDetailOpen(false);
    lib.setCurrentPostPools([]);
    lib.setSelectedItemIds(new Set());
    comics.resetComics();
    feedsState.resetFeeds(true);
    followedArtists.clearSubscriptions();
    collectionsState.resetCollections();
    actions.setTrashedItems([]);
    actions.setTrashCount(0);
    sync.setE621CredInfo({ username: null, has_api_key: false });
    sync.setApiUsername("");
    sync.setApiKey("");
    sync.setFaCredsSet(false);
    sync.setFaUsername(null);
    sync.setFaTargetUsername("");
    sync.setTwitterCredsSet(false);
    sync.setTwitterUsername(null);
    sync.setCredWarned(false);
    sync.setCredScreenDismissed(false);
  }, [lib, sync, comics, feedsState, actions, lock, followedArtists, collectionsState]);

  return { changeLibraryRootFull, unloadLibrary };
}
