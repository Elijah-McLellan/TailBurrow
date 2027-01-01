/** Settings → Accounts tab: e621 API credentials, FurAffinity browser/cookie login, and experimental Twitter credentials. */
import { Pencil, Trash2, Loader2, ExternalLink } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import type { E621CredInfo, FACreds } from "../../types";
import { HelpTooltip } from "../HelpTooltip";

export interface AccountsSettingsTabProps {
  devToolsEnabled: boolean;
  e621CredInfo: E621CredInfo;
  apiUsername: string;
  setApiUsername: (v: string) => void;
  apiKey: string;
  setApiKey: (v: string) => void;
  verifyingE621: boolean;
  e621AuthError: string | null;
  setE621AuthError: (v: string | null) => void;
  isEditingE621: boolean;
  setIsEditingE621: (v: boolean) => void;
  faCreds: FACreds;
  setFaCreds: (v: FACreds | ((prev: FACreds) => FACreds)) => void;
  faCredsSet: boolean;
  setFaCredsSet: (v: boolean) => void;
  faUsername: string | null;
  faTargetUsername: string;
  setFaTargetUsername: (v: string) => void;
  faLoggingIn: boolean;
  isEditingFA: boolean;
  setIsEditingFA: (v: boolean) => void;
  openFaLoginWindow: () => Promise<void>;
  saveFaTargetUsername: (username: string) => Promise<void>;
  twitterUsername: string | null;
  twitterCredsSet: boolean;
  setTwitterCredsSet: (v: boolean) => void;
  twitterLoggingIn: boolean;
  openTwitterLoginWindow: () => Promise<void>;
  saveE621Credentials: () => Promise<boolean>;
  testE621Connection: () => Promise<void>;
  refreshE621CredInfo: () => Promise<void>;
  refreshFaCreds: () => Promise<void>;
  refreshTwitterCreds: () => Promise<void>;
  setConfirmModal: (v: unknown) => void;
  toast: (msg: string, type: "info" | "error" | "success") => void;
}

export function AccountsSettingsTab({
  e621CredInfo, apiUsername, setApiUsername, apiKey, setApiKey,
  verifyingE621, e621AuthError, setE621AuthError,
  isEditingE621, setIsEditingE621,
  faCreds, setFaCreds, faCredsSet, setFaCredsSet, faUsername,
  faTargetUsername, setFaTargetUsername, faLoggingIn,
  isEditingFA, setIsEditingFA, openFaLoginWindow, saveFaTargetUsername,
  twitterUsername, twitterCredsSet, setTwitterCredsSet, twitterLoggingIn, openTwitterLoginWindow,
  saveE621Credentials, testE621Connection, refreshE621CredInfo, refreshFaCreds, refreshTwitterCreds,
  setConfirmModal, toast,
}: AccountsSettingsTabProps) {
  return (
    <>
      {/* e621 */}
      <div>
        <div className="flex items-center mb-3">
          <h3 className="text-sm font-semibold uppercase tracking-wider text-[#9e98aa]">e621</h3>
          <HelpTooltip text={<div>1. Go to e621.net<br />2. Click <b>Settings</b> (top right)<br />3. Go to <b>Developer &gt; API Keys</b><br />4. Click <b>Manage API Keys</b><br />5. Generate/Copy your API Key</div>} />
        </div>
        {e621CredInfo.has_api_key && !isEditingE621 ? (
          <div className="mb-3 space-y-2">
            <div className="flex items-center justify-between p-3 rounded-xl bg-[#0f0f17] border border-green-900/50">
              <div className="flex items-center gap-2"><div className="w-2 h-2 rounded-full bg-green-500" /><span className="text-sm text-gray-300">Credentials saved ({e621CredInfo.username})</span></div>
              <div className="flex gap-2">
                <button onClick={testE621Connection} disabled={verifyingE621} className="px-2.5 py-1 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded text-xs text-[#9e98aa] hover:text-white disabled:opacity-40 flex items-center gap-1" title="Test connection">
                  {verifyingE621 && <Loader2 className="w-3 h-3 animate-spin" />}
                  Test
                </button>
                <button onClick={() => { setE621AuthError(null); setIsEditingE621(true); }} className="p-1.5 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded text-[#9e98aa] hover:text-white" title="Edit"><Pencil className="w-3.5 h-3.5" /></button>
                <button onClick={() => setConfirmModal({ title: "Clear Credentials", message: "Clear e621 credentials?", okLabel: "Clear", onConfirm: async () => { await invoke("e621_clear_credentials"); setApiUsername(""); setApiKey(""); setE621AuthError(null); await refreshE621CredInfo(); } })} className="p-1.5 bg-red-900/50 hover:bg-red-600 rounded text-red-200 hover:text-white" title="Clear"><Trash2 className="w-3.5 h-3.5" /></button>
              </div>
            </div>
            {e621AuthError && <div className="text-xs text-red-300 px-1">{e621AuthError}</div>}
          </div>
        ) : (
          <div className="mb-3 animate-in fade-in slide-in-from-top-2 duration-200">
            <div className="flex gap-2 mb-2">
              <input type="text" placeholder="Username" value={apiUsername} disabled={verifyingE621} onChange={(e) => { setApiUsername(e.target.value); if (e621AuthError) setE621AuthError(null); }} className="flex-1 px-3 py-2 rounded-xl text-sm focus:outline-none bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc] disabled:opacity-50" />
              <input type="password" placeholder="API Key" value={apiKey} disabled={verifyingE621} onChange={(e) => { setApiKey(e.target.value); if (e621AuthError) setE621AuthError(null); }} className="flex-1 px-3 py-2 rounded-xl text-sm focus:outline-none bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc] disabled:opacity-50" />
            </div>
            {e621AuthError && <div className="text-xs text-red-300 mb-2">{e621AuthError}</div>}
            <div className="flex gap-2">
              <button onClick={async () => { const ok = await saveE621Credentials(); if (ok) setIsEditingE621(false); }} disabled={verifyingE621 || !apiUsername.trim() || !apiKey.trim()} className="px-4 py-2 rounded-xl text-sm bg-[#967abc] hover:bg-[#967abc]/80 disabled:opacity-40 flex items-center gap-1.5">
                {verifyingE621 && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
                {verifyingE621 ? "Verifying..." : "Verify & Save"}
              </button>
              {e621CredInfo.has_api_key && <button onClick={() => { setE621AuthError(null); setIsEditingE621(false); }} disabled={verifyingE621} className="px-4 py-2 rounded-xl text-sm bg-[#1d1b2d] hover:bg-[#4c4b5a] disabled:opacity-40">Cancel</button>}
            </div>
          </div>
        )}
      </div>

      {/* FurAffinity */}
      <div className="border-t border-[#1d1b2d] pt-5">
        <div className="flex items-center mb-3">
          <h3 className="text-sm font-semibold uppercase tracking-wider text-[#9e98aa]">FurAffinity</h3>
          <HelpTooltip text={<div>Click <b>Sign in with Browser</b> to log into FurAffinity directly inside TailBurrow (recommended), or paste your <b>a</b> and <b>b</b> session cookies from browser DevTools.</div>} />
        </div>

        {faCredsSet && !isEditingFA ? (
          <div className="mb-3 space-y-2.5">
            <div className="flex items-center justify-between p-3 rounded-xl bg-[#0f0f17] border border-green-900/50">
              <div className="flex items-center gap-2">
                <div className="w-2 h-2 rounded-full bg-green-500" />
                <span className="text-sm text-gray-300">
                  {faUsername ? `Signed in as ${faUsername}` : "Session cookies saved"}
                </span>
              </div>
              <div className="flex gap-2">
                <button
                  onClick={openFaLoginWindow}
                  disabled={faLoggingIn}
                  className="px-2.5 py-1 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded text-xs text-[#9e98aa] hover:text-white disabled:opacity-40 flex items-center gap-1"
                  title="Open FurAffinity browser window to sign in or refresh session"
                >
                  {faLoggingIn ? <Loader2 className="w-3 h-3 animate-spin" /> : <ExternalLink className="w-3 h-3" />}
                  {faLoggingIn ? "Waiting..." : "Browser Login"}
                </button>
                <button onClick={() => setIsEditingFA(true)} className="p-1.5 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded text-[#9e98aa] hover:text-white" title="Edit cookies"><Pencil className="w-3.5 h-3.5" /></button>
                <button
                  onClick={() => setConfirmModal({
                    title: "Disconnect FurAffinity",
                    message: "Clear saved FurAffinity cookies and browser session?",
                    okLabel: "Sign Out",
                    onConfirm: async () => {
                      try {
                        await invoke("fa_clear_credentials");
                        setFaCredsSet(false);
                        setFaCreds({ a: "", b: "" });
                        setIsEditingFA(false);
                        await refreshFaCreds();
                        toast("FurAffinity session cleared.", "info");
                      } catch (e) {
                        toast("Failed to clear FA session: " + String(e), "error");
                      }
                    },
                  })}
                  className="p-1.5 bg-red-900/50 hover:bg-red-600 rounded text-red-200 hover:text-white"
                  title="Sign out"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>
          </div>
        ) : (
          <div className="mb-3 space-y-3 animate-in fade-in slide-in-from-top-2 duration-200">
            <div className="flex items-center gap-2">
              <button
                onClick={openFaLoginWindow}
                disabled={faLoggingIn}
                className="px-4 py-2 rounded-xl text-sm bg-[#967abc] hover:bg-[#967abc]/80 disabled:opacity-40 flex items-center gap-2 font-medium"
              >
                {faLoggingIn ? <Loader2 className="w-4 h-4 animate-spin" /> : <ExternalLink className="w-4 h-4" />}
                {faLoggingIn ? "Waiting for sign-in..." : "Sign in with Browser"}
              </button>
              <span className="text-xs text-[#6f6a80]">Opens a FurAffinity login window</span>
            </div>

            <div className="pt-1">
              <div className="text-xs text-[#9e98aa] mb-1.5">Or enter session cookies manually (paste <code className="text-[#c7b3e6]">a=…; b=…</code> into Cookie A, or fill both):</div>
              <div className="flex gap-2 mb-2">
                <input
                  type="text"
                  placeholder="Cookie A (or a=...; b=...)"
                  value={faCreds.a}
                  onChange={(e) => setFaCreds((prev) => ({ ...prev, a: e.target.value }))}
                  className="flex-1 px-3 py-2 rounded-xl text-sm bg-[#1c1b26] border border-[#1d1b2d] focus:outline-none focus:border-[#967abc]"
                />
                <input
                  type="text"
                  placeholder="Cookie B (optional if pasted in A)"
                  value={faCreds.b}
                  onChange={(e) => setFaCreds((prev) => ({ ...prev, b: e.target.value }))}
                  className="flex-1 px-3 py-2 rounded-xl text-sm bg-[#1c1b26] border border-[#1d1b2d] focus:outline-none focus:border-[#967abc]"
                />
              </div>
              <div className="flex gap-2">
                <button
                  onClick={async () => {
                    if (!faCreds.a.trim()) { toast("Enter your FurAffinity cookies first.", "error"); return; }
                    try {
                      await invoke("fa_set_credentials", {
                        a: faCreds.a,
                        b: faCreds.b,
                        targetUsername: faTargetUsername.trim() || null,
                      });
                      setFaCredsSet(true);
                      await refreshFaCreds();
                      setIsEditingFA(false);
                      setFaCreds({ a: "", b: "" });
                      toast("FurAffinity cookies saved.", "success");
                    } catch (e) {
                      toast(e instanceof Error ? e.message : String(e), "error");
                    }
                  }}
                  className="px-4 py-2 rounded-xl text-sm bg-[#1d1b2d] hover:bg-[#4c4b5a] text-white"
                >
                  Save Cookies
                </button>
                {faCredsSet && (
                  <button onClick={() => setIsEditingFA(false)} className="px-4 py-2 rounded-xl text-sm bg-[#1d1b2d] hover:bg-[#4c4b5a]">
                    Cancel
                  </button>
                )}
              </div>
            </div>
          </div>
        )}

        {/* Optional target username override */}
        <div className="flex items-center gap-2 mt-2">
          <input
            type="text"
            placeholder="Target favorites username (blank = your own account)"
            value={faTargetUsername}
            onChange={(e) => setFaTargetUsername(e.target.value)}
            className="flex-1 px-3 py-1.5 rounded-xl text-xs bg-[#1c1b26] border border-[#1d1b2d] focus:outline-none focus:border-[#967abc] text-white placeholder-[#4c4b5a]"
          />
          <button
            type="button"
            onClick={() => saveFaTargetUsername(faTargetUsername)}
            className="px-3 py-1.5 rounded-xl text-xs bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#9e98aa] hover:text-white"
          >
            Save Target
          </button>
        </div>
      </div>

      {/* Twitter / X (Native WebView Session) */}
      <div className="border-t border-[#1d1b2d] pt-5 mt-5">
        <div className="flex items-center mb-3">
          <h3 className="text-sm font-semibold uppercase tracking-wider text-[#9e98aa]">Twitter / X</h3>
          <HelpTooltip text={<div>Click <b>Sign in with Browser</b> to log into x.com directly inside TailBurrow. Supports 2FA without storing your password, and imports original-quality images and MP4 videos from your Bookmarks.</div>} />
        </div>
        {twitterCredsSet ? (
          <div className="flex items-center justify-between p-3 rounded-xl mb-3 bg-[#0f0f17] border border-green-900/50">
            <div className="flex items-center gap-2">
              <div className="w-2 h-2 rounded-full bg-green-500" />
              <span className="text-sm text-gray-300">
                {twitterUsername ? `Signed in as @${twitterUsername}` : "Browser session saved"}
              </span>
            </div>
            <div className="flex gap-2">
              <button
                onClick={openTwitterLoginWindow}
                disabled={twitterLoggingIn}
                className="px-2.5 py-1 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded text-xs text-[#9e98aa] hover:text-white disabled:opacity-40 flex items-center gap-1"
                title="Open Twitter / X browser window to refresh login"
              >
                {twitterLoggingIn ? <Loader2 className="w-3 h-3 animate-spin" /> : <ExternalLink className="w-3 h-3" />}
                {twitterLoggingIn ? "Waiting..." : "Browser Login"}
              </button>
              <button
                onClick={() => setConfirmModal({
                  title: "Disconnect Twitter / X",
                  message: "Clear saved Twitter / X browser session?",
                  okLabel: "Sign Out",
                  onConfirm: async () => {
                    try {
                      await invoke("twitter_clear_credentials");
                      setTwitterCredsSet(false);
                      await refreshTwitterCreds();
                      toast("Twitter / X session cleared.", "info");
                    } catch (e) {
                      toast("Failed to clear Twitter session: " + String(e), "error");
                    }
                  },
                })}
                className="p-1.5 bg-red-900/50 hover:bg-red-600 rounded text-red-200 hover:text-white"
                title="Sign out"
              >
                <Trash2 className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>
        ) : (
          <div className="flex items-center gap-2 mb-3">
            <button
              onClick={openTwitterLoginWindow}
              disabled={twitterLoggingIn}
              className="px-4 py-2 rounded-xl text-sm bg-[#967abc] hover:bg-[#967abc]/80 disabled:opacity-40 flex items-center gap-2 font-medium"
            >
              {twitterLoggingIn ? <Loader2 className="w-4 h-4 animate-spin" /> : <ExternalLink className="w-4 h-4" />}
              {twitterLoggingIn ? "Waiting for sign-in..." : "Sign in with Browser"}
            </button>
            <span className="text-xs text-[#6f6a80]">Opens an x.com login window (supports 2FA)</span>
          </div>
        )}
      </div>
    </>
  );
}
