/** e621/FA/Twitter credentials, sync orchestration, and maintenance job status hook. */
import { useState, useEffect, useRef, useCallback } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  E621CredInfo, SyncStatus, UnavailableDto,
  FaCredInfo, FASyncStatus, TwitterCredInfo, TwitterSyncStatus,
  MaintenanceProgress, DeletedPostInfo,
} from "../types";
import { parsePositiveInt } from "../helpers";

export interface UseSyncStateReturn {
  // e621
  e621CredInfo: E621CredInfo;
  setE621CredInfo: React.Dispatch<React.SetStateAction<E621CredInfo>>;
  apiUsername: string;
  setApiUsername: React.Dispatch<React.SetStateAction<string>>;
  apiKey: string;
  setApiKey: React.Dispatch<React.SetStateAction<string>>;
  verifyingE621: boolean;
  e621AuthError: string | null;
  setE621AuthError: React.Dispatch<React.SetStateAction<string | null>>;
  credWarned: boolean;
  setCredWarned: React.Dispatch<React.SetStateAction<boolean>>;
  credScreenDismissed: boolean;
  setCredScreenDismissed: React.Dispatch<React.SetStateAction<boolean>>;
  isEditingE621: boolean;
  setIsEditingE621: React.Dispatch<React.SetStateAction<boolean>>;
  syncMaxNew: string;
  setSyncMaxNew: React.Dispatch<React.SetStateAction<string>>;
  syncFullMode: boolean;
  setSyncFullMode: React.Dispatch<React.SetStateAction<boolean>>;
  syncStatus: SyncStatus | null;
  setSyncStatus: React.Dispatch<React.SetStateAction<SyncStatus | null>>;
  showUnavailable: boolean;
  setShowUnavailable: React.Dispatch<React.SetStateAction<boolean>>;
  unavailableList: UnavailableDto[];
  setUnavailableList: React.Dispatch<React.SetStateAction<UnavailableDto[]>>;
  syncWasRunningRef: React.MutableRefObject<boolean>;

  // FA
  faCreds: FACreds;
  setFaCreds: React.Dispatch<React.SetStateAction<FACreds>>;
  faStatus: FASyncStatus | null;
  setFaStatus: React.Dispatch<React.SetStateAction<FASyncStatus | null>>;
  isEditingFA: boolean;
  setIsEditingFA: React.Dispatch<React.SetStateAction<boolean>>;
  faCredsSet: boolean;
  setFaCredsSet: React.Dispatch<React.SetStateAction<boolean>>;
  faUsername: string | null;
  setFaUsername: React.Dispatch<React.SetStateAction<string | null>>;
  faTargetUsername: string;
  setFaTargetUsername: React.Dispatch<React.SetStateAction<string>>;
  faLoggingIn: boolean;
  faLimit: string;
  setFaLimit: React.Dispatch<React.SetStateAction<string>>;
  faFullMode: boolean;
  setFaFullMode: React.Dispatch<React.SetStateAction<boolean>>;

  // Twitter / X
  twitterUsername: string | null;
  setTwitterUsername: React.Dispatch<React.SetStateAction<string | null>>;
  twitterCredsSet: boolean;
  setTwitterCredsSet: React.Dispatch<React.SetStateAction<boolean>>;
  twitterLoggingIn: boolean;
  twitterStatus: TwitterSyncStatus | null;
  setTwitterStatus: React.Dispatch<React.SetStateAction<TwitterSyncStatus | null>>;
  twitterLimit: string;
  setTwitterLimit: React.Dispatch<React.SetStateAction<string>>;
  twitterFullMode: boolean;
  setTwitterFullMode: React.Dispatch<React.SetStateAction<boolean>>;

  // Maintenance
  deletedCheckStatus: MaintenanceProgress | null;
  setDeletedCheckStatus: React.Dispatch<React.SetStateAction<MaintenanceProgress | null>>;
  metaUpdateStatus: MaintenanceProgress | null;
  setMetaUpdateStatus: React.Dispatch<React.SetStateAction<MaintenanceProgress | null>>;
  faUpgradeStatus: MaintenanceProgress | null;
  setFaUpgradeStatus: React.Dispatch<React.SetStateAction<MaintenanceProgress | null>>;
  deletedResults: DeletedPostInfo[];
  setDeletedResults: React.Dispatch<React.SetStateAction<DeletedPostInfo[]>>;
  unfavoritingDeleted: boolean;
  setUnfavoritingDeleted: React.Dispatch<React.SetStateAction<boolean>>;
  unfavoriteProgress: { current: number; total: number };
  setUnfavoriteProgress: React.Dispatch<React.SetStateAction<{ current: number; total: number }>>;

  // Actions
  refreshE621CredInfo: () => Promise<void>;
  saveE621Credentials: () => Promise<boolean>;
  testE621Connection: () => Promise<void>;
  startSync: () => Promise<void>;
  cancelSync: () => Promise<void>;
  loadUnavailable: () => Promise<void>;
  clearUnavailable: () => Promise<void>;
  refreshFaCreds: () => Promise<void>;
  openFaLoginWindow: () => Promise<void>;
  focusFaWindow: () => Promise<void>;
  saveFaTargetUsername: (username: string) => Promise<void>;
  startFaSync: () => Promise<void>;
  cancelFaSync: () => Promise<void>;
  refreshTwitterCreds: () => Promise<void>;
  openTwitterLoginWindow: () => Promise<void>;
  focusTwitterWindow: () => Promise<void>;
  startTwitterSync: () => Promise<void>;
  cancelTwitterSync: () => Promise<void>;
  syncAll: () => Promise<SyncAllResult>;
  startDeletedCheck: () => Promise<void>;
  startMetadataUpdate: () => Promise<void>;
  startFaUpgrade: () => Promise<void>;
  cancelDeletedCheck: () => Promise<void>;
  cancelMetadataUpdate: () => Promise<void>;
  cancelFaUpgrade: () => Promise<void>;
  unfavoriteDeletedPosts: () => Promise<void>;
}

export interface FACreds {
  a: string;
  b: string;
}

export type SyncAllResult = {
  sources: string[];
  e621?: { added: number; skipped: number; failed: number; unavailable: number };
  fa?: { imported: number; upgraded: number; errors: number };
  twitter?: { imported: number; errors: number };
  errors: string[];
};

async function waitForSync<T extends { running: boolean }>(get: () => Promise<T>, label: string): Promise<T> {
  const started = Date.now();
  let sawRunning = false;
  while (Date.now() - started < 8 * 60 * 60 * 1000) {
    const status = await get();
    if (status.running) {
      sawRunning = true;
    } else if (sawRunning || Date.now() - started >= 5000) {
      return status;
    }
    await new Promise<void>(resolve => { setTimeout(resolve, 500); });
  }
  throw new Error(`${label} sync timed out`);
}

export function useSyncState(
  loadData: (append: boolean) => Promise<void>,
  toast: (message: string, type?: "info" | "error" | "success") => void,
  safeMode = false,
): UseSyncStateReturn {

  // e621
  const [e621CredInfo, setE621CredInfo] = useState<E621CredInfo>({ username: null, has_api_key: false });
  const [apiUsername, setApiUsername] = useState('');
  const [apiKey, setApiKey] = useState('');
  const [verifyingE621, setVerifyingE621] = useState(false);
  const [e621AuthError, setE621AuthError] = useState<string | null>(null);
  const [credWarned, setCredWarned] = useState(false);
  const [credScreenDismissed, setCredScreenDismissed] = useState(false);
  const [isEditingE621, setIsEditingE621] = useState(false);
  const [syncMaxNew, setSyncMaxNew] = useState('');
  const [syncFullMode, setSyncFullMode] = useState(false);
  const [syncStatus, setSyncStatus] = useState<SyncStatus | null>(null);
  const [showUnavailable, setShowUnavailable] = useState(false);
  const [unavailableList, setUnavailableList] = useState<UnavailableDto[]>([]);
  const syncWasRunningRef = useRef(false);

  // FA
  const [faCreds, setFaCreds] = useState<FACreds>({ a: '', b: '' });
  const [faStatus, setFaStatus] = useState<FASyncStatus | null>(null);
  const [isEditingFA, setIsEditingFA] = useState(false);
  const [faCredsSet, setFaCredsSet] = useState(false);
  const [faUsername, setFaUsername] = useState<string | null>(null);
  const [faTargetUsername, setFaTargetUsername] = useState('');
  const [faLoggingIn, setFaLoggingIn] = useState(false);
  const [faLimit, setFaLimit] = useState('');
  const [faFullMode, setFaFullMode] = useState(false);
  const prevFaRunningRef = useRef(false);

  // Twitter / X
  const [twitterUsername, setTwitterUsername] = useState<string | null>(null);
  const [twitterCredsSet, setTwitterCredsSet] = useState(false);
  const [twitterLoggingIn, setTwitterLoggingIn] = useState(false);
  const [twitterStatus, setTwitterStatus] = useState<TwitterSyncStatus | null>(null);
  const [twitterLimit, setTwitterLimit] = useState('');
  const [twitterFullMode, setTwitterFullMode] = useState(false);
  const prevTwitterRunningRef = useRef(false);
  const syncAllRunningRef = useRef(false);

  // Maintenance
  const [deletedCheckStatus, setDeletedCheckStatus] = useState<MaintenanceProgress | null>(null);
  const [metaUpdateStatus, setMetaUpdateStatus] = useState<MaintenanceProgress | null>(null);
  const [faUpgradeStatus, setFaUpgradeStatus] = useState<MaintenanceProgress | null>(null);
  const [deletedResults, setDeletedResults] = useState<DeletedPostInfo[]>([]);
  const [unfavoritingDeleted, setUnfavoritingDeleted] = useState(false);
  const [unfavoriteProgress, setUnfavoriteProgress] = useState({ current: 0, total: 0 });

  // ── e621 ──
  const refreshE621CredInfo = useCallback(async () => {
    const info = await invoke<E621CredInfo>("e621_get_cred_info");
    setE621CredInfo(info);
    if (info.username) setApiUsername(info.username);
  }, []);

  const saveE621Credentials = useCallback(async (): Promise<boolean> => {
    const username = apiUsername.trim();
    const key = apiKey.trim();
    if (!username || !key) {
      setE621AuthError("Please enter both your e621 username and API key.");
      return false;
    }

    setVerifyingE621(true);
    setE621AuthError(null);
    try {
      await invoke("e621_verify_credentials", { username, apiKey: key });
      await invoke("e621_set_credentials", { username, apiKey: key });
      setApiKey("");
      await refreshE621CredInfo();
      setCredWarned(false);
      toast("Verified and saved e621 credentials.", "success");
      return true;
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      setE621AuthError(msg);
      toast(msg, "error");
      return false;
    } finally {
      setVerifyingE621(false);
    }
  }, [apiUsername, apiKey, refreshE621CredInfo, toast]);

  const testE621Connection = useCallback(async () => {
    setVerifyingE621(true);
    setE621AuthError(null);
    try {
      await invoke("e621_test_connection");
      toast("Connected to e621 successfully.", "success");
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      setE621AuthError(msg);
      toast(msg, "error");
    } finally {
      setVerifyingE621(false);
    }
  }, [toast]);

  const refreshSyncStatus = useCallback(async () => {
    setSyncStatus(await invoke<SyncStatus>("e621_sync_status"));
  }, []);

  const startSync = useCallback(async () => {
    const parsed = parsePositiveInt(syncMaxNew);
    if (!parsed.ok) { toast("Stop-after-N must be a positive number or blank.", "error"); return; }
    await invoke("e621_sync_start", { maxNewDownloads: parsed.value, forceFullSync: syncFullMode });
    syncWasRunningRef.current = true;
    await refreshSyncStatus();
  }, [syncMaxNew, syncFullMode, refreshSyncStatus, toast]);

  const cancelSync = useCallback(async () => {
    await invoke("e621_sync_cancel");
    await refreshSyncStatus();
  }, [refreshSyncStatus]);

  useEffect(() => {
    setUnavailableList([]);
    setShowUnavailable(false);
  }, [safeMode]);

  const loadUnavailable = useCallback(async () => {
    setUnavailableList(await invoke<UnavailableDto[]>("e621_unavailable_list", { limit: 200, safeMode }));
    setShowUnavailable(true);
  }, [safeMode]);

  const clearUnavailable = useCallback(async () => {
    try {
      await invoke("e621_clear_unavailable");
      setUnavailableList([]);
    } catch (e) {
      console.error("Failed to clear unavailable list:", e);
    }
  }, []);

  // ── FA ──
  const refreshFaCreds = useCallback(async () => {
    try {
      const info = await invoke<FaCredInfo>("fa_get_cred_info");
      setFaCredsSet(info.has_creds || !!info.username);
      setFaUsername(info.username ?? null);
      setFaTargetUsername(info.target_username ?? '');
    } catch (error) {
      console.error("Failed to check FA creds:", error);
    }
  }, []);

  // Subscribe to live FA sync progress & browser sign-in events
  useEffect(() => {
    let active = true;
    const unlisteners: (() => void)[] = [];
    listen<FASyncStatus>("fa-sync-progress", (ev) => {
      if (!active) return;
      const st = ev.payload;
      const wasRunning = prevFaRunningRef.current;
      prevFaRunningRef.current = st.running;
      setFaStatus(st);
      if (wasRunning && !st.running) {
        loadData(false);
        refreshFaCreds();
      }
    }).then((fn) => { if (active) unlisteners.push(fn); else fn(); }).catch(() => {});

    listen<string | null>("fa-auth-updated", (ev) => {
      if (!active) return;
      if (ev.payload) setFaUsername(ev.payload);
      refreshFaCreds();
    }).then((fn) => { if (active) unlisteners.push(fn); else fn(); }).catch(() => {});

    return () => {
      active = false;
      unlisteners.forEach((fn) => fn());
    };
  }, [loadData, refreshFaCreds]);

  const openFaLoginWindow = useCallback(async () => {
    if (faLoggingIn) return;
    setFaLoggingIn(true);
    try {
      const detected = await invoke<string | null>("fa_open_login_window");
      await refreshFaCreds();
      if (detected) {
        toast(`Signed in to FurAffinity as ${detected}.`, "success");
      }
    } catch (e) {
      toast(e instanceof Error ? e.message : String(e), "error");
    } finally {
      setFaLoggingIn(false);
    }
  }, [faLoggingIn, refreshFaCreds, toast]);

  const focusFaWindow = useCallback(async () => {
    try {
      await invoke<boolean>("fa_focus_window");
    } catch {
      /* ignore */
    }
  }, []);

  const saveFaTargetUsername = useCallback(async (username: string) => {
    try {
      await invoke("fa_set_target_username", { targetUsername: username });
      setFaTargetUsername(username.trim());
      toast(username.trim() ? `Target FurAffinity user set to ${username.trim()}.` : "Target user reset to your own FurAffinity account.", "success");
    } catch (e) {
      toast(e instanceof Error ? e.message : String(e), "error");
    }
  }, [toast]);

  const startFaSync = useCallback(async () => {
    if (faCreds.a.trim()) {
      try {
        await invoke("fa_set_credentials", {
          a: faCreds.a,
          b: faCreds.b,
          targetUsername: faTargetUsername.trim() || null,
        });
        setFaCredsSet(true);
        setFaCreds({ a: '', b: '' });
      } catch (e) {
        toast(e instanceof Error ? e.message : String(e), "error");
        return;
      }
    }

    const parsed = parsePositiveInt(faLimit);
    if (!parsed.ok) { toast("Limit must be a positive number or blank.", "error"); return; }

    try {
      await invoke("fa_start_sync", {
        limit: parsed.value,
        forceFullSync: faFullMode,
        targetUsername: faTargetUsername.trim() || null,
      });
      prevFaRunningRef.current = true;
      const st = await invoke<FASyncStatus>("fa_sync_status");
      setFaStatus(st);
    } catch (e) {
      toast(e instanceof Error ? e.message : String(e), "error");
    }
  }, [faCreds, faLimit, faFullMode, faTargetUsername, toast]);

  const cancelFaSync = useCallback(async () => {
    await invoke("fa_cancel_sync");
  }, []);

  // ── Twitter / X (Native WebView Session) ──
  const refreshTwitterCreds = useCallback(async () => {
    try {
      const info = await invoke<TwitterCredInfo>("twitter_get_cred_info");
      setTwitterCredsSet(info.has_creds || !!info.username);
      setTwitterUsername(info.username ?? null);
    } catch (error) {
      console.error("Failed to check Twitter creds:", error);
    }
  }, []);

  useEffect(() => {
    let active = true;
    const unlisteners: (() => void)[] = [];
    listen<TwitterSyncStatus>("twitter-sync-progress", (ev) => {
      if (!active) return;
      const st = ev.payload;
      const wasRunning = prevTwitterRunningRef.current;
      prevTwitterRunningRef.current = st.running;
      setTwitterStatus(st);
      if (wasRunning && !st.running) {
        loadData(false);
        refreshTwitterCreds();
      }
    }).then((fn) => { if (active) unlisteners.push(fn); else fn(); }).catch(() => {});

    listen<string | null>("twitter-auth-updated", (ev) => {
      if (!active) return;
      if (ev.payload) setTwitterUsername(ev.payload);
      refreshTwitterCreds();
    }).then((fn) => { if (active) unlisteners.push(fn); else fn(); }).catch(() => {});

    return () => {
      active = false;
      unlisteners.forEach((fn) => fn());
    };
  }, [loadData, refreshTwitterCreds]);

  const openTwitterLoginWindow = useCallback(async () => {
    if (twitterLoggingIn) return;
    setTwitterLoggingIn(true);
    try {
      const detected = await invoke<string | null>("twitter_open_login_window");
      await refreshTwitterCreds();
      if (detected) {
        toast(`Signed in to Twitter / X as @${detected}.`, "success");
      } else {
        toast("Signed in to Twitter / X.", "success");
      }
    } catch (e) {
      toast(e instanceof Error ? e.message : String(e), "error");
    } finally {
      setTwitterLoggingIn(false);
    }
  }, [twitterLoggingIn, refreshTwitterCreds, toast]);

  const focusTwitterWindow = useCallback(async () => {
    try {
      await invoke<boolean>("twitter_focus_window");
    } catch {
      /* ignore */
    }
  }, []);

  const startTwitterSync = useCallback(async () => {
    const parsed = parsePositiveInt(twitterLimit);
    if (!parsed.ok) { toast("Limit must be a positive number or blank.", "error"); return; }

    try {
      await invoke("twitter_start_sync", {
        limit: parsed.value,
        forceFullSync: twitterFullMode,
      });
      prevTwitterRunningRef.current = true;
      const st = await invoke<TwitterSyncStatus>("twitter_sync_status");
      setTwitterStatus(st);
    } catch (e) {
      toast(e instanceof Error ? e.message : String(e), "error");
    }
  }, [twitterLimit, twitterFullMode, toast]);

  const cancelTwitterSync = useCallback(async () => {
    await invoke("twitter_cancel_sync");
  }, []);

  const syncAll = useCallback(async (): Promise<SyncAllResult> => {
    if (syncAllRunningRef.current) throw new Error("A sync is already running.");
    syncAllRunningRef.current = true;
    const result: SyncAllResult = { sources: [], errors: [] };

    try {
      const [e621Info, faInfo, twitterInfo] = await Promise.all([
        invoke<E621CredInfo>("e621_get_cred_info").catch(() => null),
        invoke<FaCredInfo>("fa_get_cred_info").catch(() => null),
        invoke<TwitterCredInfo>("twitter_get_cred_info").catch(() => null),
      ]);

      if (e621Info?.has_api_key) {
        try {
          await invoke("e621_sync_start", { maxNewDownloads: null, forceFullSync: false });
          const status = await waitForSync(() => invoke<SyncStatus>("e621_sync_status"), "e621");
          setSyncStatus(status);
          result.sources.push("e621");
          result.e621 = {
            added: status.downloaded_ok,
            skipped: status.skipped_existing,
            failed: status.failed_downloads,
            unavailable: status.unavailable,
          };
          if (status.last_error) result.errors.push(`e621: ${status.last_error}`);
        } catch (e) {
          result.errors.push(`e621: ${e instanceof Error ? e.message : String(e)}`);
        }
      }

      if (faInfo?.has_creds || faInfo?.username) {
        try {
          await invoke("fa_start_sync", { limit: null, forceFullSync: false, targetUsername: null });
          const status = await waitForSync(() => invoke<FASyncStatus>("fa_sync_status"), "FurAffinity");
          setFaStatus(status);
          result.sources.push("FurAffinity");
          result.fa = { imported: status.imported, upgraded: status.upgraded, errors: status.errors };
          if (status.last_error) result.errors.push(`FurAffinity: ${status.last_error}`);
        } catch (e) {
          result.errors.push(`FurAffinity: ${e instanceof Error ? e.message : String(e)}`);
        }
      }

      if (twitterInfo?.has_creds || twitterInfo?.username) {
        try {
          await invoke("twitter_start_sync", { limit: null, forceFullSync: false });
          const status = await waitForSync(() => invoke<TwitterSyncStatus>("twitter_sync_status"), "Twitter");
          setTwitterStatus(status);
          result.sources.push("Twitter");
          result.twitter = { imported: status.imported, errors: status.errors };
          if (status.last_error) result.errors.push(`Twitter: ${status.last_error}`);
        } catch (e) {
          result.errors.push(`Twitter: ${e instanceof Error ? e.message : String(e)}`);
        }
      }

      if (result.sources.length > 0) await loadData(false);
      return result;
    } finally {
      syncAllRunningRef.current = false;
    }
  }, [loadData]);


  const startDeletedCheck = useCallback(async () => {
    try {
      await invoke("maintenance_start_deleted_check");
      setDeletedCheckStatus({ running: true, current: 0, total: 0, message: "Starting..." });
    } catch (e) { toast("Failed: " + String(e), "error"); }
  }, [toast]);

  const startMetadataUpdate = useCallback(async () => {
    try {
      await invoke("maintenance_start_metadata_update");
      setMetaUpdateStatus({ running: true, current: 0, total: 0, message: "Starting..." });
    } catch (e) { toast("Failed: " + String(e), "error"); }
  }, [toast]);

  const startFaUpgrade = useCallback(async () => {
    try {
      await invoke("maintenance_start_fa_upgrade");
      setFaUpgradeStatus({ running: true, current: 0, total: 0, message: "Starting..." });
    } catch (e) { toast("Failed: " + String(e), "error"); }
  }, [toast]);

  const cancelDeletedCheck = useCallback(async () => {
    try {
      await invoke("maintenance_cancel_deleted_check");
    } catch (e) { console.error("Failed to cancel deleted check:", e); }
  }, []);

  const cancelMetadataUpdate = useCallback(async () => {
    try {
      await invoke("maintenance_cancel_metadata_update");
    } catch (e) { console.error("Failed to cancel metadata update:", e); }
  }, []);

  const cancelFaUpgrade = useCallback(async () => {
    try {
      await invoke("maintenance_cancel_fa_upgrade");
    } catch (e) { console.error("Failed to cancel FA upgrade:", e); }
  }, []);

  const unfavoriteDeletedPosts = useCallback(async () => {
    const posts = deletedResults;
    if (posts.length === 0) return;

    setUnfavoritingDeleted(true);
    setUnfavoriteProgress({ current: 0, total: posts.length });

    let success = 0;
    for (let i = 0; i < posts.length; i++) {
      try {
        await invoke("e621_unfavorite", { postId: posts[i].post_id });
        success++;
      } catch (e) {
        console.error("Failed to unfavorite:", posts[i].post_id, e);
      }
      setUnfavoriteProgress({ current: i + 1, total: posts.length });
      await new Promise(r => setTimeout(r, 600));
    }
    setUnfavoritingDeleted(false);
    toast(`Unfavorited ${success} of ${posts.length} deleted posts from e621.`, "success");
  }, [deletedResults, toast]);

  return {
    e621CredInfo, setE621CredInfo,
    apiUsername, setApiUsername,
    apiKey, setApiKey,
    verifyingE621, e621AuthError, setE621AuthError,
    credWarned, setCredWarned,
    credScreenDismissed, setCredScreenDismissed,
    isEditingE621, setIsEditingE621,
    syncMaxNew, setSyncMaxNew,
    syncFullMode, setSyncFullMode,
    syncStatus, setSyncStatus,
    showUnavailable, setShowUnavailable,
    unavailableList, setUnavailableList,
    syncWasRunningRef,
    faCreds, setFaCreds,
    faStatus, setFaStatus,
    isEditingFA, setIsEditingFA,
    faCredsSet, setFaCredsSet,
    faUsername, setFaUsername,
    faTargetUsername, setFaTargetUsername,
    faLoggingIn,
    faLimit, setFaLimit,
    faFullMode, setFaFullMode,
    twitterUsername, setTwitterUsername,
    twitterCredsSet, setTwitterCredsSet,
    twitterLoggingIn,
    twitterStatus, setTwitterStatus,
    twitterLimit, setTwitterLimit,
    twitterFullMode, setTwitterFullMode,
    deletedCheckStatus, setDeletedCheckStatus,
    metaUpdateStatus, setMetaUpdateStatus,
    faUpgradeStatus, setFaUpgradeStatus,
    deletedResults, setDeletedResults,
    unfavoritingDeleted, setUnfavoritingDeleted,
    unfavoriteProgress, setUnfavoriteProgress,
    refreshE621CredInfo,
    saveE621Credentials,
    testE621Connection,
    startSync,
    cancelSync,
    loadUnavailable,
    clearUnavailable,
    refreshFaCreds,
    openFaLoginWindow,
    focusFaWindow,
    saveFaTargetUsername,
    startFaSync,
    cancelFaSync,
    refreshTwitterCreds,
    openTwitterLoginWindow,
    focusTwitterWindow,
    startTwitterSync,
    cancelTwitterSync,
    syncAll,
    startDeletedCheck,
    startMetadataUpdate,
    startFaUpgrade,
    cancelDeletedCheck,
    cancelMetadataUpdate,
    cancelFaUpgrade,
    unfavoriteDeletedPosts,
  };
}