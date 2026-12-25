/** Modal listing e621 favorites that were deleted, blocked, or failed to download during sync. */
import { X } from "lucide-react";
import type { UnavailableDto } from "../types";

export interface UnavailableModalProps {
  open: boolean;
  onClose: () => void;
  unavailableList: UnavailableDto[];
  onClear: () => void;
  openExternalUrl: (url: string) => void;
}

export function UnavailableModal({
  open,
  onClose,
  unavailableList,
  onClear,
  openExternalUrl,
}: UnavailableModalProps) {
  if (!open) return null;

  return (
    <div className="fixed inset-0 z-[51] flex items-center justify-center p-4">
      <div className="absolute inset-0 bg-black/60" onClick={onClose} />
      <div className="relative z-10 w-full max-w-3xl rounded-xl p-5 bg-[#161621] border border-[#1d1b2d]">
        <div className="flex items-center justify-between mb-4">
          <h2 className="text-lg font-semibold">Unavailable favorites</h2>
          <div className="flex items-center gap-2">
            {unavailableList.length > 0 && (
              <button
                onClick={onClear}
                className="px-3 py-1 rounded-lg text-xs font-medium bg-red-900/50 hover:bg-red-600 text-red-200 hover:text-white transition-colors"
              >
                Clear
              </button>
            )}
            <button onClick={onClose} className="text-[#9e98aa] hover:text-white">
              <X className="w-5 h-5" />
            </button>
          </div>
        </div>
        <div className="max-h-[60vh] overflow-y-auto space-y-3">
          {unavailableList.length === 0 ? (
            <div className="text-[#4c4b5a]">No unavailable posts recorded.</div>
          ) : (
            unavailableList.map((u) => (
              <div
                key={`${u.source}:${u.source_id}`}
                className="rounded-xl p-3 bg-[#0f0f17] border border-[#1d1b2d]"
              >
                <div className="text-sm text-gray-200">
                  <span className="text-[#9e98aa]">{u.source}</span> #{u.source_id}{" "}
                  <span className="text-[#4c4b5a]">
                    • {u.reason} • {u.seen_at}
                  </span>
                </div>
                <div className="mt-2 text-xs space-y-1">
                  {u.sources.length > 0 ? (
                    u.sources.map((s, i) => (
                      <div key={i}>
                        <button
                          onClick={() => openExternalUrl(s)}
                          className="underline break-all text-[#967abc]"
                        >
                          {s}
                        </button>
                      </div>
                    ))
                  ) : (
                    <div className="text-[#4c4b5a]">No source links.</div>
                  )}
                </div>
              </div>
            ))
          )}
        </div>
      </div>
    </div>
  );
}
