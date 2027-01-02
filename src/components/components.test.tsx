// @vitest-environment jsdom
/** React component render & interaction smoke tests (catches hook violations and runtime crashes). */
import React from "react";
import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { render, screen, fireEvent, cleanup, waitFor } from "@testing-library/react";

const invokeMock = vi.fn();
const listenMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
  convertFileSrc: (p: string) => `asset://localhost/${p}`,
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => listenMock(...args),
}));

vi.mock("@tauri-apps/plugin-opener", () => ({
  openUrl: vi.fn(),
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn(),
  save: vi.fn(),
}));

import { TagSection } from "./TagSection";
import { StatsTab } from "./StatsTab";
import { FeedsPanel } from "./FeedsPanel";
import { LibraryPanel } from "./LibraryPanel";
import { ComicsPanel } from "./ComicsPanel";
import { SecuritySettingsTab } from "./settings/SecuritySettingsTab";
import { MaintenanceSettingsTab } from "./settings/MaintenanceSettingsTab";
import { LibraryCollectionsBar } from "./LibraryCollectionsBar";
import { CollectionPickerModal } from "./CollectionPickerModal";
import { FollowedArtistsModal } from "./FollowedArtistsModal";
import type { LibraryDetailedStats, LibraryItem, Feed } from "../types";

beforeEach(() => {
  invokeMock.mockReset();
  listenMock.mockReset();
  listenMock.mockResolvedValue(() => {});
});

afterEach(() => {
  cleanup();
});

describe("TagSection", () => {
  it("renders artist follow controls while skipping deny-listed pseudo-artists", () => {
    const onTagClick = vi.fn();
    const onToggleFollow = vi.fn();
    render(
      <TagSection
        title="Artists"
        tags={["cool_artist", "followed_artist", "conditional_dnp", "unknown_artist"]}
        color="text-yellow-400"
        onTagClick={onTagClick}
        isFollowed={(t) => t === "followed_artist"}
        onToggleFollow={onToggleFollow}
        denyList={["conditional_dnp", "unknown_artist"]}
      />,
    );

    const followBtn = screen.getByTitle("Follow cool_artist on e621");
    const unfollowBtn = screen.getByTitle("Following followed_artist on e621 — click to unfollow");
    expect(followBtn).toBeTruthy();
    expect(unfollowBtn).toBeTruthy();
    expect(screen.queryByTitle(/conditional_dnp/i)).toBeNull();
    expect(screen.queryByTitle(/unknown_artist/i)).toBeNull();

    fireEvent.click(followBtn);
    expect(onToggleFollow).toHaveBeenCalledWith("cool_artist");

    fireEvent.click(screen.getByText("cool_artist"));
    expect(onTagClick).toHaveBeenCalledWith("cool_artist");
  });
});

describe("StatsTab", () => {
  it("displays Comics (Pools) card, hides Hall of Fame, and marks followed artists", async () => {
    const mockStats: LibraryDetailedStats = {
      total_items: 1200,
      trashed_items: 4,
      total_images: 1000,
      total_gifs: 120,
      total_videos: 80,
      unique_tags: 4500,
      unique_artists: 210,
      total_pools: 37,
      avg_tags_per_item: 22.5,
      avg_score: 145,
      media_bytes: 512 * 1024 * 1024,
      thumb_cache_bytes: 20 * 1024 * 1024,
      remote_cache_bytes: 5 * 1024 * 1024,
      rating_safe: 800,
      rating_questionable: 250,
      rating_explicit: 150,
      by_source: [{ name: "e621", count: 1200 }],
      by_format: [{ name: "png", count: 1000 }],
      added_by_month: [{ label: "2026-11", count: 600 }, { label: "2026-12", count: 600 }],
      created_by_year: [{ label: "2025", count: 500 }, { label: "2026", count: 700 }],
      top_artists: [{ name: "star_artist", count: 42 }],
      top_general_tags: [{ name: "canine", count: 300 }],
      top_species: [{ name: "fox", count: 200 }],
      top_characters: [],
      unusual_tags: [],
      one_off_tags: [],
      highest_scored: { item_id: 1, source_id: "10", artist: "star_artist", ext: "png", value: 999 },
      most_favorited: { item_id: 1, source_id: "10", artist: "star_artist", ext: "png", value: 888 },
      most_tagged: { item_id: 1, source_id: "10", artist: "star_artist", ext: "png", value: 77 },
      cached: true,
      disk_usage_pending: false,
    };
    invokeMock.mockResolvedValue(mockStats);

    const onSearchTag = vi.fn();
    render(
      <StatsTab
        safeMode={false}
        libraryRoot="/tmp/lib"
        onSearchTag={onSearchTag}
        isFollowedArtist={(a) => a === "star_artist"}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText("Comics (Pools)")).toBeTruthy();
    });
    expect(screen.getByText("37")).toBeTruthy();
    expect(screen.queryByText("Library Hall of Fame")).toBeNull();
    expect(screen.getByTitle("Following on e621")).toBeTruthy();

    fireEvent.click(screen.getByText("star_artist"));
    expect(onSearchTag).toHaveBeenCalledWith("star_artist");
  });
});

describe("FeedsPanel", () => {
  it("renders default Subscriptions feed pill and empty prompt without hook errors", () => {
    const subFeed: Feed = { id: 1, name: "Subscriptions", query: "search:subscriptions" };
    render(
      <FeedsPanel
        feeds={[subFeed]}
        feedPosts={{ 1: [] }}
        loadingFeeds={{}}
        feedPaging={{ 1: { beforeId: null, page: 1, done: true } }}
        selectedFeedId={1}
        feedSearchInput=""
        feedSearchQuery=""
        feedSearchResults={[]}
        feedSearchLoading={false}
        feedSearchLoadingMore={false}
        feedSearchDone={false}
        feedDetailOpen={false}
        feedDetailWidth={420}
        selectedFeedPost={null}
        feedPostIndex={0}
        feedSlideshow={false}
        feedFadeIn={true}
        feedImageLoading={false}
        feedViewerOverlay={false}
        showSpeedSlider={false}
        feedActionBusy={{}}
        gridColumns={4}
        slideshowSpeed={5000}
        autoMuteVideos={false}
        waitForVideoEnd={true}
        globalMute={false}
        e621CredInfo={{ username: "tester", has_api_key: true }}
        downloadedE621Ids={new Set()}
        feedDrag={null}
        showAddFeedModal={false}
        newFeedName=""
        newFeedQuery=""
        editingFeedId={null}
        setFeedSearchInput={vi.fn()}
        setFeedSearchQuery={vi.fn()}
        setFeedSearchResults={vi.fn()}
        setSelectedFeedId={vi.fn()}
        setFeedDetailOpen={vi.fn()}
        setFeedDetailWidth={vi.fn()}
        setSelectedFeedPost={vi.fn()}
        setFeedPostIndex={vi.fn()}
        setFeedSlideshow={vi.fn()}
        setFeedFadeIn={vi.fn()}
        setFeedImageLoading={vi.fn()}
        setFeedViewerOverlay={vi.fn()}
        setShowSpeedSlider={vi.fn()}
        setShowAddFeedModal={vi.fn()}
        setNewFeedName={vi.fn()}
        setNewFeedQuery={vi.fn()}
        setEditingFeedId={vi.fn()}
        setFeedDrag={vi.fn()}
        fetchFeedPosts={vi.fn().mockResolvedValue(undefined)}
        searchFeedPosts={vi.fn().mockResolvedValue(undefined)}
        removeFeed={vi.fn()}
        invalidateFeed={vi.fn()}
        saveFeeds={vi.fn()}
        ensureFavorite={vi.fn().mockResolvedValue(undefined)}
        goToPrevFeedPost={vi.fn()}
        goToNextFeedPost={vi.fn()}
        openExternalUrl={vi.fn()}
        feedsContainerRef={React.createRef()}
        feedPillRefs={{ current: new Map() }}
        speedSliderRef={React.createRef()}
        feedDetailVideoRef={React.createRef()}
        feedFullscreenVideoRef={React.createRef()}
        savedFeedVideoTimeRef={{ current: 0 }}
        feedDragStartRef={{ current: null }}
        feedDragRef={{ current: null }}
        feedDragCleanupRef={{ current: null }}
        setSlideshowSpeed={vi.fn()}
        toast={vi.fn()}
        setAutoMuteVideos={vi.fn()}
        setWaitForVideoEnd={vi.fn()}
        isFollowedArtist={() => false}
        busyFollowArtists={{}}
        onToggleFollowArtist={vi.fn().mockResolvedValue(undefined)}
        followedArtistCount={5}
      />,
    );

    expect(screen.getByText("Subscriptions")).toBeTruthy();
    expect(screen.getByText("5")).toBeTruthy();
    expect(screen.getByText("No subscription posts found")).toBeTruthy();
  });
});

describe("LibraryPanel", () => {
  it("renders detail pane with artist Follow button for a local library item", () => {
    invokeMock.mockResolvedValue({ parent: null, children: [] });
    const sampleItem: LibraryItem = {
      item_id: 1,
      source: "e621",
      source_id: "999",
      url: "asset://localhost/media/1.png",
      thumbUrl: "asset://localhost/thumbs/1.jpg",
      ext: "png",
      tags: ["solo_artist", "fox"],
      artist: ["solo_artist"],
      sources: ["https://e621.net/posts/999"],
      rating: "s",
      fav_count: 10,
      score: { total: 25 },
      timestamp: "2026-12-01T00:00:00Z",
      file_rel: "media/1.png",
      tags_general: ["fox"],
      tags_artist: ["solo_artist"],
      tags_copyright: [],
      tags_character: [],
      tags_species: [],
      tags_meta: [],
      tags_lore: [],
    };
    const onToggleFollow = vi.fn().mockResolvedValue(undefined);

    render(
      <LibraryPanel
        items={[sampleItem]}
        currentIndex={0}
        currentItem={sampleItem}
        itemCount={1}
        gridScrollRef={React.createRef()}
        initialLoading={false}
        isSearching={false}
        isLoadingMore={false}
        hasMoreItems={false}
        libraryDetailOpen={true}
        libraryDetailWidth={420}
        currentPostPools={[]}
        selectedItemIds={new Set()}
        showBulkTagModal={false}
        bulkTagInput=""
        bulkTagMode="add"
        gridColumns={4}
        fadeIn={true}
        imageLoading={false}
        isSlideshow={false}
        slideshowSpeed={5000}
        autoMuteVideos={false}
        waitForVideoEnd={true}
        globalMute={false}
        viewerOverlay={false}
        showSpeedSlider={false}
        setLibraryDetailOpen={vi.fn()}
        setSelectedItemIds={vi.fn()}
        setShowBulkTagModal={vi.fn()}
        setBulkTagInput={vi.fn()}
        setBulkTagMode={vi.fn()}
        setShowSettings={vi.fn()}
        setImageLoading={vi.fn()}
        setIsSlideshow={vi.fn()}
        setSlideshowSpeed={vi.fn()}
        setAutoMuteVideos={vi.fn()}
        setWaitForVideoEnd={vi.fn()}
        setShowSpeedSlider={vi.fn()}
        setViewerOverlay={vi.fn()}
        setActiveTab={vi.fn()}
        setConfirmModal={vi.fn()}
        onImageContextMenu={vi.fn()}
        loadMoreItems={vi.fn().mockResolvedValue(undefined)}
        goToPrev={vi.fn()}
        goToNext={vi.fn()}
        handleItemSelect={vi.fn()}
        handleGridClick={vi.fn()}
        handleLibraryDetailResize={vi.fn()}
        selectAll={vi.fn()}
        deselectAll={vi.fn()}
        openEditModal={vi.fn()}
        bulkTrash={vi.fn().mockResolvedValue(undefined)}
        exportSelectedZip={vi.fn().mockResolvedValue(undefined)}
        exportingZip={false}
        zipProgress={null}
        deleteCurrentItem={vi.fn().mockResolvedValue(undefined)}
        openPool={vi.fn().mockResolvedValue(undefined)}
        toggleTagAndSearch={vi.fn()}
        detailVideoRef={React.createRef()}
        fullscreenVideoRef={React.createRef()}
        savedVideoTimeRef={{ current: 0 }}
        speedSliderRef={React.createRef()}
        openExternalUrl={vi.fn()}
        isVideo={false}
        safeMode={false}
        isFollowedArtist={() => false}
        busyFollowArtists={{}}
        onToggleFollowArtist={onToggleFollow}
        onJumpToLocalItem={vi.fn()}
        toast={vi.fn()}
      />,
    );

    const followHeaderBtn = screen.getByText("Follow");
    fireEvent.click(followHeaderBtn);
    expect(onToggleFollow).toHaveBeenCalledWith("solo_artist");
  });
});

describe("ComicsPanel", () => {
  it("renders comics grid and empty bookmarked filter state cleanly", () => {
    render(
      <ComicsPanel
        activeTab="comics"
        selectedPool={null}
        autoPoolSyncing={false}
        poolPosts={[]}
        poolPostsLoading={false}
        poolPostsTotal={0}
        poolPostsLoadingMore={false}
        filteredPools={[]}
        visiblePools={[]}
        bookmarkedOnly={true}
        setBookmarkedOnly={vi.fn()}
        comicScale={100}
        comicAutoscroll={false}
        comicAutoscrollSpeed={1}
        readingMode="strip"
        currentPageIndex={0}
        comicProgress={{}}
        setComicScale={vi.fn()}
        setComicAutoscroll={vi.fn()}
        setComicAutoscrollSpeed={vi.fn()}
        setReadingMode={vi.fn()}
        updateCurrentPage={vi.fn()}
        toggleBookmarkPage={vi.fn()}
        goToPrevComicPage={vi.fn()}
        goToNextComicPage={vi.fn()}
        loadMoreComics={vi.fn()}
        openPool={vi.fn().mockResolvedValue(undefined)}
        closePool={vi.fn()}
        loadMorePoolPosts={vi.fn().mockResolvedValue(undefined)}
        comicContainerRef={React.createRef()}
      />,
    );

    expect(screen.getByText(/No bookmarked comics/i)).toBeTruthy();
  });
});

describe("SecuritySettingsTab", () => {
  it("hides Remove button until a Safe Mode PIN is actually set", async () => {
    invokeMock.mockResolvedValue(false);
    render(
      <SecuritySettingsTab
        hasLock={true}
        lockNewPin=""
        setLockNewPin={vi.fn()}
        lockConfirmPin=""
        setLockConfirmPin={vi.fn()}
        lockRemovePin=""
        setLockRemovePin={vi.fn()}
        safePinInput=""
        setSafePinInput={vi.fn()}
        handleSetLock={vi.fn().mockResolvedValue(undefined)}
        handleRemoveLock={vi.fn().mockResolvedValue(undefined)}
        toast={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith("has_safe_pin");
    });
    expect(screen.queryByRole("button", { name: "Remove" })).toBeNull();
    expect(screen.getByRole("button", { name: "Set" })).toBeTruthy();
  });
});

describe("LibraryCollectionsBar & CollectionPickerModal", () => {
  it("renders collection and saved search pills and triggers selection callbacks", () => {
    const onSelectCollection = vi.fn();
    const onApplySavedSearch = vi.fn();
    render(
      <LibraryCollectionsBar
        open={true}
        collections={[{ collection_id: 1, name: "Wallpapers", slug: "wallpapers", item_count: 12, created_at: "2026-01-01" }]}
        savedSearches={[{ search_id: 2, name: "Top Foxes", query: "fox score:>100", created_at: "2026-01-01" }]}
        selectedTags={[]}
        searchTags=""
        onSelectCollection={onSelectCollection}
        onApplySavedSearch={onApplySavedSearch}
        onCreateCollection={vi.fn().mockResolvedValue(null)}
        onDeleteCollection={vi.fn().mockResolvedValue(undefined)}
        onCreateSavedSearch={vi.fn().mockResolvedValue(null)}
        onDeleteSavedSearch={vi.fn().mockResolvedValue(undefined)}
      />,
    );

    fireEvent.click(screen.getByText("Wallpapers"));
    expect(onSelectCollection).toHaveBeenCalledWith("wallpapers");

    fireEvent.click(screen.getByText("Top Foxes"));
    expect(onApplySavedSearch).toHaveBeenCalledWith("fox score:>100");
  });

  it("allows adding selected items to an existing collection from CollectionPickerModal", async () => {
    const onAdd = vi.fn().mockResolvedValue(undefined);
    render(
      <CollectionPickerModal
        itemIds={[10, 11]}
        collections={[{ collection_id: 3, name: "References", slug: "references", item_count: 4, created_at: "2026-01-01" }]}
        onClose={vi.fn()}
        onAdd={onAdd}
        onCreateAndAdd={vi.fn().mockResolvedValue(undefined)}
      />,
    );

    expect(screen.getByText(/Add 2 items to Collection/i)).toBeTruthy();
    fireEvent.click(screen.getByText("References"));
    await waitFor(() => {
      expect(onAdd).toHaveBeenCalledWith(3, [10, 11], "References");
    });
  });
});

describe("FollowedArtistsModal", () => {
  it("lists followed artists with local counts and triggers library/discover/unfollow actions", async () => {
    invokeMock.mockResolvedValue({ alpha_artist: 14 });
    const onViewInLibrary = vi.fn();
    const onViewInDiscover = vi.fn();
    const onToggleFollow = vi.fn().mockResolvedValue(undefined);
    render(
      <FollowedArtistsModal
        open={true}
        subscriptions={[
          { id: 1, tag_id: 10, tag_name: "alpha_artist", category: 1, created_at: "2026-01-01" },
          { id: 2, tag_id: 20, tag_name: "not_an_artist", category: 0, created_at: "2026-01-01" },
        ]}
        loading={false}
        busyArtists={{}}
        safeMode={false}
        hasE621Creds={true}
        onClose={vi.fn()}
        onRefresh={vi.fn().mockResolvedValue(undefined)}
        onToggleFollow={onToggleFollow}
        onViewInLibrary={onViewInLibrary}
        onViewInDiscover={onViewInDiscover}
        onOpenExternalUrl={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText("14 local")).toBeTruthy();
    });
    expect(screen.getByText("alpha_artist")).toBeTruthy();
    expect(screen.queryByText("not_an_artist")).toBeNull();

    fireEvent.click(screen.getByText("Library"));
    expect(onViewInLibrary).toHaveBeenCalledWith("alpha_artist");

    fireEvent.click(screen.getByText("Discover"));
    expect(onViewInDiscover).toHaveBeenCalledWith("alpha_artist");
  });
});

describe("MaintenanceSettingsTab", () => {
  const baseProps = {
    safeMode: false,
    devToolsEnabled: false,
    e621CredInfo: { username: null, has_api_key: false },
    faCredsSet: false,
    twitterCredsSet: false,
    syncMaxNew: "",
    setSyncMaxNew: vi.fn(),
    syncFullMode: false,
    setSyncFullMode: vi.fn(),
    syncStatus: null,
    faLimit: "",
    setFaLimit: vi.fn(),
    faFullMode: false,
    setFaFullMode: vi.fn(),
    faStatus: null,
    focusFaWindow: vi.fn().mockResolvedValue(undefined),
    twitterLimit: "",
    setTwitterLimit: vi.fn(),
    twitterFullMode: false,
    setTwitterFullMode: vi.fn(),
    twitterStatus: null,
    focusTwitterWindow: vi.fn().mockResolvedValue(undefined),
    deletedCheckStatus: null,
    metaUpdateStatus: null,
    faUpgradeStatus: null,
    deletedResults: [],
    unfavoritingDeleted: false,
    unfavoriteProgress: { current: 0, total: 0 },
    startSync: vi.fn().mockResolvedValue(undefined),
    cancelSync: vi.fn().mockResolvedValue(undefined),
    loadUnavailable: vi.fn().mockResolvedValue(undefined),
    startFaSync: vi.fn().mockResolvedValue(undefined),
    cancelFaSync: vi.fn().mockResolvedValue(undefined),
    startTwitterSync: vi.fn().mockResolvedValue(undefined),
    cancelTwitterSync: vi.fn().mockResolvedValue(undefined),
    startDeletedCheck: vi.fn().mockResolvedValue(undefined),
    startMetadataUpdate: vi.fn().mockResolvedValue(undefined),
    startFaUpgrade: vi.fn().mockResolvedValue(undefined),
    cancelDeletedCheck: vi.fn().mockResolvedValue(undefined),
    cancelMetadataUpdate: vi.fn().mockResolvedValue(undefined),
    cancelFaUpgrade: vi.fn().mockResolvedValue(undefined),
    unfavoriteDeletedPosts: vi.fn().mockResolvedValue(undefined),
    thumbBackfillStatus: null,
    setThumbBackfillStatus: vi.fn(),
    healthRepairStatus: null,
    setHealthRepairStatus: vi.fn(),
    setConfirmModal: vi.fn(),
    onOpenAccounts: vi.fn(),
    toast: vi.fn(),
  };

  it("shows only sync cards for accounts that have credentials configured", async () => {
    invokeMock.mockResolvedValue({ active: null, queued: [] });
    render(
      <MaintenanceSettingsTab
        {...baseProps}
        e621CredInfo={{ username: "tester", has_api_key: true }}
        faCredsSet={false}
        twitterCredsSet={true}
      />,
    );

    expect(screen.getByText("e621 Sync")).toBeTruthy();
    expect(screen.queryByText("FurAffinity Sync")).toBeNull();
    expect(screen.getByText("Twitter / X Bookmark Sync")).toBeTruthy();
    expect(screen.queryByText("Open Accounts")).toBeNull();
  });

  it("shows an Open Accounts prompt when no sync credentials are configured", async () => {
    invokeMock.mockResolvedValue({ active: null, queued: [] });
    const onOpenAccounts = vi.fn();
    render(<MaintenanceSettingsTab {...baseProps} onOpenAccounts={onOpenAccounts} />);

    expect(screen.queryByText("e621 Sync")).toBeNull();
    expect(screen.queryByText("FurAffinity Sync")).toBeNull();
    expect(screen.queryByText("Twitter / X Bookmark Sync")).toBeNull();
    fireEvent.click(screen.getByText("Open Accounts"));
    expect(onOpenAccounts).toHaveBeenCalled();
  });
});
