/** Categorized color-coded tag chip group for artist, character, species, and general tags. */
import { Loader2, UserCheck, UserPlus } from "lucide-react";
import { tagCategoryStyles } from "../constants";
import { normalizeArtistTag } from "../hooks/useFollowedArtists";

export interface TagSectionProps {
  title: string;
  tags: string[];
  color: string;
  onTagClick: (t: string) => void;
  /** Optional artist-only following controls */
  isFollowed?: (tag: string) => boolean;
  busyTags?: Record<string, boolean>;
  onToggleFollow?: (tag: string) => void;
  denyList?: string[];
}

export const TagSection = ({
  title,
  tags,
  color,
  onTagClick,
  isFollowed,
  busyTags,
  onToggleFollow,
  denyList,
}: TagSectionProps) => {
  if (!tags || tags.length === 0) return null;
  const styles = tagCategoryStyles[color] || { bg: 'bg-gray-500/20 hover:bg-gray-500/30', heading: color };
  return (
    <div className="mb-3">
      <div className={`text-[10px] uppercase font-bold tracking-wider mb-1.5 ${styles.heading}`}>{title}</div>
      <div className="flex flex-wrap gap-1.5">
        {[...tags].sort().map(tag => {
          const norm = normalizeArtistTag(tag);
          const canFollow = !!onToggleFollow && !(denyList || []).includes(norm) && norm !== "third-party_edit" && norm !== "anonymous_artist";
          if (!canFollow) {
            return (
              <button key={tag} onClick={() => onTagClick(tag)} className={`px-2.5 py-1 rounded-full text-xs text-white transition-colors ${styles.bg}`}>
                {tag}
              </button>
            );
          }
          const followed = isFollowed?.(tag) ?? false;
          const busy = !!busyTags?.[norm];
          return (
            <div
              key={tag}
              className={`inline-flex items-center rounded-full overflow-hidden text-xs transition-colors ${
                followed
                  ? "bg-emerald-500/20 ring-1 ring-emerald-400/50 text-emerald-100"
                  : `${styles.bg} text-white`
              }`}
            >
              <button
                type="button"
                onClick={() => onTagClick(tag)}
                className="pl-2.5 pr-1.5 py-1 hover:bg-white/10 transition-colors"
                title={`Search "${tag}"`}
              >
                {tag}
              </button>
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  onToggleFollow(tag);
                }}
                disabled={busy}
                title={followed ? `Following ${tag} on e621 — click to unfollow` : `Follow ${tag} on e621`}
                className={`pl-1.5 pr-2 py-1 border-l transition-colors flex items-center disabled:opacity-50 ${
                  followed
                    ? "border-emerald-400/30 text-emerald-300 hover:bg-red-500/30 hover:text-red-200"
                    : "border-white/15 text-white/75 hover:bg-white/15 hover:text-white"
                }`}
              >
                {busy ? (
                  <Loader2 className="w-3 h-3 animate-spin" />
                ) : followed ? (
                  <UserCheck className="w-3 h-3" />
                ) : (
                  <UserPlus className="w-3 h-3" />
                )}
              </button>
            </div>
          );
        })}
      </div>
    </div>
  );
};
