/** Bottom status bar showing item counts, update badge, shortcuts button, and trash button. */
import { HelpCircle, Trash2 } from "lucide-react";
import { APP_VERSION } from "../constants";
import type { PoolInfo, UpdateCheckResult } from "../types";

interface FooterBarProps {
  activeTab: string;
  selectedPool: PoolInfo | null;
  poolPostsLength: number;
  poolPostsTotal: number;
  visiblePoolsLength: number;
  filteredPoolsLength: number;
  itemCount: number;
  totalDatabaseItems: number;
  trashCount: number;
  updateInfo: UpdateCheckResult | null;
  onOpenUpdates: () => void;
  onOpenShortcuts: () => void;
  onLoadTrash: () => void;
}

export function FooterBar({
  activeTab,
  selectedPool,
  poolPostsLength,
  poolPostsTotal,
  visiblePoolsLength,
  filteredPoolsLength,
  itemCount,
  totalDatabaseItems,
  trashCount,
  updateInfo,
  onOpenUpdates,
  onOpenShortcuts,
  onLoadTrash,
}: FooterBarProps) {
  return (
    <div className="flex items-center justify-between px-4 py-2 text-xs border-t flex-shrink-0 bg-[#161621] border-[#1d1b2d] text-[#4c4b5a]">
      <div className="flex items-center gap-2">
        <span>TailBurrow v{APP_VERSION}</span>
        {updateInfo?.update_available && (
          <button
            type="button"
            onClick={onOpenUpdates}
            className="px-2 py-0.5 rounded-full text-[11px] font-medium bg-[#967abc]/20 text-[#d4c2ef] border border-[#967abc]/40 hover:bg-[#967abc]/35 transition-colors"
            title={`Update to v${updateInfo.latest_version}`}
          >
            Update v{updateInfo.latest_version} available
          </button>
        )}
      </div>

      <span>
        {activeTab === "comics"
          ? selectedPool
            ? `${poolPostsLength} / ${poolPostsTotal} pages loaded`
            : `${visiblePoolsLength} loaded • ${filteredPoolsLength} total`
          : `${itemCount} loaded • ${totalDatabaseItems} total`}
      </span>

      <div className="flex items-center gap-3">
        <button
          type="button"
          onClick={onOpenShortcuts}
          className="flex items-center gap-1 transition-colors hover:text-[#967abc]"
          title="Keyboard shortcuts & search syntax (?)"
        >
          <HelpCircle className="w-3.5 h-3.5" />
          <span className="hidden sm:inline">Shortcuts</span>
        </button>
        <button
          type="button"
          onClick={onLoadTrash}
          className="flex items-center gap-1.5 transition-colors hover:text-[#967abc]"
        >
          <Trash2 className="w-3.5 h-3.5" />
          Trash ({trashCount})
        </button>
      </div>
    </div>
  );
}
