/** Global keyboard shortcut handler across Library, Discover, Comics, and fullscreen overlays. */
import { useEffect } from "react";
import { VIDEO_EXTENSIONS } from "../constants";

export interface KBShortcutParams {
  isLocked: boolean;
  hasCurrentItem: boolean;
  activeTab: string;
  viewerOverlay: boolean;
  feedViewerOverlay: boolean;
  showSettings: boolean;
  showShortcutsModal: boolean;
  showEditModal: boolean;
  showTrashModal: boolean;
  showAddFeedModal: boolean;
  showImportModal: boolean;
  showBulkTagModal: boolean;
  selectedPool: unknown;
  comicReadingMode: "strip" | "single";
  selectedFeedId: number | null;
  feedDetailOpen: boolean;
  selectedFeedPost: unknown;
  libraryDetailOpen: boolean;
  confirmModal: unknown;
  selectedItemIds: Set<number>;
  hasLock: boolean;

  setShowSettings: (v: boolean | ((prev: boolean) => boolean)) => void;
  setShowShortcutsModal: (v: boolean | ((prev: boolean) => boolean)) => void;
  setShowEditModal: (v: boolean) => void;
  setShowTrashModal: (v: boolean) => void;
  setShowAddFeedModal: (v: boolean) => void;
  setShowImportModal: (v: boolean) => void;
  setShowBulkTagModal: (v: boolean) => void;
  setViewerOverlay: (v: boolean) => void;
  setFeedViewerOverlay: (v: boolean) => void;
  setConfirmModal: (v: unknown) => void;
  setLibraryDetailOpen: (v: boolean) => void;
  setFeedDetailOpen: (v: boolean) => void;
  setSelectedFeedPost: (v: unknown) => void;
  setFeedPostIndex: (v: number | ((prev: number) => number)) => void;
  setComicScale: (v: number | ((prev: number) => number)) => void;
  setAutoMuteVideos: (v: boolean | ((prev: boolean) => boolean)) => void;
  setWaitForVideoEnd: (v: boolean | ((prev: boolean) => boolean)) => void;

  pokeHud: () => void;
  goToPrev: (manual: boolean) => void;
  goToNext: (manual: boolean) => void;
  openEditModal: () => void;
  closePool: () => void;
  goToPrevComicPage: () => void;
  goToNextComicPage: () => void;
  deselectAll: () => void;
  selectAll: () => void;
  goToPrevFeedPost: () => void;
  goToNextFeedPost: () => void;
  ensureFavorite: (feedId: number, post: unknown) => void;
  setIsLockedTrue: () => void;

  detailVideoRef: React.RefObject<HTMLVideoElement | null>;
  fullscreenVideoRef: React.RefObject<HTMLVideoElement | null>;
  feedDetailVideoRef: React.RefObject<HTMLVideoElement | null>;
  feedFullscreenVideoRef: React.RefObject<HTMLVideoElement | null>;
  savedVideoTimeRef: React.MutableRefObject<number>;
  savedFeedVideoTimeRef: React.MutableRefObject<number>;
  isVideo: boolean;
  selectedFeedPostData?: { file: { ext: string } } | null;
}

export function useKeyboardShortcuts(params: KBShortcutParams): void {
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (params.isLocked) return;
      const target = e.target as HTMLElement | null;
      if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable)) return;
      if (target && target.tagName === "SELECT") { (target as HTMLElement).blur(); }

      const key = e.key.toLowerCase();

      // Escape handler
      if (e.key === "Escape") {
        e.preventDefault();
        if (params.confirmModal) { params.setConfirmModal(null); return; }
        if (params.showShortcutsModal) { params.setShowShortcutsModal(false); return; }
        if (params.showSettings) { params.setShowSettings(false); return; }
        if (params.showEditModal) { params.setShowEditModal(false); return; }
        if (params.showTrashModal) { params.setShowTrashModal(false); return; }
        if (params.showAddFeedModal) { params.setShowAddFeedModal(false); return; }
        if (params.showImportModal) { params.setShowImportModal(false); return; }
        if (params.viewerOverlay) {
          params.pokeHud();
          if (params.isVideo && params.fullscreenVideoRef.current && params.fullscreenVideoRef.current.currentTime > 0) {
            params.savedVideoTimeRef.current = params.fullscreenVideoRef.current.currentTime;
          }
          if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
          params.setViewerOverlay(false);
          return;
        }
        if (params.feedViewerOverlay) {
          if (params.feedFullscreenVideoRef.current && params.feedFullscreenVideoRef.current.currentTime > 0) {
            params.savedFeedVideoTimeRef.current = params.feedFullscreenVideoRef.current.currentTime;
          }
          if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
          params.setFeedViewerOverlay(false);
          return;
        }
        if (params.activeTab === 'feeds' && params.feedDetailOpen) {
          params.setFeedDetailOpen(false);
          params.setSelectedFeedPost(null);
          return;
        }
        if (params.activeTab === 'comics' && params.selectedPool) { params.closePool(); return; }
        if (params.showBulkTagModal) { params.setShowBulkTagModal(false); return; }
        if (params.selectedItemIds.size > 0) { params.deselectAll(); return; }
        if (params.activeTab === 'viewer' && params.libraryDetailOpen) { params.setLibraryDetailOpen(false); return; }
        return;
      }

      // Block background shortcuts while modals are open
      if (params.confirmModal || params.showEditModal || params.showTrashModal || params.showAddFeedModal || params.showImportModal || params.showBulkTagModal) {
        return;
      }

      const hasModifier = e.ctrlKey || e.metaKey || e.altKey;

      // Allow closing Settings with bare 's', but block all other shortcuts while Settings is open
      if (params.showSettings) {
        if (!hasModifier && key === "s" && params.activeTab !== "feeds") {
          e.preventDefault();
          params.setShowSettings(false);
        }
        return;
      }

      // Keyboard shortcuts cheatsheet (?)
      if (!e.ctrlKey && !e.metaKey && !e.altKey && e.key === "?") {
        e.preventDefault();
        params.setShowShortcutsModal(prev => !prev);
        return;
      }

      if (params.showShortcutsModal) {
        return;
      }

      // Comic zoom & single-page navigation
      if (params.activeTab === 'comics' && params.selectedPool) {
        if (e.ctrlKey || e.metaKey) {
          const minScale = params.comicReadingMode === "strip" ? 45 : 20;
          if (key === '=' || key === '+') { e.preventDefault(); params.setComicScale(s => Math.min(100, s + 10)); return; }
          if (key === '-') { e.preventDefault(); params.setComicScale(s => Math.max(minScale, s - 10)); return; }
        }
        if (params.comicReadingMode === "single" && !hasModifier) {
          if (key === "a" || e.key === "ArrowLeft") { e.preventDefault(); params.goToPrevComicPage(); return; }
          if (key === "d" || e.key === "ArrowRight") { e.preventDefault(); params.goToNextComicPage(); return; }
        }
      }

      // Shortcuts
      if (!hasModifier && key === "s" && params.activeTab !== "feeds") { e.preventDefault(); params.setShowSettings(prev => !prev); return; }
      if (params.activeTab === 'viewer' && key === "a" && (e.ctrlKey || e.metaKey)) {
        e.preventDefault();
        params.selectAll();
        return;
      }
      if (key === "l" && (e.ctrlKey || e.metaKey)) {
        e.preventDefault();
        if (params.hasLock) {
          params.setIsLockedTrue();
        }
        return;
      }

      // Viewer shortcuts (single keys only — never intercept Ctrl/Meta/Alt chords)
      if (!hasModifier && params.activeTab === "viewer") {
        if (key === "a" || e.key === "ArrowLeft") { e.preventDefault(); params.goToPrev(true); }
        else if (key === "d" || e.key === "ArrowRight") { e.preventDefault(); params.goToNext(true); }
        else if (key === "m" && (params.libraryDetailOpen || params.viewerOverlay)) {
          e.preventDefault();
          params.setAutoMuteVideos(v => !v);
        }
        else if (key === "v" && (params.libraryDetailOpen || params.viewerOverlay)) {
          e.preventDefault();
          params.setWaitForVideoEnd(v => !v);
        }
        else if (e.key === " " && params.isVideo && (params.libraryDetailOpen || params.viewerOverlay)) {
          const vid = params.viewerOverlay ? params.fullscreenVideoRef.current : params.detailVideoRef.current;
          if (vid) {
            e.preventDefault();
            if (vid.paused) vid.play().catch(() => {});
            else vid.pause();
          }
        }
        else if (key === "f" && (params.hasCurrentItem || document.fullscreenElement)) {
          e.preventDefault();
          (async () => {
            try {
              if (!document.fullscreenElement) {
                if (params.isVideo && params.detailVideoRef.current) {
                  params.savedVideoTimeRef.current = params.detailVideoRef.current.currentTime;
                  params.detailVideoRef.current.pause();
                }
                await document.documentElement.requestFullscreen();
                params.setViewerOverlay(true);
              } else {
                if (params.isVideo && params.fullscreenVideoRef.current) {
                  params.savedVideoTimeRef.current = params.fullscreenVideoRef.current.currentTime;
                }
                await document.exitFullscreen();
                params.setViewerOverlay(false);
              }
            } catch (err) {
              console.warn("Fullscreen request failed:", err);
            }
          })();
        }
        else if (key === "e" && params.hasCurrentItem) { e.preventDefault(); params.openEditModal(); }
      }

      // Feed shortcuts (single keys only)
      if (!hasModifier && params.activeTab === "feeds" && params.feedDetailOpen && params.selectedFeedPost) {
        if (key === "a" || e.key === "ArrowLeft") { e.preventDefault(); params.goToPrevFeedPost(); }
        else if (key === "d" || e.key === "ArrowRight") { e.preventDefault(); params.goToNextFeedPost(); }
        else if (key === "m") { e.preventDefault(); params.setAutoMuteVideos(v => !v); }
        else if (key === "v") { e.preventDefault(); params.setWaitForVideoEnd(v => !v); }
        else if (key === "s" || key === " ") {
          e.preventDefault();
          params.ensureFavorite(params.selectedFeedId ?? -1, params.selectedFeedPost);
        }
        else if (key === "f") {
          e.preventDefault();
          const sfp = params.selectedFeedPostData;
          (async () => {
            try {
              const isFeedVideo = !!sfp && VIDEO_EXTENSIONS.includes((sfp.file.ext || "").toLowerCase());
              if (!document.fullscreenElement) {
                if (isFeedVideo && params.feedDetailVideoRef.current) {
                  params.savedFeedVideoTimeRef.current = params.feedDetailVideoRef.current.currentTime;
                  params.feedDetailVideoRef.current.pause();
                }
                await document.documentElement.requestFullscreen();
                params.setFeedViewerOverlay(true);
              } else {
                if (isFeedVideo && params.feedFullscreenVideoRef.current) {
                  params.savedFeedVideoTimeRef.current = params.feedFullscreenVideoRef.current.currentTime;
                }
                await document.exitFullscreen();
                params.setFeedViewerOverlay(false);
              }
            } catch (err) {
              console.warn("Fullscreen request failed:", err);
            }
          })();
        }
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    params.isLocked, params.hasCurrentItem,
    params.activeTab, params.viewerOverlay, params.feedViewerOverlay,
    params.pokeHud, params.goToPrev, params.goToNext, params.openEditModal,
    params.showSettings, params.showShortcutsModal, params.showEditModal, params.showTrashModal,
    params.showAddFeedModal, params.showImportModal,
    params.selectedPool, params.comicReadingMode, params.closePool,
    params.goToPrevComicPage, params.goToNextComicPage, params.confirmModal,
    params.libraryDetailOpen, params.setLibraryDetailOpen,
    params.selectedItemIds, params.deselectAll, params.selectAll,
    params.showBulkTagModal, params.setShowBulkTagModal,
    params.feedDetailOpen, params.selectedFeedPost,
    params.goToPrevFeedPost, params.goToNextFeedPost,
    params.ensureFavorite, params.selectedFeedId,
    params.setShowSettings, params.setShowShortcutsModal, params.setShowEditModal,
    params.setShowTrashModal, params.setShowAddFeedModal,
    params.setShowImportModal, params.setViewerOverlay,
    params.setFeedViewerOverlay, params.setConfirmModal,
    params.setFeedDetailOpen, params.setSelectedFeedPost,
    params.setComicScale, params.setAutoMuteVideos, params.setWaitForVideoEnd, params.setIsLockedTrue,
    params.hasLock, params.detailVideoRef, params.fullscreenVideoRef,
    params.feedDetailVideoRef, params.feedFullscreenVideoRef,
    params.savedVideoTimeRef, params.savedFeedVideoTimeRef,
    params.isVideo, params.selectedFeedPostData,
  ]);
}