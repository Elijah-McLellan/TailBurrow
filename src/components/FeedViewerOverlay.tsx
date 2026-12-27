/** Fullscreen media overlay and auto-hiding HUD for the Discover (e621 feeds) tab. */
import React from "react";
import {
  ChevronLeft, ChevronRight, Play, Pause, Volume2, VolumeX, Clock, Maximize, Star, Loader2,
} from "lucide-react";
import type { E621Post } from "../types";
import { restartVideoCleanly } from "../helpers";
import { VIDEO_EXTENSIONS } from "../constants";

export interface FeedViewerOverlayProps {
  visible: boolean;
  selectedFeedPost: E621Post | null;
  selectedFeedId: number | null;
  feedPostIndex: number;
  totalPosts: number;
  feedFullscreenVideoSrc: string;
  feedFadeIn: boolean;
  feedSlideshow: boolean;
  setFeedSlideshow: (v: boolean) => void;
  slideshowSpeed: number;
  setSlideshowSpeed: (v: number | ((prev: number) => number)) => void;
  showSpeedSlider: boolean;
  setShowSpeedSlider: (v: boolean | ((prev: boolean) => boolean)) => void;
  autoMuteVideos: boolean;
  setAutoMuteVideos: React.Dispatch<React.SetStateAction<boolean>>;
  waitForVideoEnd: boolean;
  setWaitForVideoEnd: React.Dispatch<React.SetStateAction<boolean>>;
  globalMute: boolean;
  showHud: boolean;
  setShowHud: (v: boolean) => void;
  pokeHud: () => void;
  scheduleHudHide: () => void;
  hudHoverRef: React.MutableRefObject<boolean>;
  feedHudLastMouseRef: React.MutableRefObject<{ x: number; y: number } | null>;
  feedFullscreenVideoRef: React.RefObject<HTMLVideoElement | null>;
  savedFeedVideoTimeRef: React.MutableRefObject<number>;
  speedSliderRef: React.RefObject<HTMLDivElement | null>;
  feedActionBusy: Record<number, boolean>;
  setFeedImageLoading: (v: boolean) => void;
  setFeedViewerOverlay: (v: boolean) => void;
  ensureFavorite: (feedId: number, post: E621Post) => Promise<void>;
  goToPrevFeedPost: () => void;
  goToNextFeedPost: () => void;
}

export function FeedViewerOverlay({
  visible, selectedFeedPost, selectedFeedId, feedPostIndex, totalPosts,
  feedFullscreenVideoSrc, feedFadeIn, feedSlideshow, setFeedSlideshow,
  slideshowSpeed, setSlideshowSpeed, showSpeedSlider, setShowSpeedSlider,
  autoMuteVideos, setAutoMuteVideos, waitForVideoEnd, setWaitForVideoEnd,
  globalMute, showHud, setShowHud, pokeHud, scheduleHudHide, hudHoverRef,
  feedHudLastMouseRef, feedFullscreenVideoRef, savedFeedVideoTimeRef,
  speedSliderRef, feedActionBusy, setFeedImageLoading, setFeedViewerOverlay,
  ensureFavorite, goToPrevFeedPost, goToNextFeedPost,
}: FeedViewerOverlayProps) {
  if (!visible || !selectedFeedPost) return null;

  const isVid = VIDEO_EXTENSIONS.includes((selectedFeedPost.file.ext || "").toLowerCase());

  return (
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
        <div
          className={`absolute inset-y-0 left-0 w-1/5 z-10 ${showHud ? "cursor-pointer" : "cursor-none"}`}
          onClick={goToPrevFeedPost}
        />
        <div
          className={`absolute inset-y-0 right-0 w-1/5 z-10 ${showHud ? "cursor-pointer" : "cursor-none"}`}
          onClick={goToNextFeedPost}
        />
        <div className="w-full h-full flex items-center justify-center relative">
          {!isVid && (
            <div
              className="absolute inset-0 scale-110 blur-2xl opacity-15"
              style={{
                backgroundImage: `url(${selectedFeedPost.preview.url || selectedFeedPost.sample.url || selectedFeedPost.file.url || ""})`,
                backgroundSize: "cover",
                backgroundPosition: "center",
              }}
            />
          )}
          {isVid ? (
            feedFullscreenVideoSrc ? (
              <video
                ref={feedFullscreenVideoRef}
                key={`${selectedFeedPost.id}-${feedFullscreenVideoSrc}`}
                src={feedFullscreenVideoSrc}
                controls={showHud}
                autoPlay
                playsInline
                muted={globalMute || autoMuteVideos}
                className="w-full h-full object-contain"
                onLoadedMetadata={(e) => {
                  const vid = e.target as HTMLVideoElement;
                  const shouldMute = globalMute || autoMuteVideos;
                  vid.muted = shouldMute;
                  if (!shouldMute) vid.volume = 1.0;
                  if (savedFeedVideoTimeRef.current > 0) {
                    vid.currentTime = savedFeedVideoTimeRef.current;
                    savedFeedVideoTimeRef.current = 0;
                  }
                }}
                onLoadedData={() => setFeedImageLoading(false)}
                onError={() => setFeedImageLoading(false)}
                onEnded={(e) => {
                  if (waitForVideoEnd && feedSlideshow) goToNextFeedPost();
                  else restartVideoCleanly(e.currentTarget);
                }}
              />
            ) : (
              <div className="animate-spin rounded-full h-8 w-8 border-b-2 border-[#967abc]" />
            )
          ) : (
            <img
              key={selectedFeedPost.id}
              src={selectedFeedPost.sample.url || selectedFeedPost.file.url || ""}
              alt=""
              className={`w-full h-full object-contain transition-opacity duration-200 ${feedFadeIn ? "opacity-100" : "opacity-0"}`}
              onLoad={() => setFeedImageLoading(false)}
              referrerPolicy="no-referrer"
            />
          )}
        </div>
        <div
          className={`absolute bottom-6 left-1/2 -translate-x-1/2 z-20 transition-all duration-300 ease-out ${
            showHud ? "opacity-100 translate-y-0" : "opacity-0 translate-y-4 pointer-events-none"
          }`}
          onMouseEnter={() => {
            hudHoverRef.current = true;
            setShowHud(true);
          }}
          onMouseLeave={() => {
            hudHoverRef.current = false;
            scheduleHudHide();
          }}
        >
          <div
            className="relative z-20 px-6 py-4 bg-[#12121c]/90 rounded-2xl border border-[#2a283d] shadow-2xl"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-center justify-center gap-1.5">
              <button onClick={goToPrevFeedPost} className="p-1.5 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded">
                <ChevronLeft className="w-4 h-4" />
              </button>
              <button
                onClick={() => setFeedSlideshow(!feedSlideshow)}
                className="p-1.5 bg-[#967abc] hover:bg-[#967abc]/80 rounded"
              >
                {feedSlideshow ? <Pause className="w-4 h-4" /> : <Play className="w-4 h-4" />}
              </button>
              <div className="relative" ref={speedSliderRef}>
                <button
                  onClick={() => setShowSpeedSlider((prev) => !prev)}
                  className="p-1.5 rounded bg-[#1d1b2d] hover:bg-[#4c4b5a] text-xs font-mono text-[#9e98aa] hover:text-white transition-colors"
                >
                  {slideshowSpeed / 1000}s
                </button>
                {showSpeedSlider && (
                  <div className="absolute bottom-full left-1/2 -translate-x-1/2 mb-2 flex items-center gap-2 px-3 py-2 rounded-xl bg-gray-900/95 backdrop-blur border border-gray-700/50 shadow-xl animate-in fade-in zoom-in-95 duration-100">
                    <input
                      type="range"
                      min={1}
                      max={15}
                      step={1}
                      value={slideshowSpeed / 1000}
                      onChange={(e) => setSlideshowSpeed(Number(e.target.value) * 1000)}
                      className="w-28 h-1.5 cursor-pointer accent-[#967abc]"
                    />
                    <span className="text-[10px] font-mono text-[#9e98aa] w-6 text-right">
                      {slideshowSpeed / 1000}s
                    </span>
                  </div>
                )}
              </div>
              <button
                onClick={() => setAutoMuteVideos((v) => !v)}
                className={`p-1.5 rounded ${autoMuteVideos ? "bg-[#967abc] hover:bg-[#967abc]/80" : "bg-[#1d1b2d] hover:bg-[#4c4b5a]"}`}
              >
                {autoMuteVideos ? <VolumeX className="w-4 h-4" /> : <Volume2 className="w-4 h-4" />}
              </button>
              <button
                onClick={() => setWaitForVideoEnd((v) => !v)}
                className={`p-1.5 rounded ${waitForVideoEnd ? "bg-[#967abc] hover:bg-[#967abc]/80" : "bg-[#1d1b2d] hover:bg-[#4c4b5a]"}`}
              >
                <Clock className="w-4 h-4" />
              </button>
              <button
                onClick={async () => {
                  if (isVid && feedFullscreenVideoRef.current) {
                    savedFeedVideoTimeRef.current = feedFullscreenVideoRef.current.currentTime;
                  }
                  if (document.fullscreenElement) {
                    await document.exitFullscreen().catch(() => {});
                  }
                  setFeedViewerOverlay(false);
                }}
                className="p-1.5 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded"
              >
                <Maximize className="w-4 h-4" />
              </button>
              <button
                onClick={() => ensureFavorite(selectedFeedId ?? -1, selectedFeedPost)}
                disabled={!!feedActionBusy[selectedFeedPost.id]}
                className={`p-1.5 rounded ${selectedFeedPost.is_favorited ? "bg-yellow-500 text-yellow-900" : "bg-[#1d1b2d] hover:bg-[#4c4b5a]"}`}
              >
                {feedActionBusy[selectedFeedPost.id] ? (
                  <Loader2 className="w-4 h-4 animate-spin" />
                ) : (
                  <Star className={`w-4 h-4 ${selectedFeedPost.is_favorited ? "fill-current" : ""}`} />
                )}
              </button>
              <button onClick={goToNextFeedPost} className="p-1.5 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded">
                <ChevronRight className="w-4 h-4" />
              </button>
              <span className="text-xs text-[#4c4b5a] ml-1">
                {feedPostIndex + 1}/{totalPosts}
              </span>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
