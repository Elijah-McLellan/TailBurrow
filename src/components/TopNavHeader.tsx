/** Top navigation bar: responsive Library/Discover/Comics tabs, tag-chip search with Ctrl+V paste, filters, and quick actions. */
import React from "react";
import {
  Search, Upload, Rss, BookOpen, Bookmark, Database, Settings, X, Loader2, RefreshCw, FolderHeart, UserCheck,
} from "lucide-react";
import type { Feed, E621Post } from "../types";
import { DarkSelect } from "./DarkSelect";

export interface TopNavHeaderProps {
  activeTab: string;
  setActiveTab: (tab: string) => void;
  // Library search & filters
  selectedTags: string[];
  setSelectedTags: React.Dispatch<React.SetStateAction<string[]>>;
  searchTags: string;
  setSearchTags: React.Dispatch<React.SetStateAction<string>>;
  pendingTagSearchRef: React.MutableRefObject<boolean>;
  toggleTag: (tag: string) => void;
  showSuggestions: boolean;
  setShowSuggestions: React.Dispatch<React.SetStateAction<boolean>>;
  tagSuggestions: Array<{ name: string; tag_type: string }>;
  selectedSuggestionIndex: number;
  setSelectedSuggestionIndex: React.Dispatch<React.SetStateAction<number>>;
  suggestionTimeoutRef: React.MutableRefObject<ReturnType<typeof setTimeout> | null>;
  fetchTagSuggestions: (prefix: string) => void;
  resetLibrarySearch: () => void;
  sortOrder: string;
  setSortOrder: (v: string) => void;
  filterSource: string;
  setFilterSource: (v: string) => void;
  collectionsBarOpen?: boolean;
  onToggleCollectionsBar?: () => void;
  collectionsCount?: number;
  followedArtistCount?: number;
  onOpenFollowedArtists?: () => void;
  // Comics search & bookmark filter
  comicSearchInput: string;
  setComicSearchInput: (v: string) => void;
  bookmarkedOnly: boolean;
  setBookmarkedOnly: (v: boolean) => void;
  bookmarkedCount: number;
  // Feeds / Discover
  feeds: Feed[];
  selectedFeedId: number | null;
  setSelectedFeedId: (id: number | null) => void;
  feedPosts: Record<number, E621Post[]>;
  feedSearchInput: string;
  setFeedSearchInput: (v: string) => void;
  fetchFeedPosts: (feedId: number, query: string, opts?: { reset?: boolean }) => Promise<void>;
  searchFeedPosts: (query: string) => Promise<void>;
  // Header action buttons
  syncingAll: boolean;
  anySyncRunning: boolean;
  handleSyncAll: () => void;
  openImportModal: () => void;
  openSettings: () => void;
}

export function TopNavHeader({
  activeTab, setActiveTab,
  selectedTags, setSelectedTags, searchTags, setSearchTags,
  pendingTagSearchRef, toggleTag,
  showSuggestions, setShowSuggestions, tagSuggestions,
  selectedSuggestionIndex, setSelectedSuggestionIndex,
  suggestionTimeoutRef, fetchTagSuggestions, resetLibrarySearch,
  sortOrder, setSortOrder, filterSource, setFilterSource,
  collectionsBarOpen, onToggleCollectionsBar, collectionsCount = 0,
  followedArtistCount = 0, onOpenFollowedArtists,
  comicSearchInput, setComicSearchInput, bookmarkedOnly, setBookmarkedOnly, bookmarkedCount,
  feeds, selectedFeedId, setSelectedFeedId, feedPosts,
  feedSearchInput, setFeedSearchInput, fetchFeedPosts, searchFeedPosts,
  syncingAll, anySyncRunning, handleSyncAll, openImportModal, openSettings,
}: TopNavHeaderProps) {
  const addTokens = (tokens: string[]) => {
    if (tokens.length === 0) return;
    pendingTagSearchRef.current = true;
    setSelectedTags((prev) => {
      const next = [...prev];
      for (const tok of tokens) {
        if (!next.includes(tok)) next.push(tok);
      }
      return next;
    });
  };

  return (
    <div className="border-b flex-shrink-0 border-[#1d1b2d] bg-[#161621]">
      <div className="px-3 lg:px-4">
        <div className="flex items-center gap-2 lg:gap-4 py-2">
          <div className="flex gap-1 flex-shrink-0">
            <button
              onClick={() => setActiveTab("viewer")}
              title="Library"
              aria-label="Library"
              className={`px-2.5 lg:px-3 py-1.5 font-medium border-b-2 transition flex items-center gap-1.5 text-sm ${
                activeTab === "viewer"
                  ? "border-[#967abc] text-[#967abc]"
                  : "border-transparent text-[#9e98aa] hover:text-white"
              }`}
            >
              <Database className="w-4 h-4 lg:w-3.5 lg:h-3.5" />
              <span className="hidden lg:inline">Library</span>
            </button>
            <button
              onClick={() => {
                setActiveTab("feeds");
                if (feeds.length > 0 && !selectedFeedId && !feedSearchInput) {
                  const f = feeds[0];
                  setSelectedFeedId(f.id);
                  if (!feedPosts[f.id] || feedPosts[f.id].length === 0) {
                    fetchFeedPosts(f.id, f.query, { reset: true });
                  }
                }
              }}
              title="Discover"
              aria-label="Discover"
              className={`px-2.5 lg:px-3 py-1.5 font-medium border-b-2 transition flex items-center gap-1.5 text-sm ${
                activeTab === "feeds"
                  ? "border-[#967abc] text-[#967abc]"
                  : "border-transparent text-[#9e98aa] hover:text-white"
              }`}
            >
              <Rss className="w-4 h-4 lg:w-3.5 lg:h-3.5" />
              <span className="hidden lg:inline">Discover</span>
            </button>
            <button
              onClick={() => setActiveTab("comics")}
              title="Comics"
              aria-label="Comics"
              className={`px-2.5 lg:px-3 py-1.5 font-medium border-b-2 transition flex items-center gap-1.5 text-sm ${
                activeTab === "comics"
                  ? "border-[#967abc] text-[#967abc]"
                  : "border-transparent text-[#9e98aa] hover:text-white"
              }`}
            >
              <BookOpen className="w-4 h-4 lg:w-3.5 lg:h-3.5" />
              <span className="hidden lg:inline">Comics</span>
            </button>
          </div>

          <div className="flex flex-1 items-center gap-2 min-w-0">
            {activeTab === "viewer" || activeTab === "comics" ? (
              <>
                <div className="flex-1 min-w-[120px] relative">
                  {activeTab === "comics" ? (
                    <>
                      <Search className="absolute left-3 top-2 w-3.5 h-3.5 text-[#4c4b5a]" />
                      <input
                        type="text"
                        placeholder="Search comics by name or pool:12345"
                        value={comicSearchInput}
                        onChange={(e) => setComicSearchInput(e.target.value)}
                        className="w-full pl-9 pr-3 py-1.5 text-sm rounded-xl focus:outline-none bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc] text-white placeholder-[#4c4b5a]"
                      />
                    </>
                  ) : (
                    <div className="w-full relative flex items-center flex-wrap gap-1 min-h-[34px] pl-9 pr-3 py-1 rounded-xl bg-[#1c1b26] border border-[#1d1b2d] focus-within:border-[#967abc] transition-colors">
                      <Search className="absolute left-3 top-1/2 -translate-y-1/2 w-3.5 h-3.5 text-[#4c4b5a] pointer-events-none" />
                      {selectedTags.map((tag) => {
                        const isNegative = tag.startsWith("-");
                        const isOr = tag.startsWith("~");
                        const chipClass = isNegative
                          ? "bg-red-500/20 text-red-400 border-red-500/30"
                          : isOr
                          ? "bg-sky-500/20 text-sky-300 border-sky-500/30"
                          : "bg-[#967abc]/25 text-[#967abc] border-[#967abc]/30";
                        return (
                          <span
                            key={tag}
                            className={`flex items-center gap-1 px-2 py-0.5 rounded-full text-xs border cursor-pointer select-none ${chipClass}`}
                            onClick={() => {
                              if (isOr) return;
                              pendingTagSearchRef.current = true;
                              setSelectedTags((prev) =>
                                prev.map((t) => (t === tag ? (isNegative ? tag.slice(1) : `-${tag}`) : t)),
                              );
                            }}
                          >
                            {isNegative && <span className="font-bold mr-0.5">−</span>}
                            {isOr && <span className="font-bold mr-0.5">~</span>}
                            {isNegative || isOr ? tag.slice(1) : tag}
                            <button
                              onClick={(e) => {
                                e.stopPropagation();
                                pendingTagSearchRef.current = true;
                                toggleTag(tag);
                              }}
                              className="transition-colors"
                            >
                              <X className="w-3 h-3" />
                            </button>
                          </span>
                        );
                      })}
                      <div className="flex-1 min-w-[80px] relative">
                        <input
                          type="text"
                          placeholder={selectedTags.length === 0 ? "Search tags, ~or, score:>50, artist:..., has:pool" : ""}
                          title="Operators: -tag, ~tag1 ~tag2 (OR), wildcard*, score:>50, score:10..100, favs:>20, artist:name, species:name, type:video, ext:png, has:pool, pool:123"
                          value={searchTags}
                          onPaste={(e) => {
                            const pasted = e.clipboardData.getData("text");
                            if (/\s/.test(pasted)) {
                              e.preventDefault();
                              const tokens = `${searchTags} ${pasted}`
                                .trim()
                                .split(/\s+/)
                                .map((t) => t.trim().toLowerCase())
                                .filter(Boolean);
                              addTokens(tokens);
                              setSearchTags("");
                              setShowSuggestions(false);
                            }
                          }}
                          onChange={(e) => {
                            const val = e.target.value;
                            if (/\s/.test(val)) {
                              const parts = val.split(/\s+/);
                              const endsWithSpace = /\s$/.test(val);
                              const trailing = endsWithSpace ? "" : (parts.pop() ?? "");
                              const committed = parts.map((t) => t.trim().toLowerCase()).filter(Boolean);
                              addTokens(committed);
                              setSearchTags(trailing);
                              setShowSuggestions(false);
                            } else {
                              setSearchTags(val);
                              if (suggestionTimeoutRef.current) clearTimeout(suggestionTimeoutRef.current);
                              suggestionTimeoutRef.current = setTimeout(() => fetchTagSuggestions(val.trim()), 400);
                            }
                          }}
                          onFocus={() => {
                            if (searchTags.trim().length >= 2) fetchTagSuggestions(searchTags.trim());
                          }}
                          onBlur={() => {
                            setTimeout(() => setShowSuggestions(false), 200);
                          }}
                          onKeyDown={(e) => {
                            if (showSuggestions && tagSuggestions.length > 0) {
                              if (e.key === "ArrowDown") {
                                e.preventDefault();
                                setSelectedSuggestionIndex((prev) => Math.min(prev + 1, tagSuggestions.length - 1));
                                return;
                              }
                              if (e.key === "ArrowUp") {
                                e.preventDefault();
                                setSelectedSuggestionIndex((prev) => Math.max(prev - 1, -1));
                                return;
                              }
                              if (e.key === "Tab" && selectedSuggestionIndex >= 0) {
                                e.preventDefault();
                                addTokens([tagSuggestions[selectedSuggestionIndex].name]);
                                setSearchTags("");
                                setShowSuggestions(false);
                                return;
                              }
                            }
                            if (e.key === "Enter") {
                              e.preventDefault();
                              const raw =
                                selectedSuggestionIndex >= 0 && showSuggestions
                                  ? tagSuggestions[selectedSuggestionIndex].name
                                  : searchTags.trim().toLowerCase();
                              const tokens = raw.split(/\s+/).filter(Boolean);
                              if (tokens.length > 0) {
                                addTokens(tokens);
                                setSearchTags("");
                              } else {
                                resetLibrarySearch();
                              }
                              setShowSuggestions(false);
                            }
                            if (e.key === "Escape") setShowSuggestions(false);
                            if (e.key === "Backspace" && searchTags === "" && selectedTags.length > 0) {
                              pendingTagSearchRef.current = true;
                              setSelectedTags((prev) => prev.slice(0, -1));
                            }
                          }}
                          className="w-full bg-transparent text-sm text-white placeholder-[#4c4b5a] focus:outline-none py-0.5"
                        />
                        {showSuggestions && tagSuggestions.length > 0 && (
                          <div className="absolute top-full left-0 mt-1 w-64 max-h-60 overflow-y-auto rounded-xl bg-[#161621] border border-[#1d1b2d] shadow-xl z-50">
                            {tagSuggestions.map((s, i) => {
                              const typeColor =
                                s.tag_type === "artist"
                                  ? "text-yellow-400"
                                  : s.tag_type === "character"
                                  ? "text-green-400"
                                  : s.tag_type === "species"
                                  ? "text-red-400"
                                  : s.tag_type === "copyright"
                                  ? "text-pink-400"
                                  : s.tag_type === "meta"
                                  ? "text-gray-400"
                                  : s.tag_type === "lore"
                                  ? "text-purple-300"
                                  : "text-blue-300";
                              return (
                                <button
                                  key={s.name}
                                  onMouseDown={(e) => {
                                    e.preventDefault();
                                    addTokens([s.name]);
                                    setSearchTags("");
                                    setShowSuggestions(false);
                                  }}
                                  className={`w-full text-left px-3 py-2 text-sm flex items-center justify-between transition-colors ${
                                    i === selectedSuggestionIndex ? "bg-[#967abc]/20" : "hover:bg-[#1d1b2d]"
                                  }`}
                                >
                                  <span className={typeColor}>{s.name}</span>
                                </button>
                              );
                            })}
                          </div>
                        )}
                      </div>
                    </div>
                  )}
                </div>

                {activeTab === "comics" && (
                  <button
                    type="button"
                    onClick={() => setBookmarkedOnly(!bookmarkedOnly)}
                    title={bookmarkedOnly ? "Showing bookmarked comics only" : "Filter to bookmarked comics"}
                    className={`px-3 py-1.5 rounded-xl text-xs font-medium border flex items-center gap-1.5 flex-shrink-0 transition-colors ${
                      bookmarkedOnly
                        ? "bg-amber-500/20 border-amber-500/50 text-amber-200"
                        : "bg-[#1c1b26] border-[#1d1b2d] text-[#9e98aa] hover:text-white hover:border-[#4c4b5a]"
                    }`}
                  >
                    <Bookmark className={`w-3.5 h-3.5 ${bookmarkedOnly ? "fill-current" : ""}`} />
                    <span className="hidden sm:inline">Bookmarked</span>
                    {bookmarkedCount > 0 && (
                      <span className="font-mono text-[10px] px-1.5 py-0.2 rounded-full bg-black/30">
                        {bookmarkedCount}
                      </span>
                    )}
                  </button>
                )}

                {activeTab === "viewer" && (
                  <>
                    {onToggleCollectionsBar && (
                      <button
                        type="button"
                        onClick={onToggleCollectionsBar}
                        title={collectionsBarOpen ? "Hide Collections & Saved Searches bar" : "Show Collections & Saved Searches bar"}
                        className={`px-2.5 py-1.5 rounded-xl text-xs font-medium border flex items-center gap-1.5 flex-shrink-0 transition-colors ${
                          collectionsBarOpen
                            ? "bg-[#967abc]/20 border-[#967abc]/50 text-[#d4c2ef]"
                            : "bg-[#1c1b26] border-[#1d1b2d] text-[#9e98aa] hover:text-white hover:border-[#4c4b5a]"
                        }`}
                      >
                        <FolderHeart className="w-3.5 h-3.5" />
                        {collectionsCount > 0 && (
                          <span className="font-mono text-[10px]">{collectionsCount}</span>
                        )}
                      </button>
                    )}
                    {onOpenFollowedArtists && (
                      <button
                        type="button"
                        onClick={onOpenFollowedArtists}
                        title="Manage followed e621 artists"
                        className="px-2.5 py-1.5 rounded-xl text-xs font-medium border flex items-center gap-1.5 flex-shrink-0 transition-colors bg-[#1c1b26] border-[#1d1b2d] text-[#9e98aa] hover:text-white hover:border-[#4c4b5a]"
                      >
                        <UserCheck className="w-3.5 h-3.5 text-emerald-400" />
                        {followedArtistCount > 0 && (
                          <span className="font-mono text-[10px]">{followedArtistCount}</span>
                        )}
                      </button>
                    )}
                    <DarkSelect
                      value={sortOrder}
                      onChange={setSortOrder}
                      className="px-3 py-1.5 text-sm"
                      options={[
                        { value: "default", label: "Default" },
                        { value: "random", label: "Random" },
                        { value: "score", label: "Score" },
                        { value: "newest", label: "Newest" },
                        { value: "oldest", label: "Oldest" },
                      ]}
                    />
                    <DarkSelect
                      value={filterSource}
                      onChange={setFilterSource}
                      className="px-3 py-1.5 text-sm"
                      options={[
                        { value: "all", label: "All" },
                        { value: "e621", label: "e621" },
                        { value: "furaffinity", label: "FurAffinity" },
                        { value: "twitter", label: "Twitter / X" },
                        { value: "local", label: "Local Import" },
                      ]}
                    />
                  </>
                )}
              </>
            ) : (
              <div className="flex-1 min-w-[150px] relative">
                <Search className="absolute left-3 top-2 w-3.5 h-3.5 text-[#4c4b5a]" />
                <input
                  type="text"
                  placeholder="Search e621 tags..."
                  value={feedSearchInput}
                  onChange={(e) => setFeedSearchInput(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && feedSearchInput.trim()) searchFeedPosts(feedSearchInput);
                  }}
                  className="w-full pl-9 pr-3 py-1.5 text-sm rounded-xl focus:outline-none bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc] text-white placeholder-[#4c4b5a]"
                />
              </div>
            )}
          </div>

          <button
            onClick={handleSyncAll}
            disabled={syncingAll || anySyncRunning}
            className="p-1.5 flex-shrink-0 text-[#9e98aa] hover:text-white disabled:opacity-40 disabled:cursor-not-allowed"
            title="Sync all configured accounts"
          >
            {syncingAll ? <Loader2 className="w-4 h-4 animate-spin" /> : <RefreshCw className="w-4 h-4" />}
          </button>
          <button onClick={openImportModal} className="p-1.5 flex-shrink-0 text-[#9e98aa] hover:text-white" title="Import Files">
            <Upload className="w-4 h-4" />
          </button>
          <button onClick={openSettings} className="p-1.5 flex-shrink-0 text-[#9e98aa] hover:text-white" title="Settings">
            <Settings className="w-4 h-4" />
          </button>
        </div>
      </div>
    </div>
  );
}
