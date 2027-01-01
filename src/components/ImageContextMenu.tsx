/** Right-click context menu for copy, open/reveal file, edit, ZIP export, external sources, and trash. */
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  Copy,
  ExternalLink,
  FolderOpen,
  FolderHeart,
  Pencil,
  Archive,
  Trash2,
  Globe,
} from "lucide-react";
import type { LibraryItem } from "../types";
import { getItemSourceLinks } from "../helpers";

export type ImageMenuState = {
  x: number;
  y: number;
  item: LibraryItem;
  isVideo: boolean;
} | null;

interface ImageContextMenuProps {
  menu: ImageMenuState;
  selectedCount: number;
  isInSelection: boolean;
  onClose: () => void;
  onCopy: (itemId: number) => void;
  onOpenFile: (itemId: number) => void;
  onRevealFile: (itemId: number) => void;
  onEdit: (item: LibraryItem) => void;
  onAddToCollection?: (itemIds: number[]) => void;
  onExportZip: (itemIds: number[]) => void;
  onOpenExternalUrl: (url: string) => void;
  onTrash: (item: LibraryItem) => void;
}

export function ImageContextMenu({
  menu,
  selectedCount,
  isInSelection,
  onClose,
  onCopy,
  onOpenFile,
  onRevealFile,
  onEdit,
  onAddToCollection,
  onExportZip,
  onOpenExternalUrl,
  onTrash,
}: ImageContextMenuProps) {
  const ref = useRef<HTMLDivElement | null>(null);
  const [pos, setPos] = useState<{ left: number; top: number }>({ left: 0, top: 0 });

  useLayoutEffect(() => {
    if (!menu) return;
    const rect = ref.current?.getBoundingClientRect();
    const menuW = rect?.width || 220;
    const menuH = rect?.height || 260;
    setPos({
      left: Math.max(8, Math.min(menu.x, window.innerWidth - menuW - 8)),
      top: Math.max(8, Math.min(menu.y, window.innerHeight - menuH - 8)),
    });
  }, [menu]);

  useEffect(() => {
    if (!menu) return;
    const handleMouseDown = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) onClose();
    };
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    document.addEventListener("mousedown", handleMouseDown);
    document.addEventListener("keydown", handleKeyDown);
    document.addEventListener("scroll", onClose, true);
    window.addEventListener("resize", onClose);
    window.addEventListener("blur", onClose);
    return () => {
      document.removeEventListener("mousedown", handleMouseDown);
      document.removeEventListener("keydown", handleKeyDown);
      document.removeEventListener("scroll", onClose, true);
      window.removeEventListener("resize", onClose);
      window.removeEventListener("blur", onClose);
    };
  }, [menu, onClose]);

  if (!menu) return null;

  const { item, isVideo } = menu;
  const exportSelection = isInSelection && selectedCount > 1;
  const sourceLinks = getItemSourceLinks(item);

  return (
    <div
      ref={ref}
      className="fixed z-[80] min-w-[215px] rounded-xl border border-[#1d1b2d] bg-[#161621] py-1.5 shadow-2xl"
      style={{ left: pos.left, top: pos.top }}
      onContextMenu={(e) => e.preventDefault()}
    >
      {!isVideo && (
        <button
          type="button"
          onClick={() => onCopy(item.item_id)}
          className="w-full flex items-center gap-2.5 px-3 py-1.5 text-sm text-left text-gray-200 hover:bg-[#1d1b2d] transition-colors"
        >
          <Copy className="w-4 h-4 text-[#967abc] flex-shrink-0" />
          Copy image
        </button>
      )}
      <button
        type="button"
        onClick={() => onOpenFile(item.item_id)}
        className="w-full flex items-center gap-2.5 px-3 py-1.5 text-sm text-left text-gray-200 hover:bg-[#1d1b2d] transition-colors"
      >
        <ExternalLink className="w-4 h-4 text-[#9e98aa] flex-shrink-0" />
        Open in default app
      </button>
      <button
        type="button"
        onClick={() => onRevealFile(item.item_id)}
        className="w-full flex items-center gap-2.5 px-3 py-1.5 text-sm text-left text-gray-200 hover:bg-[#1d1b2d] transition-colors"
      >
        <FolderOpen className="w-4 h-4 text-[#9e98aa] flex-shrink-0" />
        Reveal in file manager
      </button>

      <div className="my-1 border-t border-[#1d1b2d]" />

      <button
        type="button"
        onClick={() => onEdit(item)}
        className="w-full flex items-center gap-2.5 px-3 py-1.5 text-sm text-left text-gray-200 hover:bg-[#1d1b2d] transition-colors"
      >
        <Pencil className="w-4 h-4 text-[#9e98aa] flex-shrink-0" />
        Edit metadata
      </button>
      {onAddToCollection && (
        <button
          type="button"
          onClick={() => {
            onClose();
            onAddToCollection(exportSelection ? [] : [item.item_id]);
          }}
          className="w-full flex items-center gap-2.5 px-3 py-1.5 text-sm text-left text-gray-200 hover:bg-[#1d1b2d] transition-colors"
        >
          <FolderHeart className="w-4 h-4 text-[#967abc] flex-shrink-0" />
          {exportSelection ? `Add ${selectedCount} selected to collection…` : "Add to collection…"}
        </button>
      )}
      <button
        type="button"
        onClick={() => onExportZip(exportSelection ? [] : [item.item_id])}
        className="w-full flex items-center gap-2.5 px-3 py-1.5 text-sm text-left text-gray-200 hover:bg-[#1d1b2d] transition-colors"
      >
        <Archive className="w-4 h-4 text-[#967abc] flex-shrink-0" />
        {exportSelection ? `Export ${selectedCount} selected as ZIP` : "Export as ZIP"}
      </button>

      {sourceLinks.length > 0 && (
        <>
          <div className="my-1 border-t border-[#1d1b2d]" />
          {sourceLinks.map((src) => (
            <button
              key={src.url}
              type="button"
              title={src.url}
              onClick={() => {
                onClose();
                onOpenExternalUrl(src.url);
              }}
              className="w-full flex items-center gap-2.5 px-3 py-1.5 text-sm text-left text-gray-200 hover:bg-[#1d1b2d] transition-colors"
            >
              <Globe className="w-4 h-4 text-[#9e98aa] flex-shrink-0" />
              <span className="truncate">{src.label}</span>
            </button>
          ))}
        </>
      )}

      <div className="my-1 border-t border-[#1d1b2d]" />

      <button
        type="button"
        onClick={() => onTrash(item)}
        className="w-full flex items-center gap-2.5 px-3 py-1.5 text-sm text-left text-red-300 hover:bg-red-900/40 hover:text-red-100 transition-colors"
      >
        <Trash2 className="w-4 h-4 flex-shrink-0" />
        Move to Trash
      </button>
    </div>
  );
}
