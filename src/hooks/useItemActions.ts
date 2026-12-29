/** Item metadata editing, trash management, context menu, and ZIP archive export actions for the library. */
import React, { useState, useCallback } from "react";
import { invoke } from "@tauri-apps/api/core";
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import type { ItemDto, LibraryItem, ZipExportProgress } from "../types";
import type { ConfirmOpts } from "../components/ConfirmModal";
import type { ImageMenuState } from "../components/ImageContextMenu";
import { VIDEO_EXTENSIONS } from "../constants";
import { mapItemDto } from "../helpers";

export function useItemActions(opts: {
  safeMode: boolean;
  currentItem: LibraryItem | null;
  itemsRef: React.MutableRefObject<LibraryItem[]>;
  setItems: React.Dispatch<React.SetStateAction<LibraryItem[]>>;
  setCurrentIndex: React.Dispatch<React.SetStateAction<number>>;
  selectedItemIds: Set<number>;
  setSelectedItemIds: React.Dispatch<React.SetStateAction<Set<number>>>;
  reloadLibrary: () => Promise<void>;
  setConfirmModal: React.Dispatch<React.SetStateAction<ConfirmOpts | null>>;
  setZipProgress: React.Dispatch<React.SetStateAction<ZipExportProgress | null>>;
  toast: (msg: string, type?: "info" | "error" | "success") => void;
}) {
  const {
    safeMode, currentItem, itemsRef, setItems, setCurrentIndex,
    selectedItemIds, setSelectedItemIds, reloadLibrary, setConfirmModal,
    setZipProgress, toast,
  } = opts;

  const [imageMenu, setImageMenu] = useState<ImageMenuState>(null);
  const [exportingZip, setExportingZip] = useState(false);

  // Trash modal state
  const [showTrashModal, setShowTrashModal] = useState(false);
  const [trashedItems, setTrashedItems] = useState<LibraryItem[]>([]);
  const [trashCount, setTrashCount] = useState(0);

  // Edit modal state
  const [showEditModal, setShowEditModal] = useState(false);
  const [editingTags, setEditingTags] = useState<string[]>([]);
  const [newTagInput, setNewTagInput] = useState("");
  const [editingSources, setEditingSources] = useState<string[]>([]);
  const [editingRating, setEditingRating] = useState("s");
  const [newSourceInput, setNewSourceInput] = useState("");

  const loadTrash = useCallback(async () => {
    const rows = await invoke<ItemDto[]>("get_trashed_items", { safeMode });
    setTrashedItems(rows.map(mapItemDto));
    setShowTrashModal(true);
  }, [safeMode]);

  const handleRestore = useCallback(async (itemId: number) => {
    await invoke("restore_item", { itemId });
    setTrashedItems((prev) => prev.filter((i) => i.item_id !== itemId));
    setTrashCount((prev) => Math.max(0, prev - 1));
    await reloadLibrary();
  }, [reloadLibrary]);

  const handleEmptyTrash = useCallback(() => {
    setConfirmModal({
      title: "Empty Trash",
      message: "Permanently delete all items in trash? This cannot be undone.",
      okLabel: "Delete Forever",
      onConfirm: async () => {
        await invoke("empty_trash", { safeMode });
        setTrashedItems([]);
        setTrashCount(0);
      },
    });
  }, [setConfirmModal, safeMode]);

  const openEditModal = useCallback(() => {
    if (!currentItem) return;
    setEditingTags([...(currentItem.tags || [])]);
    setEditingSources([...(currentItem.sources || [])]);
    setEditingRating(currentItem.rating || "s");
    setNewTagInput("");
    setNewSourceInput("");
    setShowEditModal(true);
  }, [currentItem]);

  const saveMetadata = useCallback(async () => {
    if (!currentItem) return;
    try {
      await invoke("update_item_tags", { itemId: currentItem.item_id, tags: editingTags });
      await invoke("update_item_rating", { itemId: currentItem.item_id, rating: editingRating });
      await invoke("update_item_sources", { itemId: currentItem.item_id, sources: editingSources });
      const nextTagSet = new Set(editingTags);
      setItems((prev) => {
        const next = prev.map((item) => {
          if (item.item_id !== currentItem.item_id) return item;
          const keep = (arr: string[]) => arr.filter((t) => nextTagSet.has(t));
          const tags_artist = keep(item.tags_artist);
          const tags_copyright = keep(item.tags_copyright);
          const tags_character = keep(item.tags_character);
          const tags_species = keep(item.tags_species);
          const tags_meta = keep(item.tags_meta);
          const tags_lore = keep(item.tags_lore);
          const categorized = new Set([
            ...tags_artist, ...tags_copyright, ...tags_character,
            ...tags_species, ...tags_meta, ...tags_lore,
          ]);
          const tags_general = editingTags.filter((t) => !categorized.has(t));
          return {
            ...item,
            artist: tags_artist,
            tags: editingTags,
            tags_artist,
            tags_copyright,
            tags_character,
            tags_species,
            tags_meta,
            tags_lore,
            tags_general,
            rating: editingRating,
            sources: editingSources,
          };
        });
        itemsRef.current = next;
        return next;
      });
      setShowEditModal(false);
    } catch (error) {
      console.error("Failed to save metadata:", error);
      toast("Failed to save: " + String(error), "error");
    }
  }, [currentItem, editingTags, editingRating, editingSources, setItems, itemsRef, toast]);

  const deleteCurrentItem = useCallback(async () => {
    if (!currentItem) return;
    const deletedId = currentItem.item_id;
    await invoke("trash_item", { itemId: deletedId });
    setTrashCount((prev) => prev + 1);
    setItems((prev) => {
      const next = prev.filter((i) => i.item_id !== deletedId);
      itemsRef.current = next;
      return next;
    });
    setCurrentIndex((ci) => {
      const len = itemsRef.current.length;
      return len === 0 ? 0 : Math.min(ci, len - 1);
    });
  }, [currentItem, itemsRef, setItems, setCurrentIndex]);

  const openImageMenu = useCallback((item: LibraryItem, e: React.MouseEvent) => {
    setImageMenu({
      x: e.clientX,
      y: e.clientY,
      item,
      isVideo: VIDEO_EXTENSIONS.includes((item.ext || "").toLowerCase()),
    });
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
    const ids = itemIds.length > 0 ? itemIds : Array.from(selectedItemIds);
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
  }, [selectedItemIds, exportingZip, setZipProgress, toast]);

  const editItemFromMenu = useCallback((item: LibraryItem) => {
    setImageMenu(null);
    const idx = itemsRef.current.findIndex((i) => i.item_id === item.item_id);
    if (idx !== -1) setCurrentIndex(idx);
    setEditingTags([...(item.tags || [])]);
    setEditingSources([...(item.sources || [])]);
    setEditingRating(item.rating || "s");
    setNewTagInput("");
    setNewSourceInput("");
    setShowEditModal(true);
  }, [itemsRef, setCurrentIndex]);

  const trashItemFromMenu = useCallback(async (item: LibraryItem) => {
    setImageMenu(null);
    try {
      await invoke("trash_item", { itemId: item.item_id });
      setTrashCount((prev) => prev + 1);
      setSelectedItemIds((prev) => {
        if (!prev.has(item.item_id)) return prev;
        const next = new Set(prev);
        next.delete(item.item_id);
        return next;
      });
      setItems((prev) => {
        const next = prev.filter((i) => i.item_id !== item.item_id);
        itemsRef.current = next;
        return next;
      });
      setCurrentIndex((ci) => {
        const len = itemsRef.current.length;
        return len === 0 ? 0 : Math.min(ci, len - 1);
      });
    } catch (e) {
      toast("Failed to move item to trash: " + (e instanceof Error ? e.message : String(e)), "error");
    }
  }, [itemsRef, setItems, setCurrentIndex, setSelectedItemIds, toast]);

  return {
    imageMenu, openImageMenu, closeImageMenu,
    exportingZip, exportItemsAsZip,
    showTrashModal, setShowTrashModal, trashedItems, setTrashedItems, trashCount, setTrashCount,
    loadTrash, handleRestore, handleEmptyTrash,
    showEditModal, setShowEditModal, editingTags, setEditingTags,
    newTagInput, setNewTagInput, editingSources, setEditingSources,
    editingRating, setEditingRating, newSourceInput, setNewSourceInput,
    openEditModal, saveMetadata, deleteCurrentItem,
    copyImage, openLibraryFile, revealLibraryFile, editItemFromMenu, trashItemFromMenu,
  };
}
