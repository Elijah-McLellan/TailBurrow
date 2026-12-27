# TailBurrow 🦊

[![CI](https://github.com/Elijah-McLellan/TailBurrow/actions/workflows/ci.yml/badge.svg)](https://github.com/Elijah-McLellan/TailBurrow/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Elijah-McLellan/TailBurrow)](https://github.com/Elijah-McLellan/TailBurrow/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-purple.svg)](LICENSE)

> Just another vibe-code project.

TailBurrow is a fast, local-first desktop media library for archiving and browsing your art favorites. It stores files and metadata in a local SQLite library, providing offline access, tag-based search, a comics/pools reader, and a slideshow viewer.

Currently supports **e621** syncing, **FurAffinity** favorites syncing (native in-app browser login or `a`/`b` cookies), and **local file imports**, with more sources planned. Built with Tauri, React, and Rust for **Windows** and **Linux**.

---

## ✨ Features

### Library & Archiving

- **e621 Sync (API v2)** — Archives your e621 favorites, metadata, tags, and sources to a local library so they stay accessible even if deleted online.
- **FurAffinity Favorites Sync** — Native Rust + visible in-app browser window login (or `a`/`b` cookies), syncing favorites with full tags, artist, rating, MD5 cross-source deduplication (linking FA sources onto existing e621 items), and early-stop catch-up.
- **Local Imports & Enrichment** — Drag-and-drop or file-picker import for local images, videos (`.mp4`, `.webm`, `.mov`, `.m4v`, `.ogv`), and Adobe Flash `.swf` files with custom tags, ratings, and sources, plus batch MD5 + IQDB e621 metadata enrichment in Maintenance.
- **Smart Thumbnails & Background Backfill** — Caches static thumbnails for images, GIFs, and videos (via `ffmpeg` on Linux when installed), plays animations on hover to keep idle CPU/GPU usage low, and supports multi-threaded background thumbnail backfill.
- **Library Health & Sequential Maintenance** — Built-in integrity check, SQLite `VACUUM`, missing-file repair, orphaned-file matching/import, deleted-post checks, and metadata refreshes orchestrated through a sequential FIFO queue.
- **Parent / Child Post Relations** — Shows linked parent and child posts right in the detail pane with instant jumps to local items or one-click download from e621.
- **ZIP Export** — Export any single item or multi-selected batch directly into a `.zip` archive from the bulk bar or right-click menu.
- **Right-Click Context Menu** — Copy original full-resolution images to clipboard, open files in your default OS app, reveal them in your file manager, edit metadata, export as ZIP (with live progress), open any linked source (e621, FurAffinity, Twitter, Bluesky, etc.), or move to Trash.
- **Library Statistics & Self-Diagnosis** — Interactive **Settings → Stats** dashboard with storage usage, rating breakdown, artwork era & archiving charts, top artists/species/characters/tags, unusual/niche tags, and Hall of Fame highlights, plus an opt-in **Debug Overlay** for live FPS/decoder telemetry.
- **In-App Updates & Checksum Verification** — Checks GitHub Releases for new versions, downloads the matching OS build with live progress, and requires verification against `SHA256SUMS.txt`.
- **Safe Shutdown** — Prompts before closing if a sync, ZIP export, update download, or maintenance job is still running so active tasks can stop cleanly and remove temporary files.
- **Trash System** — Deleted items move to Trash first with restore, manual empty, and automatic 30-day cleanup on startup.

### Browsing & Search

- **Advanced Search** — SQL-powered search supports tags, negation (`-tag`), OR groups (`~tag1 ~tag2`), wildcards (`*`), numeric filters (`score:>100`, `score:10..50`, `favs:>20`), typed tags (`artist:`, `species:`, `character:`, `copyright:`, `lore:`, `meta:`), relation/ID filters (`id:`, `parent:`, `has:parent`, `has:children`), pool filters (`has:pool`, `-has:pool`, `pool:123`), type filters (`type:video`, `ext:png`), and rating filters (`rating:s`).
- **Masonry Grid & Detail Pane** — Configurable column count (1–8) with infinite scroll, viewport culling, and a resizable side detail pane.
- **Tag Categories** — Color-coded tag sections: Artist, Character, Species, Copyright, General, Meta, Lore.
- **Sort & Filter** — Sort by default (recently added), newest, oldest, score, or deterministic random shuffle. Filter by source.

### Viewer

- **Slideshow Mode** — Configurable speed (1s–15s) with video-aware timing.
- **Video & Flash Controls** — Local HTTP `Range` media streaming for reliable playback and seeking on Linux/WebKitGTK, auto-mute toggle, wait-for-video-end option, full playback controls, and Ruffle integration for `.swf` files.
- **Fullscreen** — Immersive fullscreen viewer with auto-hiding HUD controls.
- **Autoscroll** — Hands-free scrolling with adjustable speed for grid and comic browsing.
- **Metadata Editor** — Edit tags, ratings, and source URLs directly from the viewer, plus multi-select bulk tagging and bulk trash.

### Discover (e621 Feeds)

- **Saved Feeds** — Create, edit, and drag-reorder custom feeds from any e621 search query.
- **Live Search** — Search e621 directly from the app.
- **One-Click Favorite** — Favorite posts on e621 and download them to your library at the same time.
- **Blacklist** — Hide posts matching specific tags from Discover feeds.

### Comics & Pools

- **Automatic Pool Discovery** — Comics and pools are discovered automatically during e621 sync and when favoriting posts in Discover, with live progress in the bottom-left dock.
- **Comic Reader** — Vertical-strip and single-page reading modes in pool order, paginated loading, inline remote pages, and permanent SQLite-backed reading progress & page bookmarks with a Bookmarked filter.
- **Zoom & Autoscroll** — Scale from 45%–100% (strip mode) or 20%–100% (single-page mode) via UI or keyboard, plus built-in reader autoscroll.
- **Pool Cache** — Discovered pools and resolved page totals are cached for instant startup.

### Security & Privacy

- **App Lock** — PIN-based lock hashed with Argon2id; auto-locks when the window loses visibility.
- **Safe Mode PIN** — Separate PIN that silently restricts Library, Discover, Comics/Pools, Tag Autocomplete, and Trash to safe-rated (`rating:s`) content with no visible indicator.
- **Encrypted Local Credentials** — API credentials are verified before saving and encrypted at rest with AES-256-GCM using random per-write nonces.
- **Quick Lock** — `Ctrl+L` to lock instantly.

---

## ⌨️ Keyboard Shortcuts

| Key | Action |
|---|---|
| `A` / `←` | Previous item (or previous comic page in Single-Page mode) |
| `D` / `→` | Next item (or next comic page in Single-Page mode) |
| `F` | Toggle fullscreen |
| `Space` | Play / pause video (Library) or favorite post (Discover) |
| `M` | Toggle auto-mute videos |
| `V` | Toggle wait-for-video-end |
| `E` | Edit metadata |
| `S` | Toggle settings (Library/Comics) or favorite post (Discover) |
| `?` | Open keyboard shortcuts & search syntax cheatsheet |
| `Escape` | Close modal / exit fullscreen / close detail pane / exit comic reader |
| `Ctrl+A` | Select all visible library items |
| `Ctrl+L` | Lock app |
| `Ctrl++` / `Ctrl+-` | Zoom in / out (comic reader) |

---

## 🚀 Getting Started

1. Download the latest build from the [Releases](https://github.com/Elijah-McLellan/TailBurrow/releases) page (every release includes `SHA256SUMS.txt` for integrity verification):
   - **Windows**: `TailBurrow-<version>-windows-x64-portable.exe` (standalone portable executable)
   - **Linux (Portable)**: `.AppImage` (`chmod +x TailBurrow_*.AppImage && ./TailBurrow_*.AppImage`)
   - **Debian / Ubuntu**: `.deb`
   - **Fedora / RHEL**: `.rpm`
2. Launch TailBurrow and choose or create a folder for your library.
3. **Connect e621**:
   - Enter your e621 **username** and **API Key** (_e621 → Settings → Developer → API Keys → Manage API Keys_).
   - TailBurrow verifies your credentials before saving (or you can skip to use local imports only).
4. **Sync**: Click the top-bar sync icon (or open **Settings → Maintenance**) to archive your favorites locally.

> **Linux notes**: On Wayland sessions, TailBurrow runs borderless without a GTK titlebar (native titlebars remain enabled on Windows and X11). Installing `ffmpeg` enables static poster thumbnails for local MP4/WebM videos in the grid.

---

## 🗺️ Roadmap

- **More sources** *(not yet supported)*: Twitter/X and Bluesky archiving.
- **Viewer upgrades**: Image zoom & pan, remembered video volume, frame-stepping.
- **Library organization**: Custom local collections/albums and duplicate-merge UI.
- **Large-library scale**: Stored media dimensions for zero-shift virtualized masonry grids.

---

## 🧪 Development & Testing

- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — **Start here**: concise repository map, task-to-file routing table, Tauri events index, SQLite schema quick reference, and `npm run map` / `npm run check:ipc`.
- [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md) — Setup, on-disk library format, SQLite concurrency rules, media server/Linux details, safe shutdown hooks, and release workflow.
- [`docs/TESTING.md`](docs/TESTING.md) — Canonical test suites (`npm run check:ipc`, `npm test`, `npm run build`, `cd src-tauri && cargo test`) and engineering invariants.

---

## 📄 License

[MIT](LICENSE)
