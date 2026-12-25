/** Settings → Accounts tab: e621 API credentials and optional FurAffinity/Twitter credentials. */
import { Pencil, Trash2, Loader2 } from "lucide-react";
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
  isEditingFA: boolean;
  setIsEditingFA: (v: boolean) => void;
  twitterUsername: string;
  setTwitterUsername: (v: string) => void;
  twitterPassword: string;
  setTwitterPassword: (v: string) => void;
  twitterCredsSet: boolean;
  setTwitterCredsSet: (v: boolean) => void;
  isEditingTwitter: boolean;
  setIsEditingTwitter: (v: boolean) => void;
  saveE621Credentials: () => Promise<boolean>;
  testE621Connection: () => Promise<void>;
  refreshE621CredInfo: () => Promise<void>;
  refreshFaCreds: () => Promise<void>;
  refreshTwitterCreds: () => Promise<void>;
  setConfirmModal: (v: unknown) => void;
  toast: (msg: string, type: "info" | "error" | "success") => void;
}

export function AccountsSettingsTab({
  devToolsEnabled,
  e621CredInfo, apiUsername, setApiUsername, apiKey, setApiKey,
  verifyingE621, e621AuthError, setE621AuthError,
  isEditingE621, setIsEditingE621,
  faCreds, setFaCreds, faCredsSet, setFaCredsSet, isEditingFA, setIsEditingFA,
  twitterUsername, setTwitterUsername, twitterPassword, setTwitterPassword,
  twitterCredsSet, setTwitterCredsSet, isEditingTwitter, setIsEditingTwitter,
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

      {devToolsEnabled && (
      <div className="border-t border-[#1d1b2d] pt-5">
        <div className="flex items-center mb-3">
          <h3 className="text-sm font-semibold uppercase tracking-wider text-[#9e98aa]">FurAffinity</h3>
          <HelpTooltip text={<div>1. Login to FurAffinity in browser<br />2. Press <b>F12</b> (Dev Tools) &gt; <b>Application</b> tab<br />3. Under <b>Cookies</b>, find <b>furaffinity.net</b><br />4. Copy values for <b>a</b> and <b>b</b></div>} />
        </div>
        {faCredsSet && !isEditingFA ? (
          <div className="flex items-center justify-between p-3 rounded-xl mb-3 bg-[#0f0f17] border border-green-900/50">
            <div className="flex items-center gap-2"><div className="w-2 h-2 rounded-full bg-green-500" /><span className="text-sm text-gray-300">Cookies saved</span></div>
            <div className="flex gap-2">
              <button onClick={() => setIsEditingFA(true)} className="p-1.5 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded text-[#9e98aa] hover:text-white" title="Edit"><Pencil className="w-3.5 h-3.5" /></button>
              <button onClick={() => setConfirmModal({ title: "Clear Cookies", message: "Clear FurAffinity cookies?", okLabel: "Clear", onConfirm: async () => { try { await invoke("fa_clear_credentials"); setFaCredsSet(false); setFaCreds({ a: '', b: '' }); setIsEditingFA(true); await refreshFaCreds(); } catch (e) { toast("Failed to clear FA cookies: " + String(e), "error"); } } })} className="p-1.5 bg-red-900/50 hover:bg-red-600 rounded text-red-200 hover:text-white" title="Clear"><Trash2 className="w-3.5 h-3.5" /></button>
            </div>
          </div>
        ) : (
          <div className="mb-3 animate-in fade-in slide-in-from-top-2 duration-200">
            <div className="flex gap-2 mb-2">
              <input type="text" placeholder="Cookie A" value={faCreds.a} onChange={e => setFaCreds(prev => ({ ...prev, a: e.target.value }))} className="flex-1 px-3 py-2 rounded-xl text-sm bg-[#1c1b26] border border-[#1d1b2d]" />
              <input type="text" placeholder="Cookie B" value={faCreds.b} onChange={e => setFaCreds(prev => ({ ...prev, b: e.target.value }))} className="flex-1 px-3 py-2 rounded-xl text-sm bg-[#1c1b26] border border-[#1d1b2d]" />
            </div>
            <div className="flex gap-2">
              <button onClick={async () => { if (!faCreds.a || !faCreds.b) { toast("Enter both cookies.", "error"); return; } await invoke("fa_set_credentials", { a: faCreds.a, b: faCreds.b }); setFaCredsSet(true); await refreshFaCreds(); setIsEditingFA(false); setFaCreds({ a: '', b: '' }); }} className="px-4 py-2 rounded-xl text-sm bg-[#967abc] hover:bg-[#967abc]/80">Save</button>
              {faCredsSet && <button onClick={() => setIsEditingFA(false)} className="px-4 py-2 rounded-xl text-sm bg-[#1d1b2d] hover:bg-[#4c4b5a]">Cancel</button>}
            </div>
          </div>
        )}
      </div>
      )}

      {/* Twitter */}
      {devToolsEnabled && (
      <div className="border-t border-[#1d1b2d] pt-5 mt-5">
        <div className="flex items-center mb-3">
          <h3 className="text-sm font-semibold uppercase tracking-wider text-[#9e98aa]">Twitter / X</h3>
          <HelpTooltip text={<div>Import your bookmarked tweets.</div>} />
        </div>
        {twitterCredsSet && !isEditingTwitter ? (
          <div className="flex items-center justify-between p-3 rounded-xl mb-3 bg-[#0f0f17] border border-green-900/50">
            <div className="flex items-center gap-2"><div className="w-2 h-2 rounded-full bg-green-500" /><span className="text-sm text-gray-300">Credentials saved</span></div>
            <div className="flex gap-2">
              <button onClick={() => setIsEditingTwitter(true)} className="p-1.5 bg-[#1d1b2d] hover:bg-[#4c4b5a] rounded text-[#9e98aa] hover:text-white" title="Edit"><Pencil className="w-3.5 h-3.5" /></button>
              <button onClick={() => setConfirmModal({ title: "Clear Credentials", message: "Clear Twitter credentials?", okLabel: "Clear", onConfirm: async () => { await invoke("twitter_clear_credentials"); setTwitterUsername(""); setTwitterPassword(""); setTwitterCredsSet(false); } })} className="p-1.5 bg-red-900/50 hover:bg-red-600 rounded text-red-200 hover:text-white" title="Clear"><Trash2 className="w-3.5 h-3.5" /></button>
            </div>
          </div>
        ) : (
          <div className="mb-3 animate-in fade-in slide-in-from-top-2 duration-200">
            <div className="flex gap-2 mb-2">
              <input type="text" placeholder="Username or Email" value={twitterUsername} onChange={(e) => setTwitterUsername(e.target.value)} className="flex-1 px-3 py-2 rounded-xl text-sm bg-[#1c1b26] border border-[#1d1b2d]" />
              <input type="password" placeholder="Password" value={twitterPassword} onChange={(e) => setTwitterPassword(e.target.value)} className="flex-1 px-3 py-2 rounded-xl text-sm bg-[#1c1b26] border border-[#1d1b2d]" />
            </div>
            <div className="flex gap-2">
              <button onClick={async () => { if (!twitterUsername || !twitterPassword) { toast("Enter both username and password.", "error"); return; } await invoke("twitter_set_credentials", { username: twitterUsername, password: twitterPassword }); setTwitterCredsSet(true); await refreshTwitterCreds(); setIsEditingTwitter(false); setTwitterUsername(''); setTwitterPassword(''); }} className="px-4 py-2 rounded-xl text-sm bg-[#967abc] hover:bg-[#967abc]/80">Save</button>
              {twitterCredsSet && <button onClick={() => setIsEditingTwitter(false)} className="px-4 py-2 rounded-xl text-sm bg-[#1d1b2d] hover:bg-[#4c4b5a]">Cancel</button>}
            </div>
          </div>
        )}
      </div>
      )}
    </>
  );
}
