/** Vitest unit tests for pure frontend helpers. */
import { describe, it, expect, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({
  convertFileSrc: (path: string) => `asset://localhost/${encodeURIComponent(path)}`,
}));

import {
  mapItemDto,
  getDisplayArtists,
  getSocialMediaName,
  getItemSourceLinks,
  parsePositiveInt,
  formatETA,
} from "./helpers";
import type { ItemDto } from "./types";

const baseDto: ItemDto = {
  item_id: 42,
  source: "e621",
  source_id: "12345",
  remote_url: "https://e621.net/posts/12345",
  file_abs: "/lib/media/test.png",
  file_rel: "media/test.png",
  thumb_abs: "/lib/.cache/thumbs/abc.jpg",
  media_url: null,
  ext: "png",
  sources: ["https://bsky.app/profile/artist"],
  rating: "s",
  fav_count: 10,
  score_total: 25,
  timestamp: "2026-01-01T00:00:00Z",
  added_at: "2026-01-02T00:00:00Z",
  tags_general: ["solo"],
  tags_artist: ["cool_artist", "conditional_dnp"],
  tags_copyright: [],
  tags_character: ["char1"],
  tags_species: ["fox"],
  tags_meta: [],
  tags_lore: [],
};

describe("mapItemDto", () => {
  it("maps static image DTO with cached thumbnail URL", () => {
    const item = mapItemDto(baseDto);
    expect(item.url).toContain("asset://localhost/");
    expect(item.thumbUrl).toContain("asset://localhost/");
    expect(item.tags).toEqual(["solo", "cool_artist", "conditional_dnp", "char1", "fox"]);
    expect(item.score.total).toBe(25);
  });

  it("prefers local HTTP media_url for video extensions", () => {
    const item = mapItemDto({
      ...baseDto,
      ext: "mp4",
      file_abs: "/lib/media/clip.mp4",
      media_url: "http://127.0.0.1:43210/tok/media/clip.mp4",
    });
    expect(item.url).toBe("http://127.0.0.1:43210/tok/media/clip.mp4");
  });

  it("leaves thumbUrl undefined when thumb_abs is absent", () => {
    const item = mapItemDto({ ...baseDto, thumb_abs: null });
    expect(item.thumbUrl).toBeUndefined();
  });
});

describe("getDisplayArtists", () => {
  it("filters deny-listed pseudo-artists", () => {
    expect(getDisplayArtists({ artist: ["conditional_dnp", "jane_doe", "sound_warning"] })).toBe("jane_doe");
  });

  it("returns Unknown when no real artists remain", () => {
    expect(getDisplayArtists({ artist: ["unknown_artist", "conditional_dnp"] })).toBe("Unknown");
  });
});

describe("getSocialMediaName", () => {
  it("identifies common art platforms", () => {
    expect(getSocialMediaName("https://bsky.app/profile/test")).toBe("Bluesky");
    expect(getSocialMediaName("https://furaffinity.net/view/123")).toBe("FurAffinity");
    expect(getSocialMediaName("https://x.com/user/status/1")).toBe("Twitter");
    expect(getSocialMediaName("not-a-url")).toBe("Source");
  });
});

describe("getItemSourceLinks", () => {
  it("stacks e621 and all deduplicated HTTP source links", () => {
    const links = getItemSourceLinks({
      source: "e621",
      source_id: "999",
      sources: [
        "https://e621.net/posts/999",
        "https://www.furaffinity.net/view/12345/",
        "https://www.furaffinity.net/view/12345",
        "https://x.com/artist/status/555",
        "https://bsky.app/profile/artist/post/abc",
        "ftp://ignored.example.com/file",
      ],
    });
    expect(links).toEqual([
      { label: "Open on e621", url: "https://e621.net/posts/999" },
      { label: "Open on FurAffinity", url: "https://www.furaffinity.net/view/12345/" },
      { label: "Open on Twitter", url: "https://x.com/artist/status/555" },
      { label: "Open on Bluesky", url: "https://bsky.app/profile/artist/post/abc" },
    ]);
  });
});

describe("parsePositiveInt", () => {
  it("accepts blank and positive integers, rejects invalid inputs", () => {
    expect(parsePositiveInt("")).toEqual({ ok: true, value: null });
    expect(parsePositiveInt("  50 ")).toEqual({ ok: true, value: 50 });
    expect(parsePositiveInt("0")).toEqual({ ok: false });
    expect(parsePositiveInt("-5")).toEqual({ ok: false });
    expect(parsePositiveInt("1.5")).toEqual({ ok: false });
    expect(parsePositiveInt("abc")).toEqual({ ok: false });
  });
});

describe("formatETA", () => {
  it("returns null before elapsed threshold or when finished", () => {
    const nowIso = new Date().toISOString();
    expect(formatETA(nowIso, 1, 10)).toBeNull();
    expect(formatETA(new Date(Date.now() - 10_000).toISOString(), 10, 10)).toBeNull();
  });

  it("formats remaining seconds and minutes", () => {
    const tenSecondsAgo = new Date(Date.now() - 10_000).toISOString();
    expect(formatETA(tenSecondsAgo, 5, 10)).toMatch(/^~\d+s left$/);
  });
});
