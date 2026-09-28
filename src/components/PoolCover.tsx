import { useState, useEffect } from "react";
import { invoke, convertFileSrc } from "@tauri-apps/api/core";
import { BookOpen } from "lucide-react";
import type { PoolInfo } from "../types";

export const PoolCover = ({ pool }: { pool: PoolInfo }) => {
  const [src, setSrc] = useState("");
  const [error, setError] = useState(false);

  useEffect(() => {
    if (!pool.cover_url) return;
    setError(false);
    let active = true;
    invoke<string>("proxy_remote_media", { url: pool.cover_url })
      .then(localPath => { if (active) { const s = convertFileSrc(localPath); if (s) setSrc(s); } })
      .catch(() => { if (active) setSrc(pool.cover_url); });
    return () => { active = false; };
  }, [pool.cover_url]);

  if (!pool.cover_url || error) {
    return (
      <div className="w-full aspect-[3/4] flex items-center justify-center bg-[#1d1b2d]">
        <BookOpen className="w-12 h-12 opacity-30" />
      </div>
    );
  }

  return (
    <img
      src={src || pool.cover_url}
      alt={pool.name}
      className="w-full h-auto object-cover"
      loading="lazy"
      referrerPolicy="no-referrer"
      onError={() => setError(true)}
    />
  );
};
