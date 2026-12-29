/** e621 artist following state backed by https://e621.net/tag_subscriptions (artists only). */
import { useState, useEffect, useCallback, useMemo, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { E621CredInfo, E621FollowResult, E621TagSubscription } from "../types";

export function normalizeArtistTag(tag: string): string {
  return tag.trim().toLowerCase().replace(/\s+/g, "_");
}

export function useFollowedArtists(opts: {
  e621CredInfo: E621CredInfo;
  isLocked: boolean;
  libraryRoot: string;
  onSubscriptionsChanged?: () => void;
  toast: (msg: string, type?: "info" | "error" | "success") => void;
}) {
  const { e621CredInfo, isLocked, libraryRoot, onSubscriptionsChanged, toast } = opts;

  const [subscriptions, setSubscriptions] = useState<E621TagSubscription[]>([]);
  const [loading, setLoading] = useState(false);
  const [busyArtists, setBusyArtists] = useState<Record<string, boolean>>({});
  // Maps local/aliased artist tag -> canonical e621 tag_name returned when following
  const [aliasMap, setAliasMap] = useState<Record<string, string>>({});
  const busyRef = useRef<Record<string, boolean>>({});

  const followedMap = useMemo(() => {
    const map = new Map<string, E621TagSubscription>();
    for (const sub of subscriptions) {
      map.set(normalizeArtistTag(sub.tag_name), sub);
    }
    return map;
  }, [subscriptions]);

  const artistCount = useMemo(
    () => subscriptions.filter((s) => s.category === 1).length,
    [subscriptions],
  );

  const resolveSubscription = useCallback(
    (artistTag: string): E621TagSubscription | undefined => {
      const norm = normalizeArtistTag(artistTag);
      const direct = followedMap.get(norm);
      if (direct) return direct;
      const aliased = aliasMap[norm];
      return aliased ? followedMap.get(aliased) : undefined;
    },
    [followedMap, aliasMap],
  );

  const isFollowed = useCallback(
    (artistTag: string): boolean => !!resolveSubscription(artistTag),
    [resolveSubscription],
  );

  const clearSubscriptions = useCallback(() => {
    setSubscriptions([]);
    setAliasMap({});
    setBusyArtists({});
    busyRef.current = {};
  }, []);

  const refreshSubscriptions = useCallback(async () => {
    if (!e621CredInfo.has_api_key || !e621CredInfo.username || isLocked || !libraryRoot) {
      setSubscriptions([]);
      return;
    }
    setLoading(true);
    try {
      const list = await invoke<E621TagSubscription[]>("e621_list_tag_subscriptions");
      setSubscriptions(Array.isArray(list) ? list : []);
    } catch (e) {
      console.warn("Failed to load e621 tag subscriptions:", e);
    } finally {
      setLoading(false);
    }
  }, [e621CredInfo.has_api_key, e621CredInfo.username, isLocked, libraryRoot]);

  useEffect(() => {
    if (!e621CredInfo.has_api_key || !e621CredInfo.username || isLocked || !libraryRoot) {
      setSubscriptions([]);
      return;
    }
    refreshSubscriptions();
  }, [e621CredInfo.has_api_key, e621CredInfo.username, isLocked, libraryRoot, refreshSubscriptions]);

  const toggleFollowArtist = useCallback(
    async (artistTag: string) => {
      if (!e621CredInfo.has_api_key || !e621CredInfo.username) {
        toast("Set e621 credentials in Settings first to follow artists.", "error");
        return;
      }
      const norm = normalizeArtistTag(artistTag);
      if (!norm || busyRef.current[norm]) return;

      busyRef.current = { ...busyRef.current, [norm]: true };
      setBusyArtists((prev) => ({ ...prev, [norm]: true }));
      try {
        const existing = resolveSubscription(norm);
        if (existing) {
          await invoke("e621_unfollow_artist", { subscriptionId: existing.id });
          setSubscriptions((prev) => prev.filter((s) => s.id !== existing.id));
          onSubscriptionsChanged?.();
          toast(`Unfollowed ${existing.tag_name}.`, "info");
        } else {
          const res = await invoke<E621FollowResult>("e621_follow_artist", { tagName: norm });
          if (res.subscription) {
            const added = res.subscription;
            const resolvedNorm = normalizeArtistTag(added.tag_name);
            if (resolvedNorm !== norm) {
              setAliasMap((prev) => ({ ...prev, [norm]: resolvedNorm }));
            }
            setSubscriptions((prev) => {
              const filtered = prev.filter((s) => s.id !== added.id && normalizeArtistTag(s.tag_name) !== resolvedNorm);
              return [...filtered, added];
            });
            onSubscriptionsChanged?.();
            toast(res.message, "success");
          } else if (res.already_followed) {
            await refreshSubscriptions();
            const resolvedNorm = normalizeArtistTag(res.resolved_tag);
            if (resolvedNorm && resolvedNorm !== norm) {
              setAliasMap((prev) => ({ ...prev, [norm]: resolvedNorm }));
            }
            toast(res.message, "info");
          }
        }
      } catch (e) {
        toast(e instanceof Error ? e.message : String(e), "error");
      } finally {
        const nextBusy = { ...busyRef.current };
        delete nextBusy[norm];
        busyRef.current = nextBusy;
        setBusyArtists((prev) => {
          const copy = { ...prev };
          delete copy[norm];
          return copy;
        });
      }
    },
    [e621CredInfo.has_api_key, e621CredInfo.username, resolveSubscription, onSubscriptionsChanged, refreshSubscriptions, toast],
  );

  return {
    subscriptions,
    artistCount,
    loading,
    busyArtists,
    isFollowed,
    refreshSubscriptions,
    toggleFollowArtist,
    clearSubscriptions,
  };
}
