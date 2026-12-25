/** Custom dark-themed dropdown select component. */
import { useState, useRef, useEffect, useCallback } from "react";
import { ChevronDown } from "lucide-react";

export interface DarkSelectOption<T extends string | number> {
  value: T;
  label: string;
}

interface DarkSelectProps<T extends string | number> {
  value: T;
  onChange: (value: T) => void;
  options: DarkSelectOption<T>[];
  className?: string;
}

export function DarkSelect<T extends string | number>({
  value,
  onChange,
  options,
  className = "",
}: DarkSelectProps<T>) {
  const [open, setOpen] = useState(false);
  const [highlightIndex, setHighlightIndex] = useState(-1);
  const containerRef = useRef<HTMLDivElement | null>(null);
  const buttonRef = useRef<HTMLButtonElement | null>(null);

  const selectedIndex = options.findIndex((o) => o.value === value);
  const selectedLabel = selectedIndex >= 0 ? options[selectedIndex].label : String(value);

  useEffect(() => {
    if (!open) return;
    setHighlightIndex(selectedIndex >= 0 ? selectedIndex : 0);

    const handleMouseDown = (e: MouseEvent) => {
      if (containerRef.current && !containerRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    document.addEventListener("mousedown", handleMouseDown);
    return () => document.removeEventListener("mousedown", handleMouseDown);
  }, [open, selectedIndex]);

  const selectOption = useCallback(
    (option: DarkSelectOption<T>) => {
      onChange(option.value);
      setOpen(false);
      buttonRef.current?.blur();
    },
    [onChange],
  );

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === "Escape") {
      setOpen(false);
      return;
    }
    if (!open) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp" || e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        setOpen(true);
      }
      return;
    }
    if (e.key === "ArrowDown") {
      e.preventDefault();
      setHighlightIndex((i) => (i + 1) % options.length);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setHighlightIndex((i) => (i - 1 + options.length) % options.length);
    } else if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      if (highlightIndex >= 0 && highlightIndex < options.length) {
        selectOption(options[highlightIndex]);
      }
    }
  };

  return (
    <div ref={containerRef} className={`relative ${className.includes("w-full") ? "w-full" : "inline-block"}`}>
      <button
        ref={buttonRef}
        type="button"
        aria-haspopup="listbox"
        aria-expanded={open}
        onClick={() => setOpen((prev) => !prev)}
        onKeyDown={handleKeyDown}
        className={`flex items-center justify-between gap-2 text-left text-gray-100 rounded-xl focus:outline-none bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc] hover:border-[#4c4b5a] transition-colors ${className}`}
      >
        <span className="truncate">{selectedLabel}</span>
        <ChevronDown className={`w-3.5 h-3.5 text-[#9e98aa] flex-shrink-0 transition-transform ${open ? "rotate-180" : ""}`} />
      </button>
      {open && (
        <ul
          role="listbox"
          className="absolute left-0 top-full mt-1 min-w-full w-max max-h-60 overflow-y-auto rounded-xl bg-[#161621] border border-[#1d1b2d] shadow-xl z-50 py-1"
        >
          {options.map((opt, idx) => {
            const isSelected = opt.value === value;
            const isHighlighted = idx === highlightIndex;
            return (
              <li
                key={String(opt.value)}
                role="option"
                aria-selected={isSelected}
                onMouseEnter={() => setHighlightIndex(idx)}
                onMouseDown={(e) => {
                  e.preventDefault();
                  selectOption(opt);
                }}
                className={`px-3 py-1.5 text-sm cursor-pointer whitespace-nowrap transition-colors ${
                  isSelected
                    ? "bg-[#967abc]/25 text-white font-medium"
                    : isHighlighted
                    ? "bg-[#1d1b2d] text-white"
                    : "text-gray-200 hover:bg-[#1d1b2d] hover:text-white"
                }`}
              >
                {opt.label}
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
