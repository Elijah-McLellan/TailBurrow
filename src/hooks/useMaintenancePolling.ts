/** Polls active background maintenance jobs and e621 sync status until completion. */
import { useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { DeletedPostInfo, MaintenanceProgress, SyncStatus } from "../types";

export function useMaintenancePolling(opts: {
  showSettings: boolean;
  deletedCheckStatus: MaintenanceProgress | null;
  setDeletedCheckStatus: React.Dispatch<React.SetStateAction<MaintenanceProgress | null>>;
  setDeletedResults: React.Dispatch<React.SetStateAction<DeletedPostInfo[]>>;
  metaUpdateStatus: MaintenanceProgress | null;
  setMetaUpdateStatus: React.Dispatch<React.SetStateAction<MaintenanceProgress | null>>;
  faUpgradeStatus: MaintenanceProgress | null;
  setFaUpgradeStatus: React.Dispatch<React.SetStateAction<MaintenanceProgress | null>>;
  syncStatus: SyncStatus | null;
  setSyncStatus: React.Dispatch<React.SetStateAction<SyncStatus | null>>;
  syncWasRunningRef: React.MutableRefObject<boolean>;
  loadData: (append: boolean) => Promise<void>;
  toast: (msg: string, type?: "info" | "error" | "success") => void;
}) {
  const {
    showSettings,
    deletedCheckStatus,
    setDeletedCheckStatus,
    setDeletedResults,
    metaUpdateStatus,
    setMetaUpdateStatus,
    faUpgradeStatus,
    setFaUpgradeStatus,
    syncStatus,
    setSyncStatus,
    syncWasRunningRef,
    loadData,
    toast,
  } = opts;

  const lastSyncErrorRef = useRef<string | null>(null);
  const prevSyncRunningRef = useRef(false);

  // Maintenance jobs polling (stays active across settings tab switches & modal close)
  useEffect(() => {
    const anyRunning =
      deletedCheckStatus?.running || metaUpdateStatus?.running || faUpgradeStatus?.running;
    if (!anyRunning) return;
    const tick = async () => {
      try {
        if (deletedCheckStatus?.running) {
          const st = await invoke<MaintenanceProgress>("maintenance_deleted_check_status");
          setDeletedCheckStatus(st);
          if (!st.running) {
            try {
              setDeletedResults(await invoke<DeletedPostInfo[]>("maintenance_get_deleted_results"));
            } catch {
              /* ignore */
            }
            loadData(false);
          }
        }
      } catch {
        /* ignore */
      }
      try {
        if (metaUpdateStatus?.running) {
          const st = await invoke<MaintenanceProgress>("maintenance_metadata_update_status");
          setMetaUpdateStatus(st);
          if (!st.running) loadData(false);
        }
      } catch {
        /* ignore */
      }
      try {
        if (faUpgradeStatus?.running) {
          const st = await invoke<MaintenanceProgress>("maintenance_fa_upgrade_status");
          setFaUpgradeStatus(st);
          if (!st.running) loadData(false);
        }
      } catch {
        /* ignore */
      }
    };
    tick();
    const t = setInterval(tick, 1000);
    return () => clearInterval(t);
  }, [
    deletedCheckStatus?.running,
    metaUpdateStatus?.running,
    faUpgradeStatus?.running,
    setDeletedCheckStatus,
    setDeletedResults,
    setMetaUpdateStatus,
    setFaUpgradeStatus,
    loadData,
  ]);

  // e621 sync status polling
  useEffect(() => {
    if (!showSettings && !syncStatus?.running) return;
    const tick = async () => {
      try {
        const st = await invoke<SyncStatus>("e621_sync_status");
        setSyncStatus(st);
        const wasRunning = prevSyncRunningRef.current;
        prevSyncRunningRef.current = st.running;
        if (st.running && !wasRunning) lastSyncErrorRef.current = null;
        if (st.last_error && st.last_error !== lastSyncErrorRef.current) {
          lastSyncErrorRef.current = st.last_error;
          toast("e621 sync: " + st.last_error, "error");
        }
        if (!st.last_error) lastSyncErrorRef.current = null;
        if (syncWasRunningRef.current && !st.running) await loadData(false);
        syncWasRunningRef.current = st.running;
      } catch {
        /* ignore */
      }
    };
    tick();
    const t = setInterval(tick, 1000);
    return () => clearInterval(t);
  }, [showSettings, syncStatus?.running, setSyncStatus, syncWasRunningRef, loadData, toast]);
}
