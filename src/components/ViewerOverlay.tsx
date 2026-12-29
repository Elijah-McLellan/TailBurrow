/** Fullscreen library media overlay with auto-hiding slideshow and video HUD. */
import React, { useEffect, useRef } from "react";
import {
  ChevronLeft, ChevronRight, Play, Pause, Volume2, VolumeX, Clock, Maximize
} from "lucide-react";
import { restartVideoCleanly } from "../helpers";
import { SwfViewer } from "./SwfViewer";

interface ViewerOverlayProps {
  currentItem: { item_id?: number; url: string; thumbUrl?: string; ext?: string; file_rel?: string; source?: string; source_id?: string } | null;
  viewerOverlay: boolean;
  fadeIn: boolean;
  setImageLoading: (v: boolean) => void;
  isVideo: boolean;
  isSlideshow: boolean;
  setIsSlideshow: (v: boolean) => void;
  slideshowSpeed: number;
  setSlideshowSpeed: (v: number) => void;
  autoMuteVideos: boolean;
  setAutoMuteVideos: (v: boolean) => void;
  waitForVideoEnd: boolean;
  setWaitForVideoEnd: (v: boolean) => void;
  globalMute: boolean;
  showHud: boolean;
  pokeHud: () => void;
  scheduleHudHide: () => void;
  hudHoverRef: React.MutableRefObject<boolean>;
  goToPrev: (manual: boolean) => void;
  goToNext: (manual: boolean) => void;
  setViewerOverlay: (v: boolean) => void;
  currentIndex: number;
  itemCount: number;
  fullscreenVideoRef: React.RefObject<HTMLVideoElement | null>;
  savedVideoTimeRef: React.MutableRefObject<number>;
}

export function ViewerOverlay(props: ViewerOverlayProps) {
  const {
    currentItem, viewerOverlay, fadeIn, setImageLoading,
    isVideo, isSlideshow, setIsSlideshow,
    slideshowSpeed, setSlideshowSpeed,
    autoMuteVideos, setAutoMuteVideos,
    waitForVideoEnd, setWaitForVideoEnd,
    globalMute, showHud, pokeHud, scheduleHudHide,
    hudHoverRef, goToPrev, goToNext, setViewerOverlay,
    currentIndex, itemCount,
    fullscreenVideoRef, savedVideoTimeRef,
  } = props;

  const shouldMute = globalMute || autoMuteVideos;
  const lastMousePosRef = useRef<{ x: number; y: number } | null>(null);

  useEffect(() => {
    const video = fullscreenVideoRef.current;
    if (!video) return;
    video.muted = shouldMute;
    if (!shouldMute && video.volume === 0) {
      video.volume = 1.0;
    }
  }, [shouldMute, viewerOverlay, currentItem?.url, fullscreenVideoRef]);

  useEffect(() => {
    if (!viewerOverlay) {
      hudHoverRef.current = false;
      lastMousePosRef.current = null;
    }
  }, [viewerOverlay, hudHoverRef]);

  useEffect(() => {
    const video = fullscreenVideoRef.current;
    return () => {
      if (video) {
        video.pause();
        video.removeAttribute("src");
        video.load();
      }
    };
  }, [currentItem?.url, viewerOverlay, isVideo, fullscreenVideoRef]);

  if (!viewerOverlay || !currentItem) return null;

  const handleMouseMove = (e: React.MouseEvent) => {
    const last = lastMousePosRef.current;
    if (last && Math.abs(e.clientX - last.x) < 3 && Math.abs(e.clientY - last.y) < 3) {
      return;
    }
    lastMousePosRef.current = { x: e.clientX, y: e.clientY };
    pokeHud();
  };

  return (
    <div
      className={`fixed inset-0 z-50 bg-black ${showHud ? "" : "cursor-none"}`}
      onMouseMove={handleMouseMove}
      onMouseDown={pokeHud}
      onWheel={pokeHud}
      onTouchStart={pokeHud}
    >
      <div className="relative w-full h-full">
        <div
          className={`absolute inset-y-0 left-0 w-1/5 z-10 ${showHud ? "cursor-pointer" : "cursor-none"}`}
          onClick={() => goToPrev(true)}
        />
        <div
          className={`absolute inset-y-0 right-0 w-1/5 z-10 ${showHud ? "cursor-pointer" : "cursor-none"}`}
          onClick={() => goToNext(true)}
        />

        <div className="w-full h-full flex items-center justify-center relative">
          {!isVideo && currentItem && (currentItem.ext || "").toLowerCase() !== "swf" && (
            <div
              className="absolute inset-0 scale-110 blur-2xl opacity-15"
              style={{ backgroundImage: `url(${currentItem.thumbUrl || currentItem.url})`, backgroundSize: 'cover', backgroundPosition: 'center' }}
            />
          )}
          {(currentItem.ext || "").toLowerCase() === "swf" && currentItem.file_rel && currentItem.item_id !== undefined ? (
            <SwfViewer
              itemId={currentItem.item_id}
              fileRel={currentItem.file_rel}
              source={currentItem.source}
              sourceId={currentItem.source_id}
              onReady={() => setImageLoading(false)}
            />
          ) : isVideo ? (
            <video
              ref={fullscreenVideoRef}
              key={currentItem.url}
              src={currentItem.url}
              controls={showHud}
              autoPlay
              playsInline
              muted={shouldMute}
              className="w-full h-full object-contain"
              onLoadedMetadata={(e) => {
                const vid = e.target as HTMLVideoElement;
                vid.muted = shouldMute;
                if (!shouldMute) vid.volume = 1.0;
                if (savedVideoTimeRef.current > 0) {
                  vid.currentTime = savedVideoTimeRef.current;
                  savedVideoTimeRef.current = 0;
                }
              }}
              onLoadedData={() => setImageLoading(false)}
              onError={() => setImageLoading(false)}
              onEnded={(e) => {
                if (waitForVideoEnd && isSlideshow) {
                  goToNext(false);
                } else {
                  restartVideoCleanly(e.currentTarget);
                }
              }}
            />
          ) : (
            <img
              key={currentItem.url}
              src={currentItem.url}
              alt=""
              className={`w-full h-full object-contain transition-opacity duration-200 ${fadeIn ? "opacity-100" : "opacity-0"}`}
              onLoad={() => setImageLoading(false)}
              onError={(e) => {
                setImageLoading(false);
                (e.target as HTMLImageElement).src = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='400' height='300'%3E%3Crect fill='%23374151' width='400' height='300'/%3E%3Ctext x='50%25' y='50%25' text-anchor='middle' fill='%239CA3AF' font-size='20'%3EImage not found%3C/text%3E%3C/svg%3E";
              }}
            />
          )}
        </div>

        <div
          className={`absolute bottom-6 left-1/2 -translate-x-1/2 z-20 transition-all duration-300 ease-out ${showHud ? "opacity-100 translate-y-0" : "opacity-0 translate-y-4 pointer-events-none"}`}
          onMouseEnter={() => { hudHoverRef.current = true; }}
          onMouseLeave={() => { hudHoverRef.current = false; scheduleHudHide(); }}
        >
          <div className="relative z-20 px-6 py-4 bg-[#12121c]/90 rounded-2xl border border-[#2a283d] shadow-2xl" onClick={(e) => e.stopPropagation()}>
            <div className="flex items-center justify-center gap-1.5">
              <button onClick={() => goToPrev(true)} className="p-1.5 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded"><ChevronLeft className="w-4 h-4" /></button>
              <button onClick={() => setIsSlideshow(!isSlideshow)} className="p-1.5 bg-[#967abc] hover:bg-[#967abc]/80 rounded">{isSlideshow ? <Pause className="w-4 h-4" /> : <Play className="w-4 h-4" />}</button>
              <input
                type="range"
                min={1}
                max={15}
                step={1}
                value={slideshowSpeed / 1000}
                onChange={(e) => setSlideshowSpeed(Number(e.target.value) * 1000)}
                className="w-24 h-1.5 cursor-pointer accent-[#967abc]"
              />
              <span className="text-xs text-[#9e98aa] font-mono w-6">{slideshowSpeed / 1000}s</span>
              <button onClick={() => setAutoMuteVideos(!autoMuteVideos)} className={`p-1.5 rounded ${autoMuteVideos ? 'bg-[#967abc] hover:bg-[#967abc]/80' : 'bg-[#1d1b2d] hover:bg-[#4c4b5a]'}`}>{autoMuteVideos ? <VolumeX className="w-4 h-4" /> : <Volume2 className="w-4 h-4" />}</button>
              <button onClick={() => setWaitForVideoEnd(!waitForVideoEnd)} className={`p-1.5 rounded ${waitForVideoEnd ? 'bg-[#967abc] hover:bg-[#967abc]/80' : 'bg-[#1d1b2d] hover:bg-[#4c4b5a]'}`}><Clock className="w-4 h-4" /></button>
              <button
                onClick={async () => {
                  if (isVideo && fullscreenVideoRef.current && fullscreenVideoRef.current.currentTime > 0) {
                    savedVideoTimeRef.current = fullscreenVideoRef.current.currentTime;
                  }
                  if (document.fullscreenElement) await document.exitFullscreen().catch(() => {});
                  setViewerOverlay(false);
                }}
                className="p-1.5 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded"
              >
                <Maximize className="w-4 h-4" />
              </button>
              <button onClick={() => goToNext(true)} className="p-1.5 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded"><ChevronRight className="w-4 h-4" /></button>
              <span className="text-xs text-[#4c4b5a] ml-1">{currentIndex + 1}/{itemCount}</span>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}