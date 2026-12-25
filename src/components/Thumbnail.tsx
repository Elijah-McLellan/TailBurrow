/** Lazy thumbnail loader invoking backend thumbnail generation with in-flight deduplication. */
import { useState, useEffect, useLayoutEffect, useRef, useCallback } from "react";
import { invoke, convertFileSrc } from "@tauri-apps/api/core";
import { Film, Gamepad2 } from "lucide-react";
import type { LibraryItem } from "../types";
import { VIDEO_EXTENSIONS } from "../constants";

export const Thumbnail = ({ item, className, onLoad }: { item: LibraryItem; className?: string; onLoad?: () => void }) => {
  const ext = (item.ext || "").toLowerCase();
  const isVideo = VIDEO_EXTENSIONS.includes(ext);
  const isSwf = ext === "swf";
  const fileRel = item.file_rel;
  const fallbackUrl = item.url;
  const cachedThumbUrl = item.thumbUrl;

  const [src, setSrc] = useState<string>(() => cachedThumbUrl || "");
  const [loaded, setLoaded] = useState(false);
  const [triedFallback, setTriedFallback] = useState(false);
  const [videoPosterMissing, setVideoPosterMissing] = useState(false);
  const imgRef = useRef<HTMLImageElement | null>(null);
  const loadedSrcRef = useRef<string>("");

  useEffect(() => {
    if (isSwf) {
      setLoaded(true);
      onLoad?.();
      return;
    }
    let active = true;
    setTriedFallback(false);
    setVideoPosterMissing(false);

    if (cachedThumbUrl) {
      setSrc(prev => {
        if (prev !== cachedThumbUrl) {
          setLoaded(false);
        }
        return cachedThumbUrl;
      });
      return;
    }

    setSrc("");
    setLoaded(false);

    const fetchThumb = async () => {
      try {
        const thumbPath = await invoke<string>("ensure_thumbnail", { fileRel });
        if (!active) return;
        if (thumbPath) {
          setSrc(convertFileSrc(thumbPath));
        } else if (isVideo) {
          setVideoPosterMissing(true);
          setLoaded(true);
        } else {
          setTriedFallback(true);
          setSrc(fallbackUrl);
        }
      } catch {
        if (!active) return;
        if (isVideo) {
          setVideoPosterMissing(true);
          setLoaded(true);
        } else {
          setTriedFallback(true);
          setSrc(fallbackUrl);
        }
      }
    };
    fetchThumb();
    return () => { active = false; };
  }, [fileRel, fallbackUrl, cachedThumbUrl, isVideo, isSwf, onLoad]);

  // If the image already finished loading from cache (e.g. StrictMode remount or cached URL),
  // mark it loaded immediately so it never stays hidden behind opacity-0.
  useLayoutEffect(() => {
    const img = imgRef.current;
    if (src && img && img.complete && img.naturalWidth > 0) {
      loadedSrcRef.current = src;
      setLoaded(true);
      onLoad?.();
    }
  }, [src, onLoad]);

  const handleLoad = useCallback(() => {
    loadedSrcRef.current = src;
    setLoaded(true);
    onLoad?.();
  }, [onLoad, src]);

  const handleError = useCallback(() => {
    if (isVideo) {
      setVideoPosterMissing(true);
      setLoaded(true);
      return;
    }
    if (!triedFallback && fallbackUrl && src !== fallbackUrl) {
      setTriedFallback(true);
      setSrc(fallbackUrl);
    } else {
      setLoaded(true);
    }
  }, [isVideo, triedFallback, fallbackUrl, src]);

  if (isSwf) {
    return (
      <div className={`${className} aspect-[4/3] bg-gradient-to-br from-[#1d1b2d] via-[#161621] to-[#231b2c] flex flex-col items-center justify-center gap-2 text-amber-300/85 p-4`}>
        <Gamepad2 className="w-9 h-9" />
        <span className="text-[11px] font-semibold tracking-wider uppercase text-[#c7c2d2]">Flash (SWF)</span>
      </div>
    );
  }

  if (isVideo && videoPosterMissing) {
    return (
      <div className={`${className} aspect-video bg-[#161621] flex items-center justify-center text-[#4c4b5a]`}>
        <Film className="w-8 h-8 opacity-60" />
      </div>
    );
  }

  const isVisible = loaded && loadedSrcRef.current === src;

  return (
    <div className="relative bg-[#1d1b2d] rounded overflow-hidden">
      {!isVisible && (
        <div className={`${className} ${isVideo ? "aspect-video" : "aspect-square"} bg-[#1d1b2d]`} />
      )}
      {src && (
        <img
          ref={imgRef}
          src={src}
          className={isVisible ? className : "absolute inset-0 w-full h-full object-cover opacity-0"}
          loading="lazy"
          decoding="async"
          alt=""
          onLoad={handleLoad}
          onError={handleError}
        />
      )}
    </div>
  );
};
