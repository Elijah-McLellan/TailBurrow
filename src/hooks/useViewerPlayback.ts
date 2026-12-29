/** Playback hook for library/feed slideshows, fullscreen HUD auto-hide, video refs, autoscroll, and bounded image preloading. */
import { useState, useEffect, useRef, useCallback } from "react";
import type { E621Post, LibraryItem } from "../types";
import { VIDEO_EXTENSIONS } from "../constants";

export function useViewerPlayback(opts: {
  activeTab: string;
  items: LibraryItem[];
  itemsRef: React.MutableRefObject<LibraryItem[]>;
  itemCount: number;
  currentIndex: number;
  setCurrentIndex: React.Dispatch<React.SetStateAction<number>>;
  currentItem: LibraryItem | null;
  hasMoreItems: boolean;
  hasMoreRef: React.MutableRefObject<boolean>;
  loadMoreItems: () => void;
  libraryDetailOpen: boolean;
  globalMute: boolean;
  feedViewerOverlay: boolean;
  setFeedViewerOverlay: (v: boolean) => void;
  feedSlideshow: boolean;
  feedPostIndex: number;
  setFeedPostIndex: React.Dispatch<React.SetStateAction<number>>;
  selectedFeedPost: E621Post | null;
  setSelectedFeedPost: React.Dispatch<React.SetStateAction<E621Post | null>>;
  setFeedFadeIn: (v: boolean) => void;
  getCurrentFeedPosts: () => E621Post[];
}) {
  const {
    activeTab, items, itemsRef, itemCount, currentIndex, setCurrentIndex,
    currentItem, hasMoreItems, hasMoreRef, loadMoreItems, libraryDetailOpen,
    globalMute, feedViewerOverlay, setFeedViewerOverlay, feedSlideshow,
    feedPostIndex, setFeedPostIndex, selectedFeedPost, setSelectedFeedPost,
    setFeedFadeIn, getCurrentFeedPosts,
  } = opts;

  const [fadeIn, setFadeIn] = useState(true);
  const [imageLoading, setImageLoading] = useState(true);
  const [isSlideshow, setIsSlideshow] = useState(false);
  const [slideshowSpeed, setSlideshowSpeed] = useState(5000);
  const [autoMuteVideos, setAutoMuteVideos] = useState(false);
  const [waitForVideoEnd, setWaitForVideoEnd] = useState(true);
  const [viewerOverlay, setViewerOverlay] = useState(false);
  const [showHud, setShowHud] = useState(true);
  const [showSpeedSlider, setShowSpeedSlider] = useState(false);
  const [autoscroll, setAutoscroll] = useState(false);
  const [autoscrollSpeed, setAutoscrollSpeed] = useState(1);

  const hudHoverRef = useRef(false);
  const hudTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const feedHudLastMouseRef = useRef<{ x: number; y: number } | null>(null);
  const speedSliderRef = useRef<HTMLDivElement>(null);
  const savedVideoTimeRef = useRef(0);
  const savedFeedVideoTimeRef = useRef(0);
  const detailVideoRef = useRef<HTMLVideoElement | null>(null);
  const fullscreenVideoRef = useRef<HTMLVideoElement | null>(null);
  const feedDetailVideoRef = useRef<HTMLVideoElement | null>(null);
  const feedFullscreenVideoRef = useRef<HTMLVideoElement | null>(null);
  const autoscrollTargetRef = useRef<HTMLElement | null>(null);
  const imageCacheRef = useRef<Set<string>>(new Set());

  const ext = (currentItem?.ext || "").toLowerCase();
  const isVideo = VIDEO_EXTENSIONS.includes(ext);

  const scheduleHudHide = useCallback(() => {
    if (hudTimerRef.current) clearTimeout(hudTimerRef.current);
    hudTimerRef.current = setTimeout(() => {
      if (!hudHoverRef.current) setShowHud(false);
    }, 2500);
  }, []);

  const pokeHud = useCallback(() => {
    setShowHud(true);
    scheduleHudHide();
  }, [scheduleHudHide]);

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

  useEffect(() => () => { if (hudTimerRef.current) clearTimeout(hudTimerRef.current); }, []);

  useEffect(() => {
    if (!showSpeedSlider) return;
    const handleClickOutside = (e: MouseEvent) => {
      if (speedSliderRef.current && !speedSliderRef.current.contains(e.target as Node)) {
        setShowSpeedSlider(false);
      }
    };
    document.addEventListener("mousedown", handleClickOutside);
    return () => document.removeEventListener("mousedown", handleClickOutside);
  }, [showSpeedSlider]);

  // Library slideshow timer
  useEffect(() => {
    if (!isSlideshow || itemCount === 0) return;
    if (waitForVideoEnd && currentItem && VIDEO_EXTENSIONS.includes((currentItem.ext || "").toLowerCase())) return;
    const timeout = setTimeout(() => {
      setFadeIn(false);
      setTimeout(() => {
        setCurrentIndex((prev) => { const len = itemsRef.current.length; return len === 0 ? 0 : (prev + 1) % len; });
        requestAnimationFrame(() => setFadeIn(true));
      }, 200);
    }, slideshowSpeed);
    return () => clearTimeout(timeout);
  }, [isSlideshow, slideshowSpeed, waitForVideoEnd, currentIndex, itemCount]);

  // Feed slideshow timer
  useEffect(() => {
    const posts = getCurrentFeedPosts();
    if (!feedSlideshow || posts.length === 0 || !selectedFeedPost) return;
    const fExt = (selectedFeedPost.file.ext || "").toLowerCase();
    if (waitForVideoEnd && VIDEO_EXTENSIONS.includes(fExt)) return;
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

  // Keep fullscreen Discover video mute/volume synced and release element on unmount
  useEffect(() => {
    const video = feedFullscreenVideoRef.current;
    if (!video) return;
    const shouldMute = globalMute || autoMuteVideos;
    video.muted = shouldMute;
    if (!shouldMute && video.volume === 0) video.volume = 1.0;
  }, [globalMute, autoMuteVideos, feedViewerOverlay, selectedFeedPost?.id]);

  useEffect(() => {
    const video = feedFullscreenVideoRef.current;
    return () => {
      if (video) { video.pause(); video.removeAttribute("src"); video.load(); }
    };
  }, [selectedFeedPost?.id, feedViewerOverlay]);

  // Auto-load more when near end in single view
  useEffect(() => {
    const threshold = Math.max(0, itemCount - 50);
    if (hasMoreItems && currentIndex >= threshold && itemCount > 0) loadMoreItems();
  }, [currentIndex, itemCount, hasMoreItems, loadMoreItems]);

  // Bounded image preloading (max 64 URLs, only while detail pane or fullscreen is open)
  useEffect(() => {
    if (itemCount === 0 || (!libraryDetailOpen && !viewerOverlay)) return;
    const preloadIndexes = [
      currentIndex,
      (currentIndex + 1) % itemCount,
      (currentIndex + 2) % itemCount,
      (currentIndex - 1 + itemCount) % itemCount,
    ];
    const images: HTMLImageElement[] = [];
    preloadIndexes.forEach((idx) => {
      const item = items[idx];
      if (!item || imageCacheRef.current.has(item.url) || VIDEO_EXTENSIONS.includes((item.ext || "").toLowerCase())) return;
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
    return () => { images.forEach((img) => { img.onload = null; img.onerror = null; img.src = "data:,"; }); };
  }, [currentIndex, itemCount, items, libraryDetailOpen, viewerOverlay]);

  // Autoscroll animation loop with fractional pixel accumulator (smooth at low speeds & high-refresh displays)
  useEffect(() => {
    if (!autoscroll) return;
    let frameId: number;
    let lastTime = performance.now();
    let remainder = 0;
    const scroll = (now: number) => {
      const delta = Math.min(4, Math.max(0, (now - lastTime) / 16.667));
      lastTime = now;
      if (!autoscrollTargetRef.current || !document.contains(autoscrollTargetRef.current)) {
        autoscrollTargetRef.current = null;
        const candidates = document.querySelectorAll(".overflow-y-auto");
        for (const el of candidates) {
          if (el.scrollHeight > el.clientHeight) { autoscrollTargetRef.current = el as HTMLElement; break; }
        }
      }
      remainder += autoscrollSpeed * delta;
      const step = Math.trunc(remainder);
      if (step >= 1) {
        remainder -= step;
        if (autoscrollTargetRef.current) autoscrollTargetRef.current.scrollBy(0, step);
        else window.scrollBy(0, step);
      }
      frameId = requestAnimationFrame(scroll);
    };
    frameId = requestAnimationFrame(scroll);
    return () => { cancelAnimationFrame(frameId); autoscrollTargetRef.current = null; };
  }, [autoscroll, autoscrollSpeed, activeTab]);

  // Sync video position and resume playback cleanly when exiting browser fullscreen
  useEffect(() => {
    const handler = () => {
      if (!document.fullscreenElement) {
        if (viewerOverlay && fullscreenVideoRef.current && isVideo && fullscreenVideoRef.current.currentTime > 0) {
          savedVideoTimeRef.current = fullscreenVideoRef.current.currentTime;
        }
        if (feedViewerOverlay && feedFullscreenVideoRef.current && feedFullscreenVideoRef.current.currentTime > 0) {
          savedFeedVideoTimeRef.current = feedFullscreenVideoRef.current.currentTime;
        }
        if (viewerOverlay) setViewerOverlay(false);
        if (feedViewerOverlay) setFeedViewerOverlay(false);
        if (isVideo) {
          setTimeout(() => {
            const vid = detailVideoRef.current;
            if (!vid) return;
            if (savedVideoTimeRef.current > 0 && vid.readyState >= 1) {
              vid.currentTime = savedVideoTimeRef.current;
              savedVideoTimeRef.current = 0;
            }
            if (vid.paused) vid.play().catch(() => {});
          }, 150);
        }
        const isFeedVideo = !!selectedFeedPost && VIDEO_EXTENSIONS.includes((selectedFeedPost.file.ext || "").toLowerCase());
        if (isFeedVideo) {
          setTimeout(() => {
            const vid = feedDetailVideoRef.current;
            if (!vid) return;
            if (savedFeedVideoTimeRef.current > 0 && vid.readyState >= 1) {
              vid.currentTime = savedFeedVideoTimeRef.current;
              savedFeedVideoTimeRef.current = 0;
            }
            if (vid.paused) vid.play().catch(() => {});
          }, 150);
        }
      }
    };
    document.addEventListener("fullscreenchange", handler);
    return () => document.removeEventListener("fullscreenchange", handler);
  }, [viewerOverlay, feedViewerOverlay, isVideo, selectedFeedPost, setFeedViewerOverlay]);

  const goToNext = useCallback((manual = false) => {
    if (viewerOverlay && manual) pokeHud();
    const len = itemsRef.current.length;
    if (len === 0) return;
    if (currentIndex >= len - 1 && hasMoreRef.current) { loadMoreItems(); return; }
    if (viewerOverlay) {
      setFadeIn(false);
      setTimeout(() => {
        setCurrentIndex((prev) => { const l = itemsRef.current.length; return l === 0 ? 0 : (prev + 1) % l; });
        requestAnimationFrame(() => setFadeIn(true));
      }, 200);
    } else {
      setCurrentIndex((prev) => { const l = itemsRef.current.length; return l === 0 ? 0 : (prev + 1) % l; });
    }
  }, [viewerOverlay, pokeHud, itemsRef, currentIndex, hasMoreRef, loadMoreItems, setCurrentIndex]);

  const goToPrev = useCallback((manual = false) => {
    if (viewerOverlay && manual) pokeHud();
    if (viewerOverlay) {
      setFadeIn(false);
      setTimeout(() => {
        setCurrentIndex((prev) => { const len = itemsRef.current.length; return len === 0 ? 0 : (prev - 1 + len) % len; });
        requestAnimationFrame(() => setFadeIn(true));
      }, 200);
    } else {
      setCurrentIndex((prev) => { const len = itemsRef.current.length; return len === 0 ? 0 : (prev - 1 + len) % len; });
    }
  }, [viewerOverlay, pokeHud, itemsRef, setCurrentIndex]);

  return {
    isVideo,
    fadeIn, setFadeIn,
    imageLoading, setImageLoading,
    isSlideshow, setIsSlideshow,
    slideshowSpeed, setSlideshowSpeed,
    autoMuteVideos, setAutoMuteVideos,
    waitForVideoEnd, setWaitForVideoEnd,
    viewerOverlay, setViewerOverlay,
    showHud, setShowHud,
    showSpeedSlider, setShowSpeedSlider,
    autoscroll, setAutoscroll,
    autoscrollSpeed, setAutoscrollSpeed,
    hudHoverRef, feedHudLastMouseRef, speedSliderRef,
    savedVideoTimeRef, savedFeedVideoTimeRef,
    detailVideoRef, fullscreenVideoRef, feedDetailVideoRef, feedFullscreenVideoRef,
    scheduleHudHide, pokeHud,
    goToNext, goToPrev,
  };
}
