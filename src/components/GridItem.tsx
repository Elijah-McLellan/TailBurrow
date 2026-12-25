/** Library grid card with off-screen DOM culling, hover animation preview, and selection state. */
import React, { useState, useRef, useEffect, useCallback } from "react";
import { Play } from "lucide-react";
import type { LibraryItem } from "../types";
import { VIDEO_EXTENSIONS } from "../constants";
import { getDisplayArtists, restartVideoCleanly } from "../helpers";
import { Thumbnail } from "./Thumbnail";

type VideoWithFrameCallback = HTMLVideoElement & {
  requestVideoFrameCallback?: (cb: () => void) => number;
  cancelVideoFrameCallback?: (handle: number) => void;
};

export const GridItem = React.memo(({ item, index, onSelect, isSelected, isMultiSelected, onMultiClick, onImageContextMenu, observeVisibility }: {
  item: LibraryItem;
  index: number;
  onSelect: (index: number, itemId: number) => void;
  isSelected?: boolean;
  isMultiSelected?: boolean;
  onMultiClick?: (index: number, e: React.MouseEvent) => void;
  onImageContextMenu?: (item: LibraryItem, e: React.MouseEvent) => void;
  observeVisibility?: (el: Element, cb: (isNear: boolean) => void) => () => void;
}) => {
  const ext = (item.ext || "").toLowerCase();
  const isVid = VIDEO_EXTENSIONS.includes(ext);
  const isGif = ext === "gif";
  const isSwf = ext === "swf";
  const isAnimated = isVid || isGif;

  const [hoverPreview, setHoverPreview] = useState(false);
  const [previewReady, setPreviewReady] = useState(false);
  const [isNearViewport, setIsNearViewport] = useState(true);
  const cardRef = useRef<HTMLDivElement | null>(null);
  const aspectRatioRef = useRef<string | null>(null);
  const thumbLoadedRef = useRef(false);
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const hoverTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const revealRafRef = useRef<number | null>(null);
  const revealRaf2Ref = useRef<number | null>(null);
  const vfcHandleRef = useRef<number | null>(null);
  const previewSessionRef = useRef(0);

  const measureCard = useCallback(() => {
    const el = cardRef.current;
    if (!el) return;
    const w = el.offsetWidth;
    const h = el.offsetHeight;
    if (w > 20 && h > 20) {
      aspectRatioRef.current = `${w} / ${h}`;
    }
  }, []);

  const handleThumbnailLoad = useCallback(() => {
    thumbLoadedRef.current = true;
    measureCard();
  }, [measureCard]);

  const cancelPendingReveal = useCallback(() => {
    previewSessionRef.current += 1;
    if (revealRafRef.current !== null) {
      cancelAnimationFrame(revealRafRef.current);
      revealRafRef.current = null;
    }
    if (revealRaf2Ref.current !== null) {
      cancelAnimationFrame(revealRaf2Ref.current);
      revealRaf2Ref.current = null;
    }
    const video = videoRef.current as VideoWithFrameCallback | null;
    if (video && vfcHandleRef.current !== null && video.cancelVideoFrameCallback) {
      video.cancelVideoFrameCallback(vfcHandleRef.current);
      vfcHandleRef.current = null;
    }
  }, []);

  const releaseVideo = useCallback(() => {
    cancelPendingReveal();
    const video = videoRef.current;
    if (video) {
      video.pause();
      video.removeAttribute("src");
      video.load();
    }
  }, [cancelPendingReveal]);

  useEffect(() => {
    const el = cardRef.current;
    if (!el || !observeVisibility) return;
    return observeVisibility(el, (visible) => {
      if (!visible && thumbLoadedRef.current) {
        measureCard();
      }
      setIsNearViewport(visible);
    });
  }, [observeVisibility, measureCard]);

  // Reset hover preview if the item scrolls far off-screen or its URL changes
  useEffect(() => {
    if (!isNearViewport && hoverPreview) {
      releaseVideo();
      setHoverPreview(false);
      setPreviewReady(false);
    }
  }, [isNearViewport, hoverPreview, releaseVideo]);

  useEffect(() => {
    setPreviewReady(false);
    cancelPendingReveal();
  }, [item.url, cancelPendingReveal]);

  useEffect(() => {
    return () => {
      if (hoverTimeoutRef.current) {
        clearTimeout(hoverTimeoutRef.current);
      }
      releaseVideo();
    };
  }, [releaseVideo]);

  const scheduleReveal = useCallback(() => {
    const session = previewSessionRef.current;
    revealRafRef.current = requestAnimationFrame(() => {
      revealRafRef.current = null;
      revealRaf2Ref.current = requestAnimationFrame(() => {
        revealRaf2Ref.current = null;
        if (previewSessionRef.current === session) {
          setPreviewReady(true);
        }
      });
    });
  }, []);

  const handleVideoFrameReady = useCallback(() => {
    const video = videoRef.current as VideoWithFrameCallback | null;
    if (!video || previewReady) return;
    if (video.readyState < 2 || video.videoWidth <= 0 || video.videoHeight <= 0) return;

    // Avoid scheduling twice for the same hover session
    if (revealRafRef.current !== null || revealRaf2Ref.current !== null || vfcHandleRef.current !== null) {
      return;
    }

    const session = previewSessionRef.current;
    if (typeof video.requestVideoFrameCallback === "function") {
      vfcHandleRef.current = video.requestVideoFrameCallback(() => {
        vfcHandleRef.current = null;
        if (previewSessionRef.current !== session) return;
        revealRafRef.current = requestAnimationFrame(() => {
          revealRafRef.current = null;
          if (previewSessionRef.current === session) {
            setPreviewReady(true);
          }
        });
      });
    } else {
      scheduleReveal();
    }
  }, [previewReady, scheduleReveal]);

  const handleGifLoad = useCallback((e: React.SyntheticEvent<HTMLImageElement>) => {
    const img = e.currentTarget;
    if (img.naturalWidth <= 0 || img.naturalHeight <= 0) return;
    const session = previewSessionRef.current;
    const finish = () => {
      if (previewSessionRef.current !== session) return;
      revealRafRef.current = requestAnimationFrame(() => {
        revealRafRef.current = null;
        if (previewSessionRef.current === session) {
          setPreviewReady(true);
        }
      });
    };
    if (typeof img.decode === "function") {
      img.decode().then(finish, finish);
    } else {
      finish();
    }
  }, []);

  const handleMouseEnter = useCallback(() => {
    if (!isAnimated) return;
    if (hoverTimeoutRef.current) clearTimeout(hoverTimeoutRef.current);
    hoverTimeoutRef.current = setTimeout(() => {
      previewSessionRef.current += 1;
      setPreviewReady(false);
      setHoverPreview(true);
    }, 260);
  }, [isAnimated]);

  const handleMouseLeave = useCallback(() => {
    if (!isAnimated) return;
    if (hoverTimeoutRef.current) {
      clearTimeout(hoverTimeoutRef.current);
      hoverTimeoutRef.current = null;
    }
    releaseVideo();
    setHoverPreview(false);
    setPreviewReady(false);
  }, [isAnimated, releaseVideo]);

  const handleClick = useCallback((e: React.MouseEvent) => {
    if (e.ctrlKey || e.metaKey || e.shiftKey) {
      onMultiClick?.(index, e);
    } else {
      onSelect(index, item.item_id);
    }
  }, [index, item.item_id, onSelect, onMultiClick]);

  const handleContextMenu = useCallback((e: React.MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    onImageContextMenu?.(item, e);
  }, [item, onImageContextMenu]);

  // Unmount off-screen card DOM and decoded thumbnail bitmaps while preserving exact height
  // via aspect-ratio so WebKitWebProcess memory stays flat across huge 30k+ libraries.
  const shouldRenderContent = isNearViewport || isSelected || hoverPreview || !aspectRatioRef.current;
  if (!shouldRenderContent) {
    return (
      <div
        ref={cardRef}
        style={{
          aspectRatio: aspectRatioRef.current ?? undefined,
          maxHeight: 600,
          contain: "layout style paint",
        }}
        className={`w-full rounded-lg bg-[#161621]/70 ${
          isMultiSelected
            ? 'ring-2 ring-yellow-400 border border-yellow-400'
            : 'border border-gray-800/70'
        }`}
      />
    );
  }

  return (
    <div
      ref={cardRef}
      onClick={handleClick}
      onContextMenu={handleContextMenu}
      onMouseEnter={isAnimated ? handleMouseEnter : undefined}
      onMouseLeave={isAnimated ? handleMouseLeave : undefined}
      style={{ contain: "layout style" }}
      className={`relative group cursor-pointer bg-gray-800 rounded-lg overflow-hidden transition-colors ${
        isMultiSelected
          ? 'ring-2 ring-yellow-400 border border-yellow-400'
          : isSelected
          ? 'ring-2 ring-purple-500 border border-purple-500'
          : 'border border-gray-700 hover:border-purple-500'
      }`}
    >
      {/* Selection checkbox */}
      {isMultiSelected !== undefined && (
        <div
          className={`absolute top-2 left-2 z-10 w-5 h-5 rounded border-2 flex items-center justify-center transition-opacity ${
            isMultiSelected
              ? 'bg-yellow-400 border-yellow-400'
              : 'border-white/30 bg-black/30 opacity-0 group-hover:opacity-100'
          }`}
          onClick={(e) => {
              e.stopPropagation();
              onMultiClick?.(index, {
                  ctrlKey: true,
                  metaKey: false,
                  shiftKey: false,
                  preventDefault: () => {},
                  stopPropagation: () => {},
              } as unknown as React.MouseEvent);
          }}
        >
          {isMultiSelected && (
            <svg className="w-3 h-3 text-black" fill="none" viewBox="0 0 24 24" stroke="currentColor" strokeWidth={3}>
              <path strokeLinecap="round" strokeLinejoin="round" d="M5 13l4 4L19 7" />
            </svg>
          )}
        </div>
      )}

      <div className="relative overflow-hidden">
        <Thumbnail item={item} className="w-full h-auto object-cover max-h-[600px]" onLoad={handleThumbnailLoad} />
        {isVid && hoverPreview && (
          <video
            ref={videoRef}
            src={item.url}
            preload="auto"
            className={`absolute inset-0 w-full h-full object-cover pointer-events-none transition-opacity duration-100 ${
              previewReady ? "opacity-100" : "opacity-0"
            }`}
            autoPlay
            muted
            playsInline
            onLoadedData={handleVideoFrameReady}
            onPlaying={handleVideoFrameReady}
            onTimeUpdate={handleVideoFrameReady}
            onEnded={(e) => restartVideoCleanly(e.currentTarget)}
          />
        )}
        {isGif && hoverPreview && (
          <img
            src={item.url}
            className={`absolute inset-0 w-full h-full object-cover pointer-events-none transition-opacity duration-100 ${
              previewReady ? "opacity-100" : "opacity-0"
            }`}
            alt=""
            onLoad={handleGifLoad}
          />
        )}
        {isVid && (
          <div className="absolute top-2 right-2 bg-black/50 p-1 rounded-full pointer-events-none">
            <Play className="w-3 h-3 text-white" />
          </div>
        )}
        {isGif && (
          <div className="absolute top-2 right-2 bg-black/60 px-1.5 py-0.5 rounded text-[10px] font-bold tracking-wider text-white pointer-events-none">
            GIF
          </div>
        )}
        {isSwf && (
          <div className="absolute top-2 right-2 bg-amber-500/80 px-1.5 py-0.5 rounded text-[10px] font-bold tracking-wider text-black pointer-events-none">
            SWF
          </div>
        )}
      </div>

      <div className="absolute inset-0 bg-gradient-to-t from-black/90 via-black/20 to-transparent opacity-0 group-hover:opacity-100 transition-opacity flex flex-col justify-end p-3 pointer-events-none">
        <div className="flex items-center gap-1.5 mb-1">
          <span className={`text-[10px] px-1.5 py-0.5 rounded font-bold uppercase tracking-wider ${
            item.source === 'e621' ? 'bg-blue-600'
              : item.source === 'local' ? 'bg-emerald-600'
              : 'bg-orange-600'
          }`}>
            {item.source === 'e621' ? 'E6' : item.source === 'local' ? 'LC' : 'FA'}
          </span>
          <span className="text-white text-sm font-medium truncate">
            {getDisplayArtists(item)}
          </span>
        </div>
        <div className="flex justify-between items-center text-xs text-gray-300 border-t border-white/20 pt-1">
          <span>⭐ {item.fav_count || 0}</span>
          <span className={`font-bold uppercase ${item.rating === 'e' ? 'text-red-400' : item.rating === 'q' ? 'text-yellow-400' : 'text-green-400'}`}>
            {item.rating || 'S'}
          </span>
        </div>
      </div>
    </div>
  );
});
