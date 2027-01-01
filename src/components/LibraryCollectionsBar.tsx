/** Compact toggleable pill strip inside the Library tab for Local Collections and Saved Searches. */
import { useState } from "react";
import { Bookmark, FolderHeart, Plus, X, Check } from "lucide-react";
import type { CollectionDto, SavedSearchDto } from "../types";

export interface LibraryCollectionsBarProps {
  open: boolean;
  collections: CollectionDto[];
  savedSearches: SavedSearchDto[];
  selectedTags: string[];
  searchTags: string;
  onSelectCollection: (slug: string | null) => void;
  onApplySavedSearch: (query: string) => void;
  onCreateCollection: (name: string) => Promise<CollectionDto | null>;
  onDeleteCollection: (collectionId: number, name: string) => Promise<void>;
  onCreateSavedSearch: (name: string, query: string) => Promise<SavedSearchDto | null>;
  onDeleteSavedSearch: (searchId: number, name: string) => Promise<void>;
}

export function LibraryCollectionsBar({
  open,
  collections,
  savedSearches,
  selectedTags,
  searchTags,
  onSelectCollection,
  onApplySavedSearch,
  onCreateCollection,
  onDeleteCollection,
  onCreateSavedSearch,
  onDeleteSavedSearch,
}: LibraryCollectionsBarProps) {
  const [creatingCol, setCreatingCol] = useState(false);
  const [newColName, setNewColName] = useState("");
  const [savingSearch, setSavingSearch] = useState(false);
  const [newSearchName, setNewSearchName] = useState("");

  if (!open) return null;

  const activeCollectionToken = selectedTags.find((t) => t.toLowerCase().startsWith("collection:"));
  const activeCollectionSlug = activeCollectionToken
    ? activeCollectionToken.slice("collection:".length).toLowerCase()
    : null;
  const currentQuery = [...selectedTags, searchTags.trim()].filter(Boolean).join(" ").trim();

  const submitNewCollection = async () => {
    const trimmed = newColName.trim();
    if (!trimmed) return;
    const created = await onCreateCollection(trimmed);
    if (created) {
      setNewColName("");
      setCreatingCol(false);
    }
  };

  const submitNewSearch = async () => {
    const trimmed = newSearchName.trim();
    if (!trimmed || !currentQuery) return;
    const created = await onCreateSavedSearch(trimmed, currentQuery);
    if (created) {
      setNewSearchName("");
      setSavingSearch(false);
    }
  };

  return (
    <div className="px-4 py-2 border-b border-[#1d1b2d] bg-[#131320]/90 flex items-center gap-2 flex-wrap text-xs">
      <button
        type="button"
        onClick={() => onSelectCollection(null)}
        className={`px-2.5 py-1 rounded-full font-medium transition-colors ${
          !activeCollectionSlug && selectedTags.length === 0
            ? "bg-[#967abc] text-white"
            : "bg-[#1c1b26] text-[#9e98aa] hover:text-white hover:bg-[#1d1b2d]"
        }`}
      >
        All
      </button>

      {/* Collections */}
      {collections.map((col) => {
        const isActive = activeCollectionSlug === col.slug;
        return (
          <div
            key={col.collection_id}
            className={`group inline-flex items-center rounded-full border transition-colors ${
              isActive
                ? "bg-[#967abc]/25 border-[#967abc]/60 text-white"
                : "bg-[#1c1b26] border-[#1d1b2d] text-[#c7c2d2] hover:border-[#4c4b5a] hover:text-white"
            }`}
          >
            <button
              type="button"
              onClick={() => onSelectCollection(isActive ? null : col.slug)}
              className="flex items-center gap-1.5 pl-2.5 pr-1.5 py-1"
              title={`Filter by collection:${col.slug}`}
            >
              <FolderHeart className={`w-3 h-3 ${isActive ? "text-[#d4c2ef]" : "text-[#967abc]"}`} />
              <span>{col.name}</span>
              <span className="text-[10px] font-mono text-[#9e98aa]">{col.item_count}</span>
            </button>
            <button
              type="button"
              onClick={() => onDeleteCollection(col.collection_id, col.name)}
              title={`Delete collection "${col.name}"`}
              className="pr-2 pl-0.5 py-1 text-[#6f6a80] hover:text-red-300 opacity-0 group-hover:opacity-100 transition-opacity"
            >
              <X className="w-3 h-3" />
            </button>
          </div>
        );
      })}

      {creatingCol ? (
        <div className="inline-flex items-center gap-1 bg-[#1c1b26] border border-[#967abc] rounded-full px-2 py-0.5">
          <input
            type="text"
            autoFocus
            value={newColName}
            onChange={(e) => setNewColName(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") submitNewCollection();
              if (e.key === "Escape") {
                setCreatingCol(false);
                setNewColName("");
              }
            }}
            placeholder="Collection name…"
            className="bg-transparent text-xs text-white placeholder-[#6f6a80] focus:outline-none w-32"
          />
          <button type="button" onClick={submitNewCollection} className="text-emerald-300 hover:text-emerald-200" title="Create">
            <Check className="w-3.5 h-3.5" />
          </button>
          <button type="button" onClick={() => { setCreatingCol(false); setNewColName(""); }} className="text-[#6f6a80] hover:text-white" title="Cancel">
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      ) : (
        <button
          type="button"
          onClick={() => setCreatingCol(true)}
          className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[#1c1b26] border border-dashed border-[#4c4b5a]/70 text-[#9e98aa] hover:text-white hover:border-[#967abc] transition-colors"
          title="Create a new local collection"
        >
          <Plus className="w-3 h-3" />
          Collection
        </button>
      )}

      {(savedSearches.length > 0 || currentQuery) && <div className="w-px h-4 bg-[#1d1b2d] mx-0.5" />}

      {/* Saved Searches */}
      {savedSearches.map((s) => {
        const isActive = currentQuery.toLowerCase() === s.query.toLowerCase();
        return (
          <div
            key={s.search_id}
            className={`group inline-flex items-center rounded-full border transition-colors ${
              isActive
                ? "bg-sky-500/20 border-sky-400/50 text-sky-100"
                : "bg-[#1c1b26] border-[#1d1b2d] text-[#c7c2d2] hover:border-[#4c4b5a] hover:text-white"
            }`}
          >
            <button
              type="button"
              onClick={() => onApplySavedSearch(s.query)}
              className="flex items-center gap-1.5 pl-2.5 pr-1.5 py-1"
              title={`Run saved search: ${s.query}`}
            >
              <Bookmark className="w-3 h-3 text-sky-400" />
              <span>{s.name}</span>
            </button>
            <button
              type="button"
              onClick={() => onDeleteSavedSearch(s.search_id, s.name)}
              title={`Delete saved search "${s.name}"`}
              className="pr-2 pl-0.5 py-1 text-[#6f6a80] hover:text-red-300 opacity-0 group-hover:opacity-100 transition-opacity"
            >
              <X className="w-3 h-3" />
            </button>
          </div>
        );
      })}

      {currentQuery && (
        savingSearch ? (
          <div className="inline-flex items-center gap-1 bg-[#1c1b26] border border-sky-400 rounded-full px-2 py-0.5">
            <input
              type="text"
              autoFocus
              value={newSearchName}
              onChange={(e) => setNewSearchName(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") submitNewSearch();
                if (e.key === "Escape") {
                  setSavingSearch(false);
                  setNewSearchName("");
                }
              }}
              placeholder="Save search as…"
              className="bg-transparent text-xs text-white placeholder-[#6f6a80] focus:outline-none w-32"
            />
            <button type="button" onClick={submitNewSearch} className="text-emerald-300 hover:text-emerald-200" title="Save">
              <Check className="w-3.5 h-3.5" />
            </button>
            <button type="button" onClick={() => { setSavingSearch(false); setNewSearchName(""); }} className="text-[#6f6a80] hover:text-white" title="Cancel">
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        ) : (
          <button
            type="button"
            onClick={() => setSavingSearch(true)}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-sky-500/15 border border-sky-500/35 text-sky-200 hover:bg-sky-500/25 transition-colors"
            title={`Save current search: ${currentQuery}`}
          >
            <Bookmark className="w-3 h-3" />
            Save search
          </button>
        )
      )}
    </div>
  );
}
