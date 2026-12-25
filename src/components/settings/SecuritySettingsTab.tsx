/** Settings → Security tab: App Lock PIN and Safe Mode PIN configuration. */
import { invoke } from "@tauri-apps/api/core";

export interface SecuritySettingsTabProps {
  hasLock: boolean;
  lockNewPin: string;
  setLockNewPin: (v: string) => void;
  lockConfirmPin: string;
  setLockConfirmPin: (v: string) => void;
  lockRemovePin: string;
  setLockRemovePin: (v: string) => void;
  safePinInput: string;
  setSafePinInput: (v: string) => void;
  handleSetLock: () => Promise<void>;
  handleRemoveLock: () => Promise<void>;
  toast: (msg: string, type: "info" | "error" | "success") => void;
}

export function SecuritySettingsTab({
  hasLock, lockNewPin, setLockNewPin, lockConfirmPin, setLockConfirmPin,
  lockRemovePin, setLockRemovePin, safePinInput, setSafePinInput,
  handleSetLock, handleRemoveLock, toast,
}: SecuritySettingsTabProps) {
  return (
<>
      <div>
        <h3 className="text-sm font-semibold uppercase tracking-wider text-[#9e98aa] mb-1">App Lock</h3>
        <p className="text-xs text-[#4c4b5a] mb-3">Require a PIN to open the app. Auto-locks when window loses focus.</p>
        {hasLock ? (
          <div>
            <div className="flex items-center gap-2 p-3 rounded-xl mb-3 bg-[#0f0f17] border border-green-900/50"><div className="w-2 h-2 rounded-full bg-green-500" /><span className="text-sm text-gray-300">Lock is enabled</span></div>
            <div className="flex gap-2">
              <input type="password" placeholder="Current PIN" value={lockRemovePin} onChange={(e) => setLockRemovePin(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter') handleRemoveLock(); }} className="flex-1 px-3 py-2 rounded-xl text-sm focus:outline-none bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc]" />
              <button type="button" onClick={handleRemoveLock} className="px-4 py-2 rounded-xl text-sm bg-red-600 hover:bg-red-700">Remove Lock</button>
            </div>
          </div>
        ) : (
          <div className="flex gap-2">
            <input type="password" placeholder="New PIN (min 4)" value={lockNewPin} onChange={(e) => setLockNewPin(e.target.value)} className="flex-1 px-3 py-2 rounded-xl text-sm focus:outline-none bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc]" />
            <input type="password" placeholder="Confirm PIN" value={lockConfirmPin} onChange={(e) => setLockConfirmPin(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter') handleSetLock(); }} className="flex-1 px-3 py-2 rounded-xl text-sm focus:outline-none bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc]" />
            <button onClick={handleSetLock} className="px-4 py-2 rounded-xl text-sm bg-[#967abc] hover:bg-[#967abc]/80">Set Lock</button>
          </div>
        )}
      </div>
      {hasLock && (
        <div className="border-t border-[#1d1b2d] pt-5">
          <h3 className="text-sm font-semibold uppercase tracking-wider text-[#9e98aa] mb-1">Safe Mode PIN</h3>
          <p className="text-xs text-[#4c4b5a] mb-3">A separate PIN that opens the app showing only safe-rated content. No visible indicator.</p>
          <div className="flex gap-2">
            <input type="password" placeholder="Safe PIN (min 4)" value={safePinInput} onChange={(e) => setSafePinInput(e.target.value)} className="flex-1 px-3 py-2 rounded-xl text-sm focus:outline-none bg-[#1c1b26] border border-[#1d1b2d] focus:border-[#967abc]" />
            <button onClick={async () => { if (safePinInput.length < 4) { toast("PIN must be at least 4 characters.", "error"); return; } try { await invoke("set_safe_pin", { pin: safePinInput }); setSafePinInput(''); toast("Safe mode PIN set.", "success"); } catch (e) { toast(String(e), "error"); } }} className="px-4 py-2 rounded-xl text-sm bg-[#967abc] hover:bg-[#967abc]/80">Set</button>
            <button onClick={async () => { if (!safePinInput) { toast("Enter current safe PIN to remove.", "error"); return; } try { await invoke("clear_safe_pin", { pin: safePinInput }); setSafePinInput(''); toast("Safe mode PIN removed.", "success"); } catch (e) { toast(String(e), "error"); } }} className="px-4 py-2 rounded-xl text-sm bg-red-600 hover:bg-red-700">Remove</button>
          </div>
        </div>
      )}
    </>
  );
}
