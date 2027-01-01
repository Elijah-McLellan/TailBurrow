/** Local Collections (albums/playlists) and Saved Searches state hook backed by SQLite. */
import { useState, useEffect, useCallback } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { CollectionDto, SavedSearchDto } from "../types";

const BAR_VISIBLE_KEY = "tailburrow_collections_bar_open";

export function useCollectionsState(opts: {
  libraryRoot: string;
  safeMode: boolean;
  isLocked: boolean;
  currentItemId: number | null;
  toast: (msg: string, type?: "info" | "error" | "success") => void;
}) {
  const { libraryRoot, safeMode, isLocked, currentItemId, toast } = opts;

  const [collections, setCollections] = useState<CollectionDto[]>([]);
  const [savedSearches, setSavedSearches] = useState<SavedSearchDto[]>([]);
  const [currentItemCollectionIds, setCurrentItemCollectionIds] = useState<number[]>([]);
  const [barOpen, setBarOpen] = useState<boolean>(() => {
    const saved = localStorage.getItem(BAR_VISIBLE_KEY);
    return saved === null ? true : saved === "true";
  });
  const [pickerItemIds, setPickerItemIds] = useState<number[] | null>(null);

  useEffect(() => {
    try {
      localStorage.setItem(BAR_VISIBLE_KEY, String(barOpen));
    } catch {
      /* ignore */
    }
  }, [barOpen]);

  const refreshAll = useCallback(async () => {
    if (!libraryRoot || isLocked) {
      setCollections([]);
      setSavedSearches([]);
      setCurrentItemCollectionIds([]);
      return;
    }
    try {
      const [cols, searches] = await Promise.all([
        invoke<CollectionDto[]>("list_collections", { safeMode }),
        invoke<SavedSearchDto[]>("list_saved_searches", { safeMode }),
      ]);
      setCollections(Array.isArray(cols) ? cols : []);
      setSavedSearches(Array.isArray(searches) ? searches : []);
    } catch (e) {
      console.warn("Failed to load collections/saved searches:", e);
    }
  }, [libraryRoot, safeMode, isLocked]);

  useEffect(() => {
    if (!libraryRoot || isLocked) {
      setCollections([]);
      setSavedSearches([]);
      setCurrentItemCollectionIds([]);
      return;
    }
    refreshAll();
  }, [libraryRoot, safeMode, isLocked, refreshAll]);

  const refreshCurrentItemCollections = useCallback(async () => {
    if (!libraryRoot || isLocked || currentItemId === null) {
      setCurrentItemCollectionIds([]);
      return;
    }
    try {
      const ids = await invoke<number[]>("get_item_collections", {
        itemId: currentItemId,
        safeMode,
      });
      setCurrentItemCollectionIds(Array.isArray(ids) ? ids : []);
    } catch {
      setCurrentItemCollectionIds([]);
    }
  }, [libraryRoot, isLocked, currentItemId, safeMode]);

  useEffect(() => {
    refreshCurrentItemCollections();
  }, [refreshCurrentItemCollections]);

  const resetCollections = useCallback(() => {
    setCollections([]);
    setSavedSearches([]);
    setCurrentItemCollectionIds([]);
    setPickerItemIds(null);
  }, []);

  const createCollection = useCallback(
    async (name: string): Promise<CollectionDto | null> => {
      try {
        const created = await invoke<CollectionDto>("create_collection", { name });
        await refreshAll();
        toast(`Created collection "${created.name}".`, "success");
        return created;
      } catch (e) {
        toast(e instanceof Error ? e.message : String(e), "error");
        return null;
      }
    },
    [refreshAll, toast],
  );

  const renameCollection = useCallback(
    async (collectionId: number, name: string) => {
      try {
        const updated = await invoke<CollectionDto>("rename_collection", { collectionId, name });
        await refreshAll();
        toast(`Renamed collection to "${updated.name}".`, "success");
      } catch (e) {
        toast(e instanceof Error ? e.message : String(e), "error");
      }
    },
    [refreshAll, toast],
  );

  const deleteCollection = useCallback(
    async (collectionId: number, name: string) => {
      try {
        await invoke("delete_collection", { collectionId });
        await refreshAll();
        await refreshCurrentItemCollections();
        toast(`Deleted collection "${name}".`, "info");
      } catch (e) {
        toast(e instanceof Error ? e.message : String(e), "error");
      }
    },
    [refreshAll, refreshCurrentItemCollections, toast],
  );

  const addItemsToCollection = useCallback(
    async (collectionId: number, itemIds: number[], collectionName?: string) => {
      if (itemIds.length === 0) return;
      try {
        const added = await invoke<number>("add_items_to_collection", { collectionId, itemIds });
        await refreshAll();
        await refreshCurrentItemCollections();
        const label = collectionName ? `"${collectionName}"` : "collection";
        toast(
          added > 0
            ? `Added ${added} item${added === 1 ? "" : "s"} to ${label}.`
            : `Already in ${label}.`,
          "success",
        );
      } catch (e) {
        toast(e instanceof Error ? e.message : String(e), "error");
      }
    },
    [refreshAll, refreshCurrentItemCollections, toast],
  );

  const removeItemsFromCollection = useCallback(
    async (collectionId: number, itemIds: number[], collectionName?: string) => {
      if (itemIds.length === 0) return;
      try {
        await invoke<number>("remove_items_from_collection", { collectionId, itemIds });
        await refreshAll();
        await refreshCurrentItemCollections();
        const label = collectionName ? `"${collectionName}"` : "collection";
        toast(`Removed from ${label}.`, "info");
      } catch (e) {
        toast(e instanceof Error ? e.message : String(e), "error");
      }
    },
    [refreshAll, refreshCurrentItemCollections, toast],
  );

  const createSavedSearch = useCallback(
    async (name: string, query: string): Promise<SavedSearchDto | null> => {
      try {
        const created = await invoke<SavedSearchDto>("create_saved_search", { name, query });
        await refreshAll();
        toast(`Saved search "${created.name}".`, "success");
        return created;
      } catch (e) {
        toast(e instanceof Error ? e.message : String(e), "error");
        return null;
      }
    },
    [refreshAll, toast],
  );

  const deleteSavedSearch = useCallback(
    async (searchId: number, name: string) => {
      try {
        await invoke("delete_saved_search", { searchId });
        await refreshAll();
        toast(`Removed saved search "${name}".`, "info");
      } catch (e) {
        toast(e instanceof Error ? e.message : String(e), "error");
      }
    },
    [refreshAll, toast],
  );

  return {
    collections,
    savedSearches,
    currentItemCollectionIds,
    barOpen,
    setBarOpen,
    pickerItemIds,
    setPickerItemIds,
    refreshAll,
    resetCollections,
    createCollection,
    renameCollection,
    deleteCollection,
    addItemsToCollection,
    removeItemsFromCollection,
    createSavedSearch,
    deleteSavedSearch,
  };
}
