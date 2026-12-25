/** Exit confirmation dialog shown when background tasks are active during window close. */
import { Loader2 } from "lucide-react";

interface SafeShutdownModalProps {
  pendingTasks: string[] | null;
  shuttingDown: boolean;
  onKeepRunning: () => void;
  onConfirmClose: () => void;
}

export function SafeShutdownModal({
  pendingTasks,
  shuttingDown,
  onKeepRunning,
  onConfirmClose,
}: SafeShutdownModalProps) {
  if (!pendingTasks) return null;

  return (
    <div className="fixed inset-0 z-[10000] flex items-center justify-center p-4">
      <div
        className="absolute inset-0 bg-black/70"
        onClick={() => {
          if (!shuttingDown) onKeepRunning();
        }}
      />
      <div className="relative z-10 w-full max-w-md rounded-xl p-6 shadow-2xl bg-[#161621] border border-[#1d1b2d]">
        <h3 className="text-lg font-bold text-white mb-2">Background tasks in progress</h3>
        <p className="text-sm text-[#9e98aa] mb-3">
          Closing now will safely stop these running tasks and clean up any temporary files before exiting:
        </p>
        <ul className="mb-5 space-y-1.5 rounded-lg bg-[#0f0f17] border border-[#1d1b2d] p-3">
          {pendingTasks.map((task) => (
            <li key={task} className="text-xs text-gray-200 flex items-center gap-2">
              <span className="w-1.5 h-1.5 rounded-full bg-[#967abc] flex-shrink-0" />
              <span>{task}</span>
            </li>
          ))}
        </ul>
        <div className="flex justify-end gap-2.5">
          <button
            type="button"
            disabled={shuttingDown}
            onClick={onKeepRunning}
            className="px-4 py-2 rounded-xl text-sm bg-[#1d1b2d] hover:bg-[#4c4b5a] text-gray-200 disabled:opacity-40"
          >
            Keep Running
          </button>
          <button
            type="button"
            disabled={shuttingDown}
            onClick={onConfirmClose}
            className="px-4 py-2 rounded-xl text-sm font-medium bg-red-600 hover:bg-red-700 text-white disabled:opacity-60 flex items-center gap-2"
          >
            {shuttingDown && <Loader2 className="w-4 h-4 animate-spin" />}
            {shuttingDown ? "Stopping safely..." : "Stop & Close Safely"}
          </button>
        </div>
      </div>
    </div>
  );
}
