# Developer Guide

This guide covers everything you need to know to build, extend, and maintain **TailBurrow** safely on both Linux and Windows.

For the canonical test commands and regression checklist, see [`docs/TESTING.md`](TESTING.md).

---

## 1. Tech Stack & Prerequisites

- **Desktop runtime**: Tauri v2 (`tauri = "2"`)
- **Frontend**: React 19, TypeScript 5.8, Vite 7, Tailwind CSS 3, `lucide-react`, `react-masonry-css`, Vitest 5
- **Backend**: Rust (2021 edition), bundled SQLite (`rusqlite` with `bundled` feature), `reqwest` (`rustls-tls`), `tokio`, `image`, `aes-gcm`, `argon2`, `zip`, `arboard`

### Prerequisites

- **Node.js 22+** and `npm`
- **Rust stable toolchain** (`rustup`)
- **Optional runtime tool**: `ffmpeg` on `PATH` for generating static poster thumbnails for local MP4/WebM videos
- **Linux system packages** (Debian/Ubuntu example; Arch/Fedora equivalents apply):
  ```bash
  sudo apt-get install -y \
    libwebkit2gtk-4.1-dev build-essential curl wget file \
    libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev patchelf rpm
  ```

### Running Locally

```bash
npm ci
npm run tauri dev
```

Standard verification before committing:

```bash
npm test                     # Vitest unit tests
npm run build                # TypeScript check + Vite production build
cd src-tauri && cargo test   # Rust unit tests (must have 0 warnings)
```

---

## 2. Repository Structure

### Frontend (`src/`)

| Path | Responsibility |
|---|---|
| `src/FavoritesViewer.tsx` | Top-level application shell: wires hooks, tab views (`viewer`, `feeds`, `comics`), modals, Tauri event listeners (`zip-export-progress`, `pool-sync-progress`, `pools-updated`, `app-close-requested`), and `TaskProgressDock`. |
| `src/hooks/useLibraryData.ts` | Library pagination, filtering, sorting, tag search, selection state, and bulk operations. |
| `src/hooks/useSyncState.ts` | e621 / experimental FA & Twitter sync state, credential verification, and maintenance job polling. |
| `src/hooks/useAppLock.ts` | App Lock & Safe Mode PIN state, auto-lock on visibility loss, and global mute coordination. |
| `src/hooks/useKeyboardShortcuts.ts` | Global keyboard shortcut router (respects open modals, inputs, fullscreen, and active tab). |
| `src/hooks/useToast.ts` | Toast notification queue. |
| `src/hooks/useComicsState.ts` | Auto-synced comic/pool browser state, persistent reading progress, Strip vs Single-Page mode, and page bookmarking. |
| `src/hooks/useUpdater.ts` | Startup & manual GitHub Release update checks, download progress, and SHA-256 verification state. |
| `src/components/ShortcutsModal.tsx` | `?` overlay showing all keyboard shortcuts and local library search operators. |
| `src/components/SafeShutdownModal.tsx` | Confirmation dialog when closing while background tasks are active. |
| `src/components/FooterBar.tsx` | App footer with version, update badge, Shortcuts trigger, item count, and Trash shortcut. |
| `src/components/LibraryPanel.tsx` | Masonry grid (`GridItem` + `Thumbnail`), tag filter bar, bulk selection bar, and resizable detail pane. |
| `src/components/Thumbnail.tsx` | Static thumbnail renderer with hover-only GIF/video playback and explicit `<video>` pipeline teardown on unmount. |
| `src/components/FeedsPanel.tsx` | Discover tab: saved e621 feeds, live search, drag-reorder pills, and one-click favorite + download. |
| `src/components/ComicsPanel.tsx` | Auto-synced comic/pool masonry browser and vertical comic reader (`PoolCover`, `ComicPage`). |
| `src/components/SettingsPanel.tsx` | Settings modal: General, Credentials, Security, Maintenance, and Stats (`StatsTab.tsx`). |
| `src/components/ImageContextMenu.tsx` | Right-click context menu: Copy, Open File, Reveal in Folder, Edit, Export ZIP, stacked external source links, Trash. |
| `src/components/TaskProgressDock.tsx` | Floating bottom-right progress dock for ZIP exports and automatic comic syncs. |
| `src/helpers.ts` / `src/types.ts` / `src/constants.ts` | Shared DTO mappers (`mapItemDto`), source link extraction, ETA formatting, TypeScript interfaces, and `APP_VERSION`. |

### Rust Backend (`src-tauri/src/`)

| Path | Responsibility |
|---|---|
| `src-tauri/src/lib.rs` | App startup, Linux Wayland & hybrid-GPU setup, Tauri state registration, `CloseRequested` safe-shutdown hook, and `invoke_handler!` command registry. |
| `src-tauri/src/commands/mod.rs` | Shared command helpers (`get_root`, `with_db`, `open_reader_for_app`), re-exports, and unit tests. |
| `src-tauri/src/commands/library_ops.rs` | Library CRUD, rich SQL search/pagination, trash management, local imports, thumbnails, and `ffmpeg` detection. |
| `src-tauri/src/commands/sync.rs` | e621 credentials/auth verification, interruptible sync worker, and FA/Twitter command wrappers. |
| `src-tauri/src/commands/pools.rs` | Comic/pool discovery, auto-sync cache merging, remote media proxy, and pool page pagination. |
| `src-tauri/src/commands/stats.rs` | Detailed library statistics aggregations (`LibraryDetailedStats`). |
| `src-tauri/src/commands/export.rs` | Clipboard copy, open/reveal file, and atomic/cancellable ZIP export. |
| `src-tauri/src/commands/security.rs` | App Lock and Safe Mode Argon2id PIN hashing & legacy migration. |
| `src-tauri/src/commands/maintenance.rs` | Deleted post checker, metadata updater, and FA/IQDB enrichment. |
| `src-tauri/src/commands/shutdown.rs` | Active background task tracking (`AtomicCounterGuard`) and safe shutdown coordination. |
| `src-tauri/src/commands/updater.rs` | GitHub Releases SemVer update checker and SHA-256-verified update downloader. |
| `src-tauri/src/db.rs` | SQLite schema, indexes, WAL setup, shared `DbPool`, and concurrent read-only `open_reader()`. |
| `src-tauri/src/config.rs` | Library root pointer persistence (`app_config_dir()/config.json` with portable `tailburrow.config.json` override and legacy temp-file migration). |
| `src-tauri/src/library.rs` | Library directory initialization and Tauri asset-protocol scope setup. |
| `src-tauri/src/media_server.rs` | Local `127.0.0.1` HTTP server with per-session random token and HTTP `Range` support for local video playback/seeking. |
| `src-tauri/src/secrets.rs` | Local AES-256-GCM encrypted credential store (`v2:` random 96-bit nonce per write, `0600` atomic writes, legacy migration). |
| `src-tauri/src/e621.rs` | e621 API v2 response normalization (`normalized_posts`). |
| `src-tauri/src/fa.rs` / `twitter.rs` / `chrome.rs` | Experimental FurAffinity & Twitter scrapers, gated behind the optional Cargo feature `--features experimental-scrapers` (disabled by default to keep normal builds smaller and faster). |

---

## 3. On-Disk Layout

### Library Root Pointer (`config.rs`)

1. If `tailburrow.config.json` exists next to the executable (portable mode), it takes precedence.
2. Otherwise TailBurrow stores `{ "library_root": "..." }` in the OS `app_config_dir()/config.json` (never `/tmp`).

### Inside a Library Folder

```text
<library_root>/
├── db.sqlite                  # SQLite database (WAL mode: -wal / -shm alongside)
├── media/                     # Downloaded and imported original files
├── .secrets/                  # AES-256-GCM encrypted API keys & cookies (0600)
└── .cache/
    ├── thumbs/                # MD5-keyed JPEG thumbnails (400px wide)
    ├── remote_media/          # Cached remote comic pages
    ├── tmp/                   # In-flight .part downloads (cleaned up on error/cancel)
    ├── pools_cache.json       # Cached discovered comic/pool metadata
    └── settings.json          # Portable per-library UI settings
```

---

## 4. SQLite Concurrency & Large-Library Performance (34k+ Posts)

TailBurrow libraries can contain **30,000+ posts and >1M `item_tags` rows**. Follow these rules to keep the UI instant:

1. **Never block Tauri's main/IPC thread**: Frequent read commands (`list_items`, `get_library_stats`, `get_trash_count`, `get_trashed_items`, `search_tags`, `get_post_pools`, `get_library_detailed_stats`) MUST be `pub async fn` running inside `tauri::async_runtime::spawn_blocking`.
2. **Use `db::open_reader` for concurrent reads**: SQLite runs in WAL mode (`journal_mode = WAL`). Read commands should open a dedicated read-only connection (`open_reader_for_app(&app)` → `PRAGMA query_only = ON`) instead of locking the shared `DbPool` mutex, so heavy stats queries or background sync writers never stall grid queries.
3. **Never walk the filesystem while holding a DB connection**: Compute disk sizes (`dir_size_bytes`) after dropping the SQLite connection.
4. **Push filtering and limits into SQL**: Avoid loading all tags/items into Rust vectors just to filter or slice them. Keep `HAVING` and `LIMIT` in SQL, and batch bulk writes (such as per-page `post_pools` inserts during e621 sync) inside a single transaction.
5. **Deterministic random shuffle**: `order = "random"` uses `random_shuffle_seed(offset == 0)` with a prime modulus so paginated infinite scroll never duplicates or skips items mid-session.

---

## 5. Media Serving, Thumbnails & Linux Power Efficiency

- **Images & thumbnails** load via Tauri's `asset://` protocol (`convertFileSrc`).
- **Videos (`mp4`/`webm`)** load via `MediaServer` (`http://127.0.0.1:<port>/<session-token>/<rel-path>`) because WebKitGTK on Linux requires proper HTTP `206 Partial Content` `Range` responses for seeking and playback. Note `tauri.conf.json` CSP explicitly allows `http://127.0.0.1:*` in `media-src`.
- **Idle grid rule**: Never mount `<video>` elements for idle grid cards. Always render a cached JPEG thumbnail (`Thumbnail.tsx`) and mount `<video>` only while hovered, running explicit pipeline teardown (`video.pause(); video.removeAttribute("src"); video.load()`) on unmount to avoid leaking WebKitGTK/GStreamer threads.
- **Hybrid iGPU + NVIDIA Linux laptops**: `configure_linux_media_env()` in `src-tauri/src/lib.rs` detects dual-GPU DRM nodes (`nvidia` + `i915`/`xe`/`amdgpu`) and sets `GST_PLUGIN_FEATURE_RANK` to disable GStreamer `nvcodec` decoders (unless overridden by the user), preventing short previews from waking the discrete NVIDIA GPU into `P0`.
- **Wayland borderless window**: `is_wayland_session()` disables GTK window decorations on Linux Wayland sessions only; X11 and Windows keep native titlebars.

---

## 6. Background Tasks, Events & Safe Shutdown

Long-running operations run off the UI thread and coordinate cleanly with app shutdown:

- **Events emitted from Rust → Frontend**:
  - `zip-export-progress` (`{ current, total, filename }`)
  - `pool-sync-progress` (`{ running, current, total, message }`)
  - `pools-updated` (`PoolInfo[]`)
  - `app-close-requested` (`string[]` of active task names)
- **Cancellation & cleanup**:
  - Downloads (`download_and_insert_e621_post`) and ZIP exports (`write_files_to_zip`) stream in **64KB chunks**, checking atomic cancel flags on every chunk and deleting `.part` / `.tmp` files immediately on cancel or error.
  - Rate-limit sleeps use `sleep_interruptible` (50ms slices) so Stop responds immediately.
  - Active ZIP exports and comic syncs use RAII `AtomicCounterGuard` counters so counts always decrement even on early return.
- **Adding a new background task**: Register its active check in `commands::active_background_tasks` and its cancel flag in `commands::request_cancel_all_background_tasks` so closing the window automatically protects it.

---

## 7. Security & Privacy Invariants

- **Secrets (`secrets.rs`)**: Encrypted with AES-256-GCM using a fresh 96-bit random nonce (`v2:`) per write and written atomically with `0600` permissions on Unix.
- **PINs (`commands.rs`)**: Hashed with Argon2id (domain-separated by `tailburrow_lock` vs `tailburrow_safe`), with transparent verification of legacy salted SHA-256 and MD5 hashes.
- **Safe Mode**: Enforced in Rust SQL (`AND i.rating = 's'`) across `list_items`, `get_library_stats`, `get_library_detailed_stats`, and `get_trashed_items` so search queries like `rating:e` cannot bypass Safe Mode.
- **User-Agent**: All outbound e621 HTTP requests use `concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), ...)` — never hardcode version numbers.

---

## 8. Versioning & Releases

1. Bump the version across all project files automatically:
   ```bash
   npm run version:bump -- 0.6.0   # or: patch | minor | major
   ```
   This updates `package.json`, `package-lock.json`, `src/constants.ts`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, and `src-tauri/Cargo.lock`, then runs `npm run version:check` (which also guards against hardcoded `TailBurrow/X.Y.Z` User-Agents).
2. Run the full verification suite (`npm run version:check && npm test && npm run build && cd src-tauri && cargo clippy --all-targets -- -D warnings && cargo test`).
3. Commit and push to `main`.
4. Create and push an **annotated tag** `vX.Y.Z` whose tag message contains the structured release notes:
   ```bash
   git tag -a vX.Y.Z -m "<release notes>"
   git push origin vX.Y.Z
   ```
5. [`.github/workflows/release.yml`](../.github/workflows/release.yml) automatically builds:
   - **Windows**: versioned portable `TailBurrow-X.Y.Z-windows-x64-portable.exe` (`npx tauri build --no-bundle`)
   - **Linux**: `.AppImage`, `.deb`, and `.rpm` (`npx tauri build --bundles deb,rpm,appimage`)
   - **Checksums**: `SHA256SUMS.txt` covering all uploaded release assets
   and publishes the GitHub Release using the annotated tag message.
