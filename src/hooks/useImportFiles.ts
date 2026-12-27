/** State and Tauri drag-and-drop hook for importing local image and video files into the library. */
import { useState, useEffect, useRef, useCallback } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open as openDialog } from "@tauri-apps/plugin-dialog";

import { VIDEO_EXTENSIONS } from "../constants";

const ALLOWED_DROP_EXTS = new Set(["png", "jpg", "jpeg", "gif", "webp", "avif", ...VIDEO_EXTENSIONS]);

const IMPORT_DIALOG_FILTERS = [
  { name: "Images", extensions: ["png", "jpg", "jpeg", "gif", "webp", "avif"] },
  { name: "Videos", extensions: VIDEO_EXTENSIONS },
  { name: "All Files", extensions: ["*"] },
];

export function useImportFiles(opts: {
  libraryRoot: string;
  isLocked: boolean;
  reloadLibrary: () => Promise<void>;
  toast: (msg: string, type?: "info" | "error" | "success") => void;
}) {
  const { libraryRoot, isLocked, reloadLibrary, toast } = opts;

  const [showImportModal, setShowImportModal] = useState(false);
  const [importFiles, setImportFiles] = useState<string[]>([]);
  const [importTagInput, setImportTagInput] = useState("");
  const [importTags, setImportTags] = useState<string[]>([]);
  const [importRating, setImportRating] = useState<string>("s");
  const [importSourceInput, setImportSourceInput] = useState("");
  const [importSources, setImportSources] = useState<string[]>([]);
  const [importLoading, setImportLoading] = useState(false);
  const [isDraggingFiles, setIsDraggingFiles] = useState(false);

  const importModalOpenRef = useRef(false);
  useEffect(() => {
    importModalOpenRef.current = showImportModal;
  }, [showImportModal]);

  useEffect(() => {
    if (!libraryRoot || isLocked) return;
    let active = true;
    let unlisten: (() => void) | null = null;

    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (!active) return;
        const payload = event.payload;
        if (payload.type === "enter" || payload.type === "over") {
          setIsDraggingFiles(true);
        } else if (payload.type === "leave") {
          setIsDraggingFiles(false);
        } else if (payload.type === "drop") {
          setIsDraggingFiles(false);
          const supported = (payload.paths || []).filter((p) => {
            const ext = p.split(".").pop()?.toLowerCase() ?? "";
            return ALLOWED_DROP_EXTS.has(ext);
          });
          if (supported.length === 0) {
            toast("No supported image or video files found.", "info");
            return;
          }
          if (importModalOpenRef.current) {
            setImportFiles((prev) => Array.from(new Set([...prev, ...supported])));
          } else {
            setImportFiles(Array.from(new Set(supported)));
            setImportTags([]);
            setImportTagInput("");
            setImportRating("s");
            setImportSources([]);
            setImportSourceInput("");
            setShowImportModal(true);
          }
        }
      })
      .then((fn) => {
        if (active) unlisten = fn;
        else fn();
      })
      .catch(() => {});

    return () => {
      active = false;
      setIsDraggingFiles(false);
      if (unlisten) unlisten();
    };
  }, [libraryRoot, isLocked, toast]);

  const selectImportFiles = useCallback(async () => {
    const files = await openDialog({ multiple: true, filters: IMPORT_DIALOG_FILTERS });
    if (!files) return;
    const paths = Array.isArray(files) ? files : [files];
    setImportFiles((prev) => {
      const set = new Set(prev);
      paths.forEach((p) => set.add(p));
      return Array.from(set);
    });
  }, []);

  const openImportModal = useCallback(async () => {
    const files = await openDialog({ multiple: true, filters: IMPORT_DIALOG_FILTERS });
    if (!files) return;
    const paths = Array.isArray(files) ? files : [files];
    if (paths.length === 0) return;
    setImportFiles(paths);
    setImportTags([]);
    setImportTagInput("");
    setImportRating("s");
    setImportSources([]);
    setImportSourceInput("");
    setShowImportModal(true);
  }, []);

  const handleImport = useCallback(async () => {
    if (importFiles.length === 0) return;
    setImportLoading(true);
    try {
      const result = await invoke<number>("import_local_files", {
        filePaths: importFiles,
        tags: importTags,
        rating: importRating,
        sources: importSources,
      });
      toast(`Imported ${result} file(s).`, "success");
      setShowImportModal(false);
      setImportFiles([]);
      setImportTags([]);
      setImportRating("s");
      setImportSources([]);
      setImportTagInput("");
      setImportSourceInput("");
      await reloadLibrary();
    } catch (e) {
      toast("Import failed: " + (e instanceof Error ? e.message : String(e)), "error");
    } finally {
      setImportLoading(false);
    }
  }, [importFiles, importTags, importRating, importSources, reloadLibrary, toast]);

  return {
    showImportModal, setShowImportModal,
    importFiles, setImportFiles,
    importTagInput, setImportTagInput,
    importTags, setImportTags,
    importRating, setImportRating,
    importSourceInput, setImportSourceInput,
    importSources, setImportSources,
    importLoading,
    isDraggingFiles,
    selectImportFiles,
    openImportModal,
    handleImport,
  };
}
