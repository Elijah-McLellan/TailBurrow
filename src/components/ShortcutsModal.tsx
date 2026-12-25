/** Searchable in-app keyboard shortcuts cheatsheet modal. */
import { Keyboard, Search, X } from "lucide-react";

interface ShortcutsModalProps {
  isOpen: boolean;
  onClose: () => void;
}

const SHORTCUT_GROUPS: { title: string; items: { keys: string[]; label: string }[] }[] = [
  {
    title: "Library & Viewer",
    items: [
      { keys: ["A", "←"], label: "Previous item" },
      { keys: ["D", "→"], label: "Next item" },
      { keys: ["F"], label: "Toggle fullscreen viewer" },
      { keys: ["Space"], label: "Play / pause video" },
      { keys: ["M"], label: "Toggle auto-mute videos" },
      { keys: ["V"], label: "Toggle wait for video end" },
      { keys: ["E"], label: "Edit tags, rating & sources" },
      { keys: ["Ctrl", "A"], label: "Select all visible items" },
    ],
  },
  {
    title: "Discover & Comics",
    items: [
      { keys: ["S", "Space"], label: "Favorite post (Discover)" },
      { keys: ["A / D"], label: "Previous / next page (Single-page Comic)" },
      { keys: ["Ctrl", "+ / −"], label: "Zoom comic reader in / out" },
      { keys: ["Esc"], label: "Close modal / exit reader / clear selection" },
    ],
  },
  {
    title: "Global",
    items: [
      { keys: ["?"], label: "Open / close this cheatsheet" },
      { keys: ["S"], label: "Toggle Settings (Library & Comics)" },
      { keys: ["Ctrl", "L"], label: "Lock app immediately" },
    ],
  },
];

const SEARCH_OPERATORS: { syntax: string; desc: string }[] = [
  { syntax: "-tag", desc: "Exclude items containing a tag" },
  { syntax: "~fox ~wolf", desc: "OR group — match any of the ~ terms" },
  { syntax: "blue_*", desc: "Wildcard tag matching" },
  { syntax: "score:>100", desc: "Numeric score filter (>, >=, <, <=, =, 10..100)" },
  { syntax: "favs:>50", desc: "Favorite count filter (or favcount:)" },
  { syntax: "artist:name", desc: "Typed tag filter (artist, species, character, copyright, lore, meta)" },
  { syntax: "type:video", desc: "Media type (image, video, gif; prefix - to negate)" },
  { syntax: "ext:png", desc: "Exact file extension (prefix - to negate)" },
  { syntax: "has:pool", desc: "Items belonging to a comic pool (or -has:pool, pool:123)" },
  { syntax: "rating:s", desc: "Filter by rating (s, q, e — ignored in Safe Mode)" },
];

export function ShortcutsModal({ isOpen, onClose }: ShortcutsModalProps) {
  if (!isOpen) return null;

  return (
    <div className="fixed inset-0 z-[9995] flex items-center justify-center p-4">
      <div className="absolute inset-0 bg-black/70" onClick={onClose} />
      <div className="relative z-10 w-full max-w-2xl max-h-[85vh] overflow-hidden flex flex-col rounded-2xl shadow-2xl bg-[#161621] border border-[#1d1b2d]">
        <div className="flex items-center justify-between px-5 py-4 border-b border-[#1d1b2d] flex-shrink-0">
          <h2 className="text-base font-semibold text-white flex items-center gap-2">
            <Keyboard className="w-4 h-4 text-[#967abc]" />
            Keyboard Shortcuts & Search Syntax
          </h2>
          <button
            type="button"
            onClick={onClose}
            className="text-[#9e98aa] hover:text-white transition-colors"
            title="Close (Esc)"
          >
            <X className="w-5 h-5" />
          </button>
        </div>

        <div className="flex-1 overflow-y-auto p-5 space-y-6">
          <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
            {SHORTCUT_GROUPS.map((group) => (
              <div
                key={group.title}
                className="rounded-xl bg-[#0f0f17] border border-[#1d1b2d] p-3.5 space-y-2"
              >
                <h3 className="text-xs font-semibold uppercase tracking-wider text-[#967abc]">
                  {group.title}
                </h3>
                <div className="space-y-1.5">
                  {group.items.map((item) => (
                    <div key={item.label} className="flex items-center justify-between gap-2 text-xs">
                      <span className="text-[#c7c2d2]">{item.label}</span>
                      <span className="flex items-center gap-1 flex-shrink-0">
                        {item.keys.map((k) => (
                          <kbd
                            key={k}
                            className="px-1.5 py-0.5 rounded bg-[#1c1b26] border border-[#2d2b40] font-mono text-[11px] text-white"
                          >
                            {k}
                          </kbd>
                        ))}
                      </span>
                    </div>
                  ))}
                </div>
              </div>
            ))}
          </div>

          <div className="rounded-xl bg-[#0f0f17] border border-[#1d1b2d] p-4">
            <h3 className="text-xs font-semibold uppercase tracking-wider text-[#967abc] flex items-center gap-1.5 mb-2.5">
              <Search className="w-3.5 h-3.5" />
              Local Library Search Operators
            </h3>
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
              {SEARCH_OPERATORS.map((op) => (
                <div
                  key={op.syntax}
                  className="flex flex-col gap-0.5 rounded-lg bg-[#161621] border border-[#1d1b2d] px-2.5 py-2"
                >
                  <code className="text-xs font-mono text-[#d4c2ef]">{op.syntax}</code>
                  <span className="text-[11px] text-[#9e98aa]">{op.desc}</span>
                </div>
              ))}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
