/** Parent/child post relations preview strip in the library detail pane with one-click download. */
import { useEffect, useState, useCallback } from "react";
import { invoke, convertFileSrc } from "@tauri-apps/api/core";
import { VIDEO_EXTENSIONS } from "../constants";
import { Database, Download, ExternalLink, GitBranch, Loader2 } from "lucide-react";
import type { PostRelationsDto, RelatedPostDto } from "../types";

interface RelatedPostsStripProps {
  itemId: number;
  source: string;
  safeMode: boolean;
  onJumpToLocalItem: (itemId: number, sourceId: string) => void;
  onOpenExternalUrl: (url: string) => void;
  onToast?: (msg: string, type?: "info" | "error" | "success") => void;
}

export function RelatedPostsStrip({
  itemId,
  source,
  safeMode,
  onJumpToLocalItem,
  onOpenExternalUrl,
  onToast,
}: RelatedPostsStripProps) {
  const [relations, setRelations] = useState<PostRelationsDto | null>(null);
  const [loading, setLoading] = useState(false);
  const [downloadingId, setDownloadingId] = useState<string | null>(null);

  const loadRelations = useCallback(async () => {
    if (source !== "e621") {
      setRelations(null);
      return;
    }
    setLoading(true);
    try {
      const data = await invoke<PostRelationsDto>("get_post_relations", {
        itemId,
        safeMode,
        fetchRemote: true,
      });
      setRelations(data);
    } catch {
      setRelations(null);
    } finally {
      setLoading(false);
    }
  }, [itemId, source, safeMode]);

  useEffect(() => {
    let active = true;
    if (source !== "e621") {
      setRelations(null);
      return;
    }
    setLoading(true);
    invoke<PostRelationsDto>("get_post_relations", {
      itemId,
      safeMode,
      fetchRemote: true,
    })
      .then((data) => {
        if (active) setRelations(data);
      })
      .catch(() => {
        if (active) setRelations(null);
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [itemId, source, safeMode]);

  const handleDownloadRemote = async (post: RelatedPostDto, e: React.MouseEvent) => {
    e.stopPropagation();
    const numericId = Number.parseInt(post.source_id, 10);
    if (!Number.isFinite(numericId) || numericId <= 0) return;
    setDownloadingId(post.source_id);
    try {
      const res = await invoke<{ ok: boolean; message: string }>("download_e621_post_by_id", {
        postId: numericId,
      });
      onToast?.(res.message || `Downloaded #${post.source_id}`, "success");
      await loadRelations();
    } catch (err) {
      onToast?.("Failed to download related post: " + String(err), "error");
    } finally {
      setDownloadingId(null);
    }
  };

  if (source !== "e621") return null;
  if (loading && !relations) {
    return (
      <div className="mt-3 pt-3 border-t border-[#1d1b2d] flex items-center gap-2 text-xs text-[#6f6a80]">
        <Loader2 className="w-3.5 h-3.5 animate-spin text-[#967abc]" />
        Checking parent / child posts…
      </div>
    );
  }

  const hasParent = !!relations?.parent;
  const children = relations?.children ?? [];
  if (!hasParent && children.length === 0) return null;

  const renderCard = (post: RelatedPostDto, role: "Parent" | "Child") => {
    const thumbSrc = post.thumb_abs
      ? convertFileSrc(post.thumb_abs)
      : post.file_abs && !VIDEO_EXTENSIONS.includes((post.ext || "").toLowerCase()) && (post.ext || "").toLowerCase() !== "swf"
      ? convertFileSrc(post.file_abs)
      : post.preview_url || "";

    const isDownloading = downloadingId === post.source_id;
    const isParent = role === "Parent";

    return (
      <div
        key={`${role}-${post.source_id}`}
        onClick={() => {
          if (post.in_library && post.item_id) {
            onJumpToLocalItem(post.item_id, post.source_id);
          } else {
            onOpenExternalUrl(`https://e621.net/posts/${post.source_id}`);
          }
        }}
        title={
          post.in_library
            ? `${role} #${post.source_id} (In library — click to view)`
            : `${role} #${post.source_id} (On e621 — click to open or download)`
        }
        className={`relative flex-shrink-0 w-20 h-20 rounded-lg overflow-hidden cursor-pointer group border transition-colors bg-[#0f0f17] ${
          isParent
            ? "border-[#967abc]/70 hover:border-[#967abc]"
            : "border-sky-500/40 hover:border-sky-400"
        }`}
      >
        {thumbSrc ? (
          <img
            src={thumbSrc}
            alt={`#${post.source_id}`}
            className="w-full h-full object-cover group-hover:scale-105 transition-transform duration-150"
            loading="lazy"
            referrerPolicy="no-referrer"
          />
        ) : (
          <div className="w-full h-full flex items-center justify-center text-[10px] font-mono text-[#6f6a80]">
            #{post.source_id}
          </div>
        )}

        {/* Role badge */}
        <span
          className={`absolute top-1 left-1 px-1.5 py-0.5 rounded text-[9px] font-bold uppercase tracking-wider leading-none ${
            isParent
              ? "bg-[#967abc]/90 text-white"
              : "bg-sky-600/90 text-white"
          }`}
        >
          {role}
        </span>

        {/* Local vs Remote indicator */}
        {post.in_library ? (
          <span
            className="absolute top-1 right-1 p-0.5 rounded-full bg-emerald-600/90 text-white"
            title="In your local library"
          >
            <Database className="w-2.5 h-2.5" />
          </span>
        ) : (
          <button
            type="button"
            disabled={isDownloading}
            onClick={(e) => handleDownloadRemote(post, e)}
            title={`Download #${post.source_id} into library`}
            className="absolute top-1 right-1 p-1 rounded-full bg-black/75 hover:bg-[#967abc] text-white transition-colors disabled:opacity-50"
          >
            {isDownloading ? (
              <Loader2 className="w-2.5 h-2.5 animate-spin" />
            ) : (
              <Download className="w-2.5 h-2.5" />
            )}
          </button>
        )}

        {/* Footer ID */}
        <div className="absolute inset-x-0 bottom-0 px-1 py-0.5 bg-gradient-to-t from-black/90 to-transparent flex items-center justify-between text-[9px] font-mono text-gray-200">
          <span className="truncate">#{post.source_id}</span>
          {!post.in_library && <ExternalLink className="w-2.5 h-2.5 flex-shrink-0 opacity-75" />}
        </div>
      </div>
    );
  };

  return (
    <div className="mt-3 pt-3 border-t border-[#1d1b2d] space-y-2">
      <div className="flex items-center justify-between text-xs text-[#9e98aa]">
        <span className="font-semibold flex items-center gap-1.5">
          <GitBranch className="w-3.5 h-3.5 text-[#967abc]" />
          Relations
          {hasParent && children.length > 0
            ? ` (1 parent, ${children.length} ${children.length === 1 ? "child" : "children"})`
            : hasParent
            ? " (Parent)"
            : ` (${children.length} ${children.length === 1 ? "child" : "children"})`}
        </span>
      </div>
      <div className="flex items-center gap-2 overflow-x-auto pb-1">
        {relations?.parent && renderCard(relations.parent, "Parent")}
        {children.map((child) => renderCard(child, "Child"))}
      </div>
    </div>
  );
}
