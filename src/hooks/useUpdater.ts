/** GitHub release update check, SHA-256 verified download, and progress state hook. */
import { useState, useEffect, useCallback } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  UpdateCheckResult,
  UpdateDownloadProgress,
  UpdateDownloadResult,
} from "../types";

export function useUpdater(toast: (msg: string, type?: "info" | "error" | "success") => void) {
  const [autoCheckUpdates, setAutoCheckUpdates] = useState(
    () => localStorage.getItem("auto_check_updates") !== "false",
  );
  useEffect(() => {
    localStorage.setItem("auto_check_updates", String(autoCheckUpdates));
  }, [autoCheckUpdates]);

  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResult | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [downloadingUpdate, setDownloadingUpdate] = useState(false);
  const [updateDownloadProgress, setUpdateDownloadProgress] =
    useState<UpdateDownloadProgress | null>(null);
  const [downloadedUpdate, setDownloadedUpdate] = useState<UpdateDownloadResult | null>(null);

  const checkForUpdates = useCallback(
    async (manual = false) => {
      setCheckingUpdate(true);
      try {
        const res = await invoke<UpdateCheckResult>("check_for_updates");
        setUpdateInfo(res);
        if (manual) {
          if (res.update_available) {
            toast(`Update v${res.latest_version} is available!`, "success");
          } else {
            toast(`TailBurrow v${res.current_version} is up to date.`, "success");
          }
        }
      } catch (e) {
        if (manual) {
          toast("Update check failed: " + (e instanceof Error ? e.message : String(e)), "error");
        }
      } finally {
        setCheckingUpdate(false);
      }
    },
    [toast],
  );

  const downloadRecommendedUpdate = useCallback(async () => {
    const asset = updateInfo?.recommended_asset;
    if (!asset || downloadingUpdate) return;
    setDownloadingUpdate(true);
    setUpdateDownloadProgress({
      downloaded_bytes: 0,
      total_bytes: asset.size,
      filename: asset.name,
    });
    try {
      const res = await invoke<UpdateDownloadResult>("download_update_asset", {
        downloadUrl: asset.download_url,
        filename: asset.name,
        checksumsUrl: updateInfo?.checksums_url ?? null,
      });
      setDownloadedUpdate(res);
      toast(
        res.verified
          ? `Downloaded ${asset.name} (SHA-256 verified).`
          : `Downloaded ${asset.name} to your Downloads folder.`,
        "success",
      );
    } catch (e) {
      toast("Update download failed: " + (e instanceof Error ? e.message : String(e)), "error");
    } finally {
      setDownloadingUpdate(false);
      setUpdateDownloadProgress(null);
    }
  }, [updateInfo, downloadingUpdate, toast]);

  useEffect(() => {
    if (!autoCheckUpdates) return;
    const t = setTimeout(() => {
      checkForUpdates(false);
    }, 2500);
    return () => clearTimeout(t);
  }, []);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | null = null;
    listen<UpdateDownloadProgress>("update-download-progress", (e) => {
      if (active) setUpdateDownloadProgress(e.payload);
    })
      .then((fn) => {
        if (active) unlisten = fn;
        else fn();
      })
      .catch(() => {});
    return () => {
      active = false;
      if (unlisten) unlisten();
    };
  }, []);

  return {
    autoCheckUpdates,
    setAutoCheckUpdates,
    updateInfo,
    checkingUpdate,
    downloadingUpdate,
    updateDownloadProgress,
    downloadedUpdate,
    checkForUpdates,
    downloadRecommendedUpdate,
  };
}
