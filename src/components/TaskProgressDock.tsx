/** Portal floating dock rendering active ZIP, comic sync, update, thumbnail, and health progress bars. */
import { createPortal } from "react-dom";
import { Archive, BookOpen, Download, Image as ImageIcon, Loader2 } from "lucide-react";

export type ActiveProgressTask = {
  id: string;
  kind: "zip" | "comics" | "update" | "thumbs";
  title: string;
  current: number;
  total: number;
  progressLabel?: string;
  detail?: string;
  highlight?: boolean;
  actionLabel?: string;
  onAction?: () => void;
};

export function TaskProgressDock({ tasks }: { tasks: ActiveProgressTask[] }) {
  if (tasks.length === 0) return null;

  return createPortal(
    <div className="fixed bottom-12 left-4 z-[9990] flex flex-col gap-2 w-80 pointer-events-none">
      {tasks.map((task) => {
        const hasTotal = task.total > 0;
        const pct = hasTotal ? Math.min(100, Math.round((task.current / task.total) * 100)) : 0;
        const Icon =
          task.kind === "zip"
            ? Archive
            : task.kind === "update"
            ? Download
            : task.kind === "thumbs"
            ? ImageIcon
            : BookOpen;

        return (
          <div
            key={task.id}
            className={`pointer-events-auto rounded-xl border bg-[#161621]/95 backdrop-blur-md px-3.5 py-3 shadow-2xl ${
              task.highlight ? "border-amber-500/60" : "border-[#1d1b2d]"
            }`}
          >
            <div className="flex items-center justify-between gap-2 mb-1.5">
              <div className="flex items-center gap-2 min-w-0">
                <Icon className={`w-4 h-4 flex-shrink-0 ${task.highlight ? "text-amber-400" : "text-[#967abc]"}`} />
                <span className="text-xs font-semibold text-white truncate">{task.title}</span>
              </div>
              <div className="flex items-center gap-1.5 flex-shrink-0 text-[11px] font-mono text-[#9e98aa]">
                <Loader2 className={`w-3 h-3 animate-spin ${task.highlight ? "text-amber-400" : "text-[#967abc]"}`} />
                {task.progressLabel ? (
                  <span>{task.progressLabel}</span>
                ) : hasTotal ? (
                  <span>
                    {task.current}/{task.total} ({pct}%)
                  </span>
                ) : (
                  <span>Working…</span>
                )}
              </div>
            </div>

            <div className="w-full h-1.5 rounded-full bg-[#0f0f17] overflow-hidden">
              {hasTotal ? (
                <div
                  className={`h-full rounded-full transition-all duration-150 ease-out ${task.highlight ? "bg-amber-400" : "bg-[#967abc]"}`}
                  style={{ width: `${pct}%` }}
                />
              ) : (
                <div className={`h-full w-1/2 rounded-full animate-pulse ${task.highlight ? "bg-amber-400/80" : "bg-[#967abc]/80"}`} />
              )}
            </div>

            {task.detail && (
              <div className={`mt-1.5 text-[11px] truncate ${task.highlight ? "text-amber-200" : "text-[#9e98aa]"}`} title={task.detail}>
                {task.detail}
              </div>
            )}
            {task.actionLabel && task.onAction && (
              <button
                type="button"
                onClick={task.onAction}
                className="mt-2 w-full py-1 px-2.5 rounded-lg text-[11px] font-medium bg-amber-500/20 hover:bg-amber-500/30 border border-amber-500/40 text-amber-200 transition-colors"
              >
                {task.actionLabel}
              </button>
            )}
          </div>
        );
      })}
    </div>,
    document.body,
  );
}
