/** Comic/pool cover card displaying first page preview, bookmark badge, and progress. */
import { useState, useEffect, useRef } from "react";
import { invoke, convertFileSrc } from "@tauri-apps/api/core";
import { BookOpen } from "lucide-react";
import type { PoolInfo } from "../types";

export const PoolCover = ({ pool }: { pool: PoolInfo }) => {
  const [src, setSrc] = useState("");
  const [usingLocal, setUsingLocal] = useState(false);
  const [proxyPending, setProxyPending] = useState(true);
  const [error, setError] = useState(false);
  const remoteFailedRef = useRef(false);

  useEffect(() => {
    remoteFailedRef.current = false;
    if (!pool.cover_url) {
      setSrc("");
      setUsingLocal(false);
      setProxyPending(false);
      setError(false);
      return;
    }

    let active = true;
    setSrc(pool.cover_url);
    setUsingLocal(false);
    setProxyPending(true);
    setError(false);

    invoke<string>("proxy_remote_media", { url: pool.cover_url })
      .then(localPath => {
        if (!active) return;
        setProxyPending(false);
        remoteFailedRef.current = false;
        const localSrc = convertFileSrc(localPath);
        if (localSrc) {
          setSrc(localSrc);
          setUsingLocal(true);
          setError(false);
        }
      })
      .catch(() => {
        if (!active) return;
        setProxyPending(false);
        setSrc(pool.cover_url);
        setUsingLocal(false);
        if (remoteFailedRef.current) setError(true);
      });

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
      onError={() => {
        if (usingLocal) {
          setSrc(pool.cover_url);
          setUsingLocal(false);
          setError(false);
        } else {
          remoteFailedRef.current = true;
          if (!proxyPending) setError(true);
        }
      }}
    />
  );
};
