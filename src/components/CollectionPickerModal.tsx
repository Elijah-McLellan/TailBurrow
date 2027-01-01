/** Modal for adding one or more selected library items to local collections or creating a new one inline. */
import { useState } from "react";
import { FolderHeart, Plus, X, Check } from "lucide-react";
import type { CollectionDto } from "../types";

export interface CollectionPickerModalProps {
  itemIds: number[] | null;
  collections: CollectionDto[];
  existingCollectionIds?: number[];
  onClose: () => void;
  onAdd: (collectionId: number, itemIds: number[], name: string) => Promise<void>;
  onRemove?: (collectionId: number, itemIds: number[], name: string) => Promise<void>;
  onCreateAndAdd: (name: string, itemIds: number[]) => Promise<void>;
}

export function CollectionPickerModal({
  itemIds,
  collections,
  existingCollectionIds = [],
  onClose,
  onAdd,
  onRemove,
  onCreateAndAdd,
}: CollectionPickerModalProps) {
  const [newName, setNewName] = useState("");
  const [busy, setBusy] = useState(false);

  if (!itemIds || itemIds.length === 0) return null;

  const isSingle = itemIds.length === 1;
  const existingSet = new Set(isSingle ? existingCollectionIds : []);

  const handleCreate = async () => {
    const trimmed = newName.trim();
    if (!trimmed || busy) return;
    setBusy(true);
    try {
      await onCreateAndAdd(trimmed, itemIds);
      setNewName("");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="fixed inset-0 z-[70] flex items-center justify-center p-4">
      <div className="absolute inset-0 bg-black/60" onClick={onClose} />
      <div className="relative z-10 w-full max-w-md rounded-xl bg-[#161621] border border-[#1d1b2d] shadow-2xl p-5 space-y-4">
        <div className="flex items-center justify-between">
          <h3 className="text-base font-semibold text-white flex items-center gap-2">
            <FolderHeart className="w-4 h-4 text-[#967abc]" />
            Add {itemIds.length === 1 ? "item" : `${itemIds.length} items`} to Collection
          </h3>
          <button type="button" onClick={onClose} className="text-[#9e98aa] hover:text-white">
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="flex gap-2">
          <input
            type="text"
            value={newName}
            onChange={(e) => setNewName(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") handleCreate();
            }}
            placeholder="New collection name…"
            className="flex-1 px-3 py-2 rounded-xl text-sm bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc] focus:outline-none text-white placeholder-[#6f6a80]"
          />
          <button
            type="button"
            disabled={!newName.trim() || busy}
            onClick={handleCreate}
            className="px-3 py-2 rounded-xl text-xs font-medium bg-[#967abc] hover:bg-[#967abc]/80 text-white disabled:opacity-40 flex items-center gap-1"
          >
            <Plus className="w-3.5 h-3.5" />
            Create
          </button>
        </div>

        {collections.length === 0 ? (
          <p className="text-xs text-[#6f6a80] text-center py-6">
            No collections yet. Create one above to start organizing!
          </p>
        ) : (
          <div className="max-h-60 overflow-y-auto space-y-1.5">
            {collections.map((col) => {
              const inCol = existingSet.has(col.collection_id);
              return (
                <button
                  key={col.collection_id}
                  type="button"
                  disabled={busy}
                  onClick={async () => {
                    setBusy(true);
                    try {
                      if (inCol && onRemove) {
                        await onRemove(col.collection_id, itemIds, col.name);
                      } else {
                        await onAdd(col.collection_id, itemIds, col.name);
                      }
                    } finally {
                      setBusy(false);
                    }
                  }}
                  className={`w-full flex items-center justify-between px-3 py-2 rounded-xl text-sm border transition-colors ${
                    inCol
                      ? "bg-[#967abc]/20 border-[#967abc]/50 text-white"
                      : "bg-[#1c1b26] border-[#1d1b2d] text-gray-200 hover:border-[#4c4b5a]"
                  }`}
                >
                  <span className="flex items-center gap-2 truncate">
                    <FolderHeart className="w-3.5 h-3.5 text-[#967abc] flex-shrink-0" />
                    <span className="truncate">{col.name}</span>
                  </span>
                  <span className="flex items-center gap-2 text-xs text-[#9e98aa] flex-shrink-0">
                    <span className="font-mono">{col.item_count}</span>
                    {inCol && <Check className="w-3.5 h-3.5 text-emerald-400" />}
                  </span>
                </button>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
