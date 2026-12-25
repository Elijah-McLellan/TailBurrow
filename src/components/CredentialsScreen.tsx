/** Onboarding screen for validating and saving e621 username and API key. */
import { Loader2, AlertCircle } from "lucide-react";
import iconUrl from "../tauri.svg";

interface CredentialsScreenProps {
  apiUsername: string;
  apiKey: string;
  verifying: boolean;
  authError: string | null;
  setApiUsername: (v: string) => void;
  setApiKey: (v: string) => void;
  clearAuthError: () => void;
  saveE621Credentials: () => Promise<boolean>;
  openExternalUrl: (url: string) => void;
  onSkip: () => void;
}

export function CredentialsScreen({
  apiUsername,
  apiKey,
  verifying,
  authError,
  setApiUsername,
  setApiKey,
  clearAuthError,
  saveE621Credentials,
  openExternalUrl,
  onSkip,
}: CredentialsScreenProps) {
  const canSubmit = !verifying && !!apiUsername.trim() && !!apiKey.trim();

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!canSubmit) return;
    await saveE621Credentials();
  };

  return (
    <div className="fixed inset-0 z-[9998] flex items-center justify-center bg-[#0f0f17] text-white">
      <div className="max-w-xl w-full px-8">
        <form onSubmit={handleSubmit} className="bg-[#161621] rounded-2xl border border-[#1d1b2d] p-8">
          <div className="w-12 h-12 mx-auto mb-4 rounded-full overflow-hidden">
            <img src={iconUrl} alt="TailBurrow" className="w-full h-full object-cover" />
          </div>
          <h2 className="text-2xl font-bold mb-4 text-center">Connect to e621</h2>
          <p className="text-[#9e98aa] mb-6 text-center text-sm">
            TailBurrow verifies your e621 API credentials before saving so favorites sync, feeds, and comics work right away.
          </p>
          <div className="space-y-4 mb-5">
            <div>
              <label className="block text-sm font-medium mb-2 text-[#9e98aa]">Username</label>
              <input
                type="text"
                value={apiUsername}
                disabled={verifying}
                onChange={(e) => { setApiUsername(e.target.value); if (authError) clearAuthError(); }}
                placeholder="Your e621 username"
                className="w-full px-4 py-3 rounded-xl bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc] focus:outline-none text-white placeholder-[#4c4b5a] disabled:opacity-50"
              />
            </div>
            <div>
              <label className="block text-sm font-medium mb-2 text-[#9e98aa]">API Key</label>
              <input
                type="password"
                value={apiKey}
                disabled={verifying}
                onChange={(e) => { setApiKey(e.target.value); if (authError) clearAuthError(); }}
                placeholder="Your e621 API key"
                className="w-full px-4 py-3 rounded-xl bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc] focus:outline-none text-white placeholder-[#4c4b5a] disabled:opacity-50"
              />
            </div>
          </div>

          {authError && (
            <div className="mb-5 flex items-start gap-2.5 rounded-xl border border-red-800/60 bg-red-950/50 px-3.5 py-2.5 text-xs text-red-200">
              <AlertCircle className="w-4 h-4 text-red-400 flex-shrink-0 mt-0.5" />
              <span>{authError}</span>
            </div>
          )}

          <div className="bg-[#1c1b26] rounded-xl p-4 mb-6 border border-[#1d1b2d]">
            <p className="text-xs text-[#9e98aa] mb-2">
              <strong className="text-white">How to get your API key:</strong>
            </p>
            <ol className="text-xs text-[#9e98aa] space-y-1 list-decimal list-inside">
              <li>Log in to <button type="button" onClick={() => openExternalUrl("https://e621.net")} className="text-[#967abc] hover:underline">e621.net</button></li>
              <li>Click <strong>Settings</strong> → <strong>Developer</strong> → <strong>API Keys</strong></li>
              <li>Click <strong>Manage API Keys</strong> and generate/copy your key</li>
              <li>Paste it above and verify</li>
            </ol>
          </div>
          <div className="flex gap-3">
            <button
              type="button"
              onClick={onSkip}
              disabled={verifying}
              className="flex-1 px-4 py-3 rounded-xl bg-[#1d1b2d] hover:bg-[#4c4b5a] text-[#9e98aa] transition-colors text-sm disabled:opacity-40"
            >
              Skip for Now
            </button>
            <button
              type="submit"
              disabled={!canSubmit}
              className="flex-1 px-4 py-3 rounded-xl bg-[#967abc] hover:bg-[#967abc]/80 text-white font-semibold transition-colors disabled:opacity-40 disabled:cursor-not-allowed flex items-center justify-center gap-2"
            >
              {verifying ? <><Loader2 className="w-4 h-4 animate-spin" />Verifying...</> : "Verify & Continue"}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}
