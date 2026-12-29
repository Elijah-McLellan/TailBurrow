/** State hook for the Discover (e621 Feeds & Search) tab: feeds CRUD, pagination, favorites, and fullscreen video proxying. */
import { useState, useEffect, useRef, useCallback } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { E621CredInfo, E621Post, Feed, FeedPagingState } from "../types";
import { FEED_PAGE_LIMIT, VIDEO_EXTENSIONS } from "../constants";

const usesNumericOrderPaging = (q: string) => /\border:(?!id(?:_desc)?\b)\S+/i.test(q);
const SUBSCRIPTIONS_FEED_QUERY = "search:subscriptions";
const SUBSCRIPTIONS_SEED_KEY = "e621_subscriptions_feed_seeded_v1";
const hasSubscriptionsQuery = (q: string) => /\bsearch:subscriptions\b/i.test(q);

export function useFeedsState(opts: {
  e621CredInfo: E621CredInfo;
  credWarned: boolean;
  setCredWarned: (v: boolean) => void;
  safeMode: boolean;
  blacklist: string;
  persistSettings: () => void;
  downloadE621Ids: () => Set<number>;
  reloadLibrary: () => Promise<void>;
  toast: (msg: string, type?: "info" | "error" | "success") => void;
}) {
  const {
    e621CredInfo,
    credWarned,
    setCredWarned,
    safeMode,
    blacklist,
    persistSettings,
    downloadE621Ids,
    reloadLibrary,
    toast,
  } = opts;

  const [feeds, setFeeds] = useState<Feed[]>([]);
  const [feedPosts, setFeedPosts] = useState<Record<number, E621Post[]>>({});
  const [loadingFeeds, setLoadingFeeds] = useState<Record<number, boolean>>({});
  const [feedPaging, setFeedPaging] = useState<Record<number, FeedPagingState>>({});
  const [newFeedQuery, setNewFeedQuery] = useState("");
  const [newFeedName, setNewFeedName] = useState("");
  const [selectedFeedId, setSelectedFeedId] = useState<number | null>(null);
  const [showAddFeedModal, setShowAddFeedModal] = useState(false);
  const [editingFeedId, setEditingFeedId] = useState<number | null>(null);
  const [feedSearchInput, setFeedSearchInput] = useState("");
  const [feedSearchQuery, setFeedSearchQuery] = useState("");
  const [feedSearchResults, setFeedSearchResults] = useState<E621Post[]>([]);
  const [feedSearchLoading, setFeedSearchLoading] = useState(false);
  const [feedSearchLoadingMore, setFeedSearchLoadingMore] = useState(false);
  const [feedSearchPaging, setFeedSearchPaging] = useState<FeedPagingState>({
    beforeId: null,
    page: 1,
    done: false,
  });
  const feedSearchLoadingRef = useRef(false);
  const feedSearchPagingRef = useRef<FeedPagingState>({ beforeId: null, page: 1, done: false });
  useEffect(() => {
    feedSearchPagingRef.current = feedSearchPaging;
  }, [feedSearchPaging]);

  const [feedFullscreenVideoSrc, setFeedFullscreenVideoSrc] = useState("");
  const [selectedFeedPost, setSelectedFeedPost] = useState<E621Post | null>(null);
  const [feedPostIndex, setFeedPostIndex] = useState(0);
  const [feedDetailOpen, setFeedDetailOpen] = useState(false);
  const [feedDetailWidth, setFeedDetailWidth] = useState(() =>
    Number(localStorage.getItem("feed_detail_width") || 500),
  );
  const [feedSlideshow, setFeedSlideshow] = useState(false);
  const [feedFadeIn, setFeedFadeIn] = useState(true);
  const [feedImageLoading, setFeedImageLoading] = useState(true);
  const [feedViewerOverlay, setFeedViewerOverlay] = useState(false);
  const [feedActionBusy, setFeedActionBusy] = useState<Record<number, boolean>>({});
  const [feedDrag, setFeedDrag] = useState<{
    id: number;
    ghostX: number;
    ghostY: number;
    ghostWidth: number;
    ghostHeight: number;
    ghostLabel: string;
    insertIndex: number;
  } | null>(null);

  const feedPillRefs = useRef<Map<number, HTMLElement>>(new Map());
  const feedDragStartRef = useRef<{ x: number; y: number; id: number; index: number } | null>(null);
  const feedDragCleanupRef = useRef<(() => void) | null>(null);
  const feedDragRef = useRef(feedDrag);
  useEffect(() => {
    feedDragRef.current = feedDrag;
  }, [feedDrag]);

  const feedsContainerRef = useRef<HTMLDivElement>(null);
  const loadingFeedsRef = useRef<Record<number, boolean>>({});
  const feedPagingRef = useRef<Record<number, FeedPagingState>>({});
  useEffect(() => {
    loadingFeedsRef.current = loadingFeeds;
  }, [loadingFeeds]);
  useEffect(() => {
    feedPagingRef.current = feedPaging;
  }, [feedPaging]);

  const loadFeeds = useCallback(() => {
    try {
      const stored = localStorage.getItem("e621_feeds");
      let parsed: Feed[] = [];
      if (stored) {
        const raw = JSON.parse(stored);
        if (Array.isArray(raw)) parsed = raw;
      }
      const alreadyHasSub = parsed.some((f) => hasSubscriptionsQuery(f.query));
      const seededBefore = localStorage.getItem(SUBSCRIPTIONS_SEED_KEY) === "1";
      if (!alreadyHasSub && (parsed.length === 0 || !seededBefore)) {
        const defaultId = parsed.some((f) => f.id === 1) ? Date.now() : 1;
        const defaultFeed: Feed = {
          id: defaultId,
          name: "Subscriptions",
          query: SUBSCRIPTIONS_FEED_QUERY,
        };
        parsed = [defaultFeed, ...parsed];
        localStorage.setItem("e621_feeds", JSON.stringify(parsed));
        localStorage.setItem(SUBSCRIPTIONS_SEED_KEY, "1");
        persistSettings();
      } else if (alreadyHasSub && !seededBefore) {
        localStorage.setItem(SUBSCRIPTIONS_SEED_KEY, "1");
      }
      setFeeds(parsed);
    } catch (e) {
      console.warn("Failed to load feeds from localStorage:", e);
    }
  }, [persistSettings]);

  const saveFeeds = useCallback(
    (newFeeds: Feed[]) => {
      localStorage.setItem("e621_feeds", JSON.stringify(newFeeds));
      setFeeds(newFeeds);
      persistSettings();
    },
    [persistSettings],
  );

  const invalidateFeed = useCallback((feedId: number) => {
    setFeedPosts((prev) => {
      const copy = { ...prev };
      delete copy[feedId];
      return copy;
    });
    setFeedPaging((prev) => {
      const copy = { ...prev };
      delete copy[feedId];
      return copy;
    });
    const nextPaging = { ...feedPagingRef.current };
    delete nextPaging[feedId];
    feedPagingRef.current = nextPaging;
  }, []);

  const feedsRef = useRef<Feed[]>(feeds);
  feedsRef.current = feeds;

  const invalidateSubscriptionFeeds = useCallback(() => {
    for (const f of feedsRef.current) {
      if (hasSubscriptionsQuery(f.query)) {
        invalidateFeed(f.id);
      }
    }
  }, [invalidateFeed]);

  const removeFeed = useCallback(
    (feedId: number) => {
      saveFeeds(feeds.filter((f) => f.id !== feedId));
      invalidateFeed(feedId);
    },
    [feeds, saveFeeds, invalidateFeed],
  );

  const fetchFeedPosts = useCallback(
    async (feedId: number, query: string, fetchOpts?: { reset?: boolean }) => {
      const reset = fetchOpts?.reset ?? false;
      const keepDetailOpen = feedDetailOpen;
      if (!e621CredInfo.username || !e621CredInfo.has_api_key) {
        if (!credWarned) {
          toast("Set e621 credentials in Settings first.", "error");
          setCredWarned(true);
        }
        return;
      }
      if (loadingFeedsRef.current[feedId]) return;
      const currentPaging = feedPagingRef.current[feedId];
      if (!reset && (currentPaging?.done || /\border:random\b/i.test(query))) return;
      loadingFeedsRef.current = { ...loadingFeedsRef.current, [feedId]: true };
      setLoadingFeeds((prev) => ({ ...prev, [feedId]: true }));
      try {
        const numericMode = usesNumericOrderPaging(query);
        const nextPageNum = reset ? 1 : (currentPaging?.page ?? 1) + 1;
        const pageParam = reset
          ? "1"
          : numericMode
          ? String(nextPageNum)
          : currentPaging?.beforeId
          ? `b${currentPaging.beforeId}`
          : String(nextPageNum);
        const safeQuery = safeMode
          ? query
              .split(/\s+/)
              .filter((t) => !/^-?~?rating:/i.test(t))
              .concat("rating:s")
              .join(" ")
          : query;
        const data = await invoke<{ posts: E621Post[] }>("e621_fetch_posts", {
          tags: safeQuery,
          limit: FEED_PAGE_LIMIT,
          page: pageParam,
          safeMode,
        });
        const rawPosts = data.posts || [];
        const blTags = blacklist?.toLowerCase().split(/[\s\n]+/).filter(Boolean) || [];
        const filteredPosts = rawPosts.filter((post) => {
          if (blTags.length === 0) return true;
          const pTags = [
            ...post.tags.general,
            ...post.tags.species,
            ...post.tags.character,
            ...post.tags.artist,
            ...post.tags.copyright,
            ...post.tags.meta,
            ...post.tags.lore,
          ];
          return !pTags.some((t) => blTags.includes(t));
        });
        let addedNew = 0;
        setFeedPosts((prev) => {
          const existing = reset ? [] : prev[feedId] || [];
          const prevCount = existing.length;
          const uniqueMap = new Map<number, E621Post>();
          [...existing, ...filteredPosts].forEach((p) => uniqueMap.set(p.id, p));
          const merged = Array.from(uniqueMap.values());
          addedNew = merged.length - prevCount;
          return { ...prev, [feedId]: merged };
        });
        const minId = rawPosts.reduce((m, p) => Math.min(m, p.id), Number.POSITIVE_INFINITY);
        const nextBeforeId =
          minId !== Number.POSITIVE_INFINITY
            ? reset
              ? minId
              : Math.min(minId, currentPaging?.beforeId ?? minId)
            : currentPaging?.beforeId ?? null;
        const isDone =
          rawPosts.length === 0 || (!reset && addedNew === 0 && rawPosts.length < FEED_PAGE_LIMIT / 2);
        const nextPaging: FeedPagingState = { beforeId: nextBeforeId, page: nextPageNum, done: isDone };
        feedPagingRef.current = { ...feedPagingRef.current, [feedId]: nextPaging };
        setFeedPaging((prev) => ({ ...prev, [feedId]: nextPaging }));
        if (reset && keepDetailOpen) {
          setFeedPostIndex(0);
          setSelectedFeedPost(filteredPosts[0] ?? null);
        }
      } catch (e) {
        console.error("Error fetching feed:", e);
        toast("Error fetching feed: " + (e instanceof Error ? e.message : String(e)), "error");
      } finally {
        loadingFeedsRef.current = { ...loadingFeedsRef.current, [feedId]: false };
        setLoadingFeeds((prev) => ({ ...prev, [feedId]: false }));
      }
    },
    [e621CredInfo, credWarned, setCredWarned, safeMode, blacklist, feedDetailOpen, toast],
  );

  const searchFeedPosts = useCallback(
    async (query: string, searchOpts?: { loadMore?: boolean }) => {
      const loadMore = searchOpts?.loadMore ?? false;
      if (!e621CredInfo.username || !e621CredInfo.has_api_key) {
        if (!credWarned) {
          toast("Set e621 credentials in Settings first.", "error");
          setCredWarned(true);
        }
        return;
      }
      const q = query.trim();
      if (!q) return;
      if (loadMore) {
        if (
          feedSearchLoadingRef.current ||
          feedSearchPagingRef.current.done ||
          /\border:random\b/i.test(q)
        ) {
          return;
        }
        feedSearchLoadingRef.current = true;
        setFeedSearchLoadingMore(true);
      } else {
        setFeedSearchQuery(q);
        setFeedSearchLoading(true);
        setFeedSearchResults([]);
        setSelectedFeedId(null);
        setFeedPostIndex(0);
        feedSearchLoadingRef.current = true;
        const initialPaging: FeedPagingState = { beforeId: null, page: 1, done: false };
        feedSearchPagingRef.current = initialPaging;
        setFeedSearchPaging(initialPaging);
      }

      const keepDetailOpen = feedDetailOpen;
      try {
        const numericMode = usesNumericOrderPaging(q);
        const prevPaging = feedSearchPagingRef.current;
        const nextPageNum = loadMore ? (prevPaging.page ?? 1) + 1 : 1;
        const pageParam = !loadMore
          ? "1"
          : numericMode
          ? String(nextPageNum)
          : prevPaging.beforeId
          ? `b${prevPaging.beforeId}`
          : String(nextPageNum);
        const safeQuery = safeMode
          ? q
              .split(/\s+/)
              .filter((t) => !/^-?rating:/i.test(t))
              .concat("rating:s")
              .join(" ")
          : q;
        const data = await invoke<{ posts: E621Post[] }>("e621_fetch_posts", {
          tags: safeQuery,
          limit: FEED_PAGE_LIMIT,
          page: pageParam,
          safeMode,
        });
        const rawPosts = data.posts || [];
        const blTags = blacklist?.toLowerCase().split(/[\s\n]+/).filter(Boolean) || [];
        const filteredPosts = rawPosts.filter((post) => {
          if (blTags.length === 0) return true;
          const pTags = [
            ...post.tags.general,
            ...post.tags.species,
            ...post.tags.character,
            ...post.tags.artist,
            ...post.tags.copyright,
            ...post.tags.meta,
            ...post.tags.lore,
          ];
          return !pTags.some((t) => blTags.includes(t));
        });
        let addedNew = 0;
        setFeedSearchResults((prev) => {
          const base = loadMore ? prev : [];
          const uniqueMap = new Map<number, E621Post>();
          [...base, ...filteredPosts].forEach((p) => uniqueMap.set(p.id, p));
          const merged = Array.from(uniqueMap.values());
          addedNew = merged.length - base.length;
          return merged;
        });
        const minId = rawPosts.reduce((m, p) => Math.min(m, p.id), Number.POSITIVE_INFINITY);
        const nextBeforeId =
          minId !== Number.POSITIVE_INFINITY
            ? !loadMore
              ? minId
              : Math.min(minId, prevPaging.beforeId ?? minId)
            : prevPaging.beforeId;
        const isDone =
          rawPosts.length === 0 || (loadMore && addedNew === 0 && rawPosts.length < FEED_PAGE_LIMIT / 2);
        const nextPaging: FeedPagingState = { beforeId: nextBeforeId, page: nextPageNum, done: isDone };
        feedSearchPagingRef.current = nextPaging;
        setFeedSearchPaging(nextPaging);
        if (!loadMore && keepDetailOpen) setSelectedFeedPost(filteredPosts[0] ?? null);
      } catch (e) {
        if (!loadMore && keepDetailOpen) setSelectedFeedPost(null);
        toast("Search error: " + (e instanceof Error ? e.message : String(e)), "error");
      } finally {
        feedSearchLoadingRef.current = false;
        setFeedSearchLoading(false);
        setFeedSearchLoadingMore(false);
      }
    },
    [e621CredInfo, credWarned, setCredWarned, safeMode, blacklist, feedDetailOpen, toast],
  );

  const ensureFavorite = useCallback(
    async (feedId: number, post: E621Post) => {
      const id = post.id;
      const isFav = post.is_favorited;
      try {
        setFeedActionBusy((prev) => ({ ...prev, [id]: true }));
        if (isFav) {
          await invoke("e621_unfavorite", { postId: id });
          const upd = (p: E621Post) => (p.id === id ? { ...p, is_favorited: false } : p);
          if (feedId === -1) setFeedSearchResults((prev) => prev.map(upd));
          else setFeedPosts((prev) => ({ ...prev, [feedId]: (prev[feedId] || []).map(upd) }));
          setSelectedFeedPost((prev) => (prev && prev.id === id ? { ...prev, is_favorited: false } : prev));
        } else {
          if (!downloadE621Ids().has(id)) {
            if (!post.file.url) throw new Error("This post has no original file URL (deleted/blocked).");
            await invoke("add_e621_post", {
              post: {
                id: post.id,
                file_url: post.file.url,
                file_ext: post.file.ext,
                file_md5: post.file.md5,
                rating: post.rating,
                fav_count: post.fav_count,
                score_total: post.score.total,
                created_at: post.created_at,
                sources: post.sources || [],
                pools: post.pools || [],
                tags: {
                  general: post.tags.general,
                  species: post.tags.species,
                  character: post.tags.character,
                  artist: post.tags.artist,
                  meta: post.tags.meta,
                  lore: post.tags.lore,
                  copyright: post.tags.copyright,
                },
              },
            });
            await reloadLibrary();
          }
          await invoke("e621_favorite", { postId: id });
          const upd = (p: E621Post) => (p.id === id ? { ...p, is_favorited: true } : p);
          if (feedId === -1) setFeedSearchResults((prev) => prev.map(upd));
          else setFeedPosts((prev) => ({ ...prev, [feedId]: (prev[feedId] || []).map(upd) }));
          setSelectedFeedPost((prev) => (prev && prev.id === id ? { ...prev, is_favorited: true } : prev));
        }
      } catch (e) {
        toast(e instanceof Error ? e.message : String(e), "error");
      } finally {
        setFeedActionBusy((prev) => ({ ...prev, [id]: false }));
      }
    },
    [downloadE621Ids, reloadLibrary, toast],
  );

  const getCurrentFeedPosts = useCallback(() => {
    return feedSearchInput && feedSearchInput.trim() === feedSearchQuery && feedSearchResults.length > 0
      ? feedSearchResults
      : selectedFeedId && feedPosts[selectedFeedId]
      ? feedPosts[selectedFeedId]
      : [];
  }, [feedSearchInput, feedSearchQuery, feedSearchResults, selectedFeedId, feedPosts]);

  const goToNextFeedPost = useCallback(() => {
    setFeedFadeIn(false);
    setTimeout(() => {
      setFeedPostIndex((prev) => {
        const posts = getCurrentFeedPosts();
        if (posts.length === 0) return 0;
        const nextIndex = (prev + 1) % posts.length;
        setSelectedFeedPost(posts[nextIndex]);
        return nextIndex;
      });
      requestAnimationFrame(() => setFeedFadeIn(true));
    }, 200);
  }, [getCurrentFeedPosts]);

  const goToPrevFeedPost = useCallback(() => {
    setFeedFadeIn(false);
    setTimeout(() => {
      setFeedPostIndex((prev) => {
        const posts = getCurrentFeedPosts();
        if (posts.length === 0) return 0;
        const prevIndex = (prev - 1 + posts.length) % posts.length;
        setSelectedFeedPost(posts[prevIndex]);
        return prevIndex;
      });
      requestAnimationFrame(() => setFeedFadeIn(true));
    }, 200);
  }, [getCurrentFeedPosts]);

  // Auto-select first post when switching feeds with detail pane open
  const prevFeedIdRef = useRef(selectedFeedId);
  const pendingFeedSelectRef = useRef<number | null>(null);
  useEffect(() => {
    if (selectedFeedId === null || feedSearchInput) return;
    const feedChanged = prevFeedIdRef.current !== selectedFeedId;
    prevFeedIdRef.current = selectedFeedId;
    if (feedChanged && feedDetailOpen) pendingFeedSelectRef.current = selectedFeedId;
    if (pendingFeedSelectRef.current !== selectedFeedId) return;
    const posts = feedPosts[selectedFeedId];
    if (posts && posts.length > 0) {
      setFeedPostIndex(0);
      setSelectedFeedPost(posts[0]);
      pendingFeedSelectRef.current = null;
    }
  }, [selectedFeedId, feedPosts, feedSearchInput, feedDetailOpen]);

  // Proxy fullscreen Discover video through local MediaServer so looping plays smoothly from disk/RAM
  useEffect(() => {
    if (!feedViewerOverlay || !selectedFeedPost) {
      setFeedFullscreenVideoSrc("");
      return;
    }
    const isVid = VIDEO_EXTENSIONS.includes((selectedFeedPost.file.ext || "").toLowerCase());
    if (!isVid) {
      setFeedFullscreenVideoSrc("");
      return;
    }
    const mediaUrl = selectedFeedPost.file.url || selectedFeedPost.sample.url;
    if (!mediaUrl) {
      setFeedFullscreenVideoSrc("");
      return;
    }
    let active = true;
    invoke<string>("proxy_remote_media", { url: mediaUrl })
      .then(async (localPath) => {
        if (!active) return;
        try {
          const httpUrl = await invoke<string | null>("get_media_url", { path: localPath });
          if (active && httpUrl) {
            setFeedFullscreenVideoSrc(httpUrl);
            return;
          }
        } catch {
          /* fall through */
        }
        if (active) setFeedFullscreenVideoSrc(mediaUrl);
      })
      .catch(() => {
        if (active) setFeedFullscreenVideoSrc(mediaUrl);
      });
    return () => {
      active = false;
    };
  }, [feedViewerOverlay, selectedFeedPost?.id]);

  const clearFeedResults = useCallback(() => {
    setFeedPosts({});
    setFeedPaging({});
    feedPagingRef.current = {};
    setFeedSearchResults([]);
    setFeedSearchQuery("");
    feedSearchPagingRef.current = { beforeId: null, page: 0, done: false };
    setFeedSearchPaging({ beforeId: null, page: 0, done: false });
    setSelectedFeedPost(null);
    setFeedDetailOpen(false);
    setFeedViewerOverlay(false);
  }, []);

  // Purge cached Discover posts whenever Safe Mode toggles so NSFW posts never survive into Safe Mode
  useEffect(() => {
    clearFeedResults();
  }, [safeMode, clearFeedResults]);

  const resetFeeds = useCallback((closeDetail = false) => {
    setFeeds([]);
    setFeedPosts({});
    setFeedPaging({});
    feedPagingRef.current = {};
    setFeedSearchResults([]);
    setFeedSearchQuery("");
    setSelectedFeedId(null);
    setSelectedFeedPost(null);
    setFeedSearchInput("");
    if (closeDetail) {
      setFeedDetailOpen(false);
      setFeedViewerOverlay(false);
    }
  }, []);

  return {
    feeds, setFeeds,
    feedPosts, setFeedPosts,
    loadingFeeds, setLoadingFeeds,
    feedPaging, setFeedPaging,
    newFeedQuery, setNewFeedQuery,
    newFeedName, setNewFeedName,
    selectedFeedId, setSelectedFeedId,
    showAddFeedModal, setShowAddFeedModal,
    editingFeedId, setEditingFeedId,
    feedSearchInput, setFeedSearchInput,
    feedSearchQuery, setFeedSearchQuery,
    feedSearchResults, setFeedSearchResults,
    feedSearchLoading, feedSearchLoadingMore, feedSearchPaging,
    feedFullscreenVideoSrc,
    selectedFeedPost, setSelectedFeedPost,
    feedPostIndex, setFeedPostIndex,
    feedDetailOpen, setFeedDetailOpen,
    feedDetailWidth, setFeedDetailWidth,
    feedSlideshow, setFeedSlideshow,
    feedFadeIn, setFeedFadeIn,
    feedImageLoading, setFeedImageLoading,
    feedViewerOverlay, setFeedViewerOverlay,
    feedActionBusy,
    feedDrag, setFeedDrag,
    feedPillRefs, feedDragStartRef, feedDragCleanupRef, feedDragRef,
    feedsContainerRef,
    loadFeeds, saveFeeds, invalidateFeed, invalidateSubscriptionFeeds, removeFeed, resetFeeds, clearFeedResults,
    fetchFeedPosts, searchFeedPosts, ensureFavorite,
    getCurrentFeedPosts, goToNextFeedPost, goToPrevFeedPost,
  };
}
