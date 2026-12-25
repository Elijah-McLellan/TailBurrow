/** Flash (.swf) detail viewer offering Ruffle launch, external open, and file reveal. */
import { useEffect, useState, useCallback } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ExternalLink, FolderOpen, Gamepad2, Play, RefreshCw } from "lucide-react";

type RuffleStatus = {
  available: boolean;
  command: string | null;
  platform: string;
};

interface SwfViewerProps {
  itemId: number;
  fileRel: string;
  source?: string;
  sourceId?: string;
  onReady?: () => void;
  openExternalUrl?: (url: string) => void;
}

export function SwfViewer({
  itemId,
  fileRel,
  source,
  sourceId,
  onReady,
  openExternalUrl,
}: SwfViewerProps) {
  const [ruffle, setRuffle] = useState<RuffleStatus | null>(null);
  const [checking, setChecking] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const checkRuffle = useCallback(async () => {
    setChecking(true);
    try {
      const st = await invoke<RuffleStatus>("check_ruffle_status");
      setRuffle(st);
    } catch {
      setRuffle({ available: false, command: null, platform: "linux" });
    } finally {
      setChecking(false);
    }
  }, []);

  useEffect(() => {
    onReady?.();
    setError(null);
    checkRuffle();
  }, [fileRel, onReady, checkRuffle]);

  const launchRuffle = async () => {
    setError(null);
    try {
      await invoke("open_swf_with_ruffle", { fileRel });
    } catch (e) {
      setError(String(e));
    }
  };

  const openDefaultApp = async () => {
    setError(null);
    try {
      await invoke("open_library_file", { itemId });
    } catch (e) {
      setError(String(e));
    }
  };

  const revealInFolder = async () => {
    setError(null);
    try {
      await invoke("reveal_library_file", { itemId });
    } catch (e) {
      setError(String(e));
    }
  };

  const fileName = fileRel.split("/").pop() || fileRel;
  const installCmd =
    ruffle?.platform === "windows"
      ? "winget install Ruffle.Ruffle"
      : ruffle?.platform === "macos"
      ? "brew install --cask ruffle"
      : "flatpak install flathub rs.ruffle.Ruffle   # or AUR: yay -S ruffle-nightly-bin";

  return (
    <div className="w-full max-w-md mx-auto p-6 rounded-2xl bg-[#161621]/95 border border-[#2a283d] text-center space-y-4 shadow-2xl">
      <div className="w-16 h-16 mx-auto rounded-2xl bg-gradient-to-br from-amber-500/20 to-[#967abc]/25 border border-amber-500/30 flex items-center justify-center">
        <Gamepad2 className="w-8 h-8 text-amber-300" />
      </div>

      <div className="space-y-1">
        <div className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full text-[11px] font-bold uppercase tracking-wider bg-amber-500/15 text-amber-300 border border-amber-500/30">
          Adobe Flash (SWF)
        </div>
        <p className="text-xs text-[#9e98aa] break-all font-mono pt-1">{fileName}</p>
      </div>

      <div className="flex flex-wrap items-center justify-center gap-2 pt-1">
        {ruffle?.available && (
          <button
            type="button"
            onClick={launchRuffle}
            className="px-4 py-2 rounded-xl text-sm font-medium bg-[#967abc] hover:bg-[#967abc]/80 text-white flex items-center gap-1.5 transition-colors"
          >
            <Play className="w-4 h-4 fill-current" />
            Play in Ruffle
          </button>
        )}
        <button
          type="button"
          onClick={openDefaultApp}
          className="px-3.5 py-2 rounded-xl text-xs font-medium bg-[#1d1b2d] hover:bg-[#4c4b5a] text-gray-200 flex items-center gap-1.5 transition-colors"
        >
          <ExternalLink className="w-3.5 h-3.5" />
          Open Externally
        </button>
        <button
          type="button"
          onClick={revealInFolder}
          className="px-3.5 py-2 rounded-xl text-xs font-medium bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#9e98aa] hover:text-white flex items-center gap-1.5 transition-colors"
        >
          <FolderOpen className="w-3.5 h-3.5" />
          Reveal File
        </button>
      </div>

      {ruffle && !ruffle.available && (
        <div className="text-left p-3 rounded-xl bg-[#0f0f17] border border-[#1d1b2d] space-y-2">
          <div className="flex items-center justify-between gap-2">
            <span className="text-xs font-medium text-amber-200">Ruffle player not detected</span>
            <button
              type="button"
              onClick={checkRuffle}
              disabled={checking}
              className="text-[11px] px-2 py-0.5 rounded bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#9e98aa] hover:text-white flex items-center gap-1"
            >
              <RefreshCw className={`w-3 h-3 ${checking ? "animate-spin" : ""}`} />
              Re-check
            </button>
          </div>
          <p className="text-[11px] text-[#9e98aa]">
            Install the open-source <b>Ruffle</b> Flash emulator to play interactive SWF games and animations safely:
          </p>
          <div className="text-[10px] font-mono bg-[#161621] border border-[#1d1b2d] rounded-lg px-2.5 py-1.5 text-gray-200 select-all">
            {installCmd}
          </div>
          {openExternalUrl && (
            <div className="flex items-center gap-3 pt-0.5 text-[11px]">
              <button
                type="button"
                onClick={() => openExternalUrl("https://ruffle.rs/#downloads")}
                className="text-[#967abc] hover:underline"
              >
                ruffle.rs downloads →
              </button>
              {source === "e621" && sourceId && (
                <button
                  type="button"
                  onClick={() => openExternalUrl(`https://e621.net/posts/${sourceId}`)}
                  className="text-[#9e98aa] hover:text-white hover:underline"
                >
                  Open post on e621
                </button>
              )}
            </div>
          )}
        </div>
      )}

      {error && <div className="text-xs text-red-300">{error}</div>}
    </div>
  );
}
