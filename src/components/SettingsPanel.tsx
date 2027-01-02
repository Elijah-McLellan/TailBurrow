/** Settings modal shell and sidebar router dispatching to focused tab components in `./settings/`. */
import { Settings, Database, Shield, RefreshCw, BarChart3, X } from "lucide-react";
import { APP_VERSION } from "../constants";
import { StatsTab } from "./StatsTab";
import { GeneralSettingsTab, type GeneralSettingsTabProps } from "./settings/GeneralSettingsTab";
import { AccountsSettingsTab, type AccountsSettingsTabProps } from "./settings/AccountsSettingsTab";
import { SecuritySettingsTab, type SecuritySettingsTabProps } from "./settings/SecuritySettingsTab";
import { MaintenanceSettingsTab, type MaintenanceSettingsTabProps } from "./settings/MaintenanceSettingsTab";

export type SettingsPanelProps = GeneralSettingsTabProps &
  AccountsSettingsTabProps &
  SecuritySettingsTabProps &
  MaintenanceSettingsTabProps & {
    showSettings: boolean;
    settingsTab: "general" | "credentials" | "security" | "maintenance" | "stats";
    setSettingsTab: (v: "general" | "credentials" | "security" | "maintenance" | "stats") => void;
    safeMode: boolean;
    onStatsSearchTag: (tag: string) => void;
    isFollowedArtist?: (artist: string) => boolean;
  };

export function SettingsPanel(props: SettingsPanelProps) {
  const { showSettings, settingsTab, setSettingsTab, setShowSettings, safeMode, onStatsSearchTag } = props;
  if (!showSettings) return null;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
      <div className="absolute inset-0 bg-black/60" onClick={() => setShowSettings(false)} />
      <div className="relative z-10 w-full max-w-3xl h-[85vh] rounded-xl flex overflow-hidden bg-[#161621] border border-[#1d1b2d]">
        {/* Sidebar */}
        <div className="w-44 flex-shrink-0 border-r border-[#1d1b2d] p-3 flex flex-col bg-[#131320]">
          <div className="flex-1 space-y-1">
            {([
              { id: "general" as const, label: "General", icon: Settings },
              { id: "credentials" as const, label: "Accounts", icon: Database },
              { id: "security" as const, label: "Security", icon: Shield },
              { id: "maintenance" as const, label: "Maintenance", icon: RefreshCw },
              { id: "stats" as const, label: "Stats", icon: BarChart3 },
            ]).map((tab) => (
              <button
                key={tab.id}
                onClick={() => setSettingsTab(tab.id)}
                className={`w-full text-left px-3 py-2 rounded-lg text-sm flex items-center gap-2.5 transition-colors ${
                  settingsTab === tab.id
                    ? "bg-[#967abc]/20 text-[#967abc] font-medium"
                    : "text-[#9e98aa] hover:text-white hover:bg-[#1d1b2d]"
                }`}
              >
                <tab.icon className="w-4 h-4 flex-shrink-0" />
                {tab.label}
              </button>
            ))}
          </div>
          <div className="text-[10px] text-[#4c4b5a] pt-3 border-t border-[#1d1b2d]">
            TailBurrow v{APP_VERSION}
          </div>
        </div>

        {/* Content */}
        <div className="flex-1 flex flex-col min-w-0">
          <div className="flex items-center justify-between px-5 py-4 border-b border-[#1d1b2d] flex-shrink-0">
            <h2 className="text-lg font-semibold capitalize">
              {settingsTab === "credentials" ? "Accounts" : settingsTab}
            </h2>
            <button onClick={() => setShowSettings(false)} className="text-[#9e98aa] hover:text-white">
              <X className="w-5 h-5" />
            </button>
          </div>

          <div className="flex-1 overflow-y-auto p-5 space-y-5">
            {settingsTab === "general" && <GeneralSettingsTab {...props} />}
            {settingsTab === "credentials" && <AccountsSettingsTab {...props} />}
            {settingsTab === "security" && <SecuritySettingsTab {...props} />}
            {settingsTab === "maintenance" && (
              <MaintenanceSettingsTab
                {...props}
                onOpenAccounts={() => setSettingsTab("credentials")}
              />
            )}
            {settingsTab === "stats" && (
              <StatsTab
                safeMode={safeMode}
                libraryRoot={props.libraryRoot}
                isFollowedArtist={props.isFollowedArtist}
                onSearchTag={(tag) => {
                  setShowSettings(false);
                  onStatsSearchTag(tag);
                }}
              />
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
