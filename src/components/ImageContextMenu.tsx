import { useEffect, useRef } from "react";
import { Copy } from "lucide-react";

export type ImageMenuState = { x: number; y: number; itemId: number } | null;

export function ImageContextMenu({ menu, onClose, onCopy }: {
  menu: ImageMenuState;
  onClose: () => void;
  onCopy: (itemId: number) => void;
}) {
  const ref = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!menu) return;
    const handleMouseDown = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) onClose();
    };
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    document.addEventListener('mousedown', handleMouseDown);
    document.addEventListener('keydown', handleKeyDown);
    document.addEventListener('scroll', onClose, true);
    window.addEventListener('resize', onClose);
    window.addEventListener('blur', onClose);
    return () => {
      document.removeEventListener('mousedown', handleMouseDown);
      document.removeEventListener('keydown', handleKeyDown);
      document.removeEventListener('scroll', onClose, true);
      window.removeEventListener('resize', onClose);
      window.removeEventListener('blur', onClose);
    };
  }, [menu, onClose]);

  if (!menu) return null;

  const left = Math.min(menu.x, window.innerWidth - 190);
  const top = Math.min(menu.y, window.innerHeight - 60);

  return (
    <div
      ref={ref}
      className="fixed z-[80] min-w-[180px] rounded-xl border border-[#1d1b2d] bg-[#161621] py-1 shadow-2xl"
      style={{ left, top }}
      onContextMenu={(e) => e.preventDefault()}
    >
      <button
        type="button"
        onClick={() => onCopy(menu.itemId)}
        className="w-full flex items-center gap-2 px-3 py-2 text-sm text-left text-gray-200 hover:bg-[#1d1b2d]"
      >
        <Copy className="w-4 h-4 text-[#967abc]" />
        Copy image
      </button>
    </div>
  );
}
