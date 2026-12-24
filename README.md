# TailBurrow 🦊

> Just another vibe-code project.

TailBurrow is a fast, local-first desktop media library for archiving and browsing your art favorites. It stores files and metadata in a local SQLite library, providing offline access, advanced tag-based searching, comics/pools reading, and a slideshow viewer.

It syncs with e621 (with experimental FurAffinity and Twitter/X support), ensuring your favorites stay accessible even if they disappear from the internet.

Built with Tauri, React, and Rust for **Windows** and **Linux**.

---

## ✨ Features

### Library & Sync

- **Offline Archiving** — Downloads images/videos and metadata to your local drive.
- **Sync All** — Top-bar button syncs all configured accounts sequentially and summarizes results in a toast.
- **Hybrid Upgrade** — Imports from FurAffinity and cross-references e621 by MD5/similarity to upgrade files and metadata when available.
- **Smart Thumbnails** — Caches static thumbnails for images, GIFs, and videos (via `ffmpeg` when installed), playing animations on hover to keep idle CPU and GPU usage low.
- **Copy Original Image** — Right-click context menu copies the original full-resolution file to clipboard.
- **Trash System** — Deleted items go to trash first with restore capability, manual empty, and automatic cleanup.

### Browsing & Search

- **Advanced Search** — SQL-powered search supports tags, negation (`-tag`), wildcards (`*`), type filters (`type:video`, `ext:png`), and rating filters (`rating:s`).
- **Masonry Grid & Detail Pane** — Configurable column count (1–8) with infinite scroll and a resizable side detail pane.
- **Tag Categories** — Color-coded tag sections: Artist, Character, Species, Copyright, General, Meta, Lore.
- **Sort & Filter** — Sort by default, newest, oldest, score, or deterministic random shuffle. Filter by source (e621, FurAffinity, Local Import).

### Viewer

- **Slideshow Mode** — Configurable speed (1s–15s), with video-aware timing.
- **Video Controls** — Local HTTP `Range` media streaming for reliable seeking on Linux/WebKitGTK, auto-mute toggle, wait-for-video-end option, and full playback controls.
- **Fullscreen** — Immersive fullscreen viewer with auto-hiding HUD controls.
- **Autoscroll** — Hands-free scrolling with adjustable speed for grid and comic browsing.
- **Metadata Editor** — Edit tags, ratings, and source URLs directly from the viewer, plus bulk tagging and bulk trash.

### Discover (e621 Feeds)

- **Saved Feeds** — Create and reorder custom feeds from any e621 search query.
- **Live Search** — Search e621 directly from the app (e621 API v2 compatible).
- **One-Click Favorite** — Favorite posts on e621 and download to your library simultaneously.
- **Blacklist** — Hide posts matching specific tags from feed results.

### Comics & Pools

- **Pool Discovery** — Scan your e621 favorites to find pools (comics, series, collections).
- **Comic Reader** — Vertical-scroll reader with pages in pool order, paginated loading, and inline remote pages.
- **Zoom & Autoscroll** — Scale from 10% to 100% via UI or keyboard, plus built-in reader autoscroll.
- **Pool Cache** — Discovered pools and resolved page totals are cached for instant startup.

### Security

- **App Lock** — PIN-based lock that auto-locks when the window loses visibility.
- **Safe Mode** — Separate PIN that opens the app showing only safe-rated content across Library, Discover, and Trash, with no visible indicator.
- **Quick Lock** — `Ctrl+L` to lock instantly.

---

## ⌨️ Keyboard Shortcuts

| Key | Action |
|---|---|
| `A` / `←` | Previous item |
| `D` / `→` | Next item |
| `F` | Toggle fullscreen |
| `Space` | Play / pause video (Library) or favorite post (Discover) |
| `M` | Toggle auto-mute videos |
| `V` | Toggle wait-for-video-end |
| `E` | Edit metadata |
| `S` | Toggle settings (Library/Comics) or favorite post (Discover) |
| `Escape` | Close modal / exit fullscreen / close detail pane / exit comic reader |
| `Ctrl+A` | Select all visible library items |
| `Ctrl+L` | Lock app |
| `Ctrl++` / `Ctrl+-` | Zoom in/out (comic reader) |

---

## 🚀 How to Use

1. Download the latest build from the [Releases](https://github.com/Elijah-McLellan/TailBurrow/releases) page:
   - **Windows**: `tail-burrow.exe` (standalone portable executable)
   - **Linux (Portable)**: `.AppImage` (`chmod +x TailBurrow_*.AppImage && ./TailBurrow_*.AppImage`)
   - **Debian / Ubuntu**: `.deb`
   - **Fedora / RHEL**: `.rpm`
2. Launch TailBurrow and select or create a folder for your library.
3. **Connect e621**:
   - Open **Settings → Accounts**.
   - Enter your e621 **username** and **API Key** (_e621 Settings → Developer → API Keys_).
4. **Sync**: Click the top-bar sync icon (or **Settings → Maintenance → e621 Sync**) to archive your favorites locally.

---

## 🐾 Experimental Sources (FurAffinity / Twitter)

Enable **Experimental Features** in **Settings → General** to configure FurAffinity cookies (`a` and `b`) or Twitter/X bookmark syncing.

---

## 📄 License

[MIT](LICENSE)
