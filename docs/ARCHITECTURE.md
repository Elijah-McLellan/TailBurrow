# TailBurrow Architecture & Navigation Map

> **Quick orientation for humans and AI agents:** read this single file (or run `npm run map`) before searching the codebase. Production modules are modularized by domain and start with a 1-line summary comment.

---

## 1. Quick Commands

```bash
npm run map             # Print live file tree with line counts + 1-line module summaries
npm run check:ipc       # Verify every frontend invoke() matches src-tauri/src/lib.rs
npm run version:check   # Verify version alignment & no hardcoded User-Agent versions
npm run lint            # ESLint + React Hooks rules check
npm run check:tests     # Verify test-count ratchet, no .skip/.only/@ts-ignore/unauthorized #[ignore]
npm test                # Vitest frontend unit tests
npm run build           # TypeScript type-check + Vite bundle
npm run perf            # 30k-item Rust/SQLite performance benchmark report
cd src-tauri && cargo clippy --all-targets -- -D warnings && cargo test
```

---

## 2. Where to Edit (Task Routing Table)

| Task / Symptom | Frontend File(s) | Backend File(s) |
|---|---|---|
| Top bar, search chips, Ctrl+V tag paste, filters | `src/components/TopNavHeader.tsx` | `src-tauri/src/commands/library_ops/search.rs` |
| Library grid, off-screen culling, detail pane | `src/components/LibraryPanel.tsx`, `GridItem.tsx`, `Thumbnail.tsx` | `src-tauri/src/commands/library_ops/search.rs`, `thumbnails.rs` |
| Local search syntax (`score:`, `~or`, `has:pool`, `collection:`, wildcards) | `src/hooks/useLibraryData.ts`, `useCollectionsState.ts` | `src-tauri/src/commands/library_ops/search.rs`, `collections.rs` |
| Hover video/GIF playback, thumbnails, ffmpeg, SWF/Ruffle | `src/components/Thumbnail.tsx`, `SwfViewer.tsx` | `src-tauri/src/commands/library_ops/thumbnails.rs`, `media_server.rs` |
| Slideshow, fullscreen HUD, autoscroll, video looping | `src/hooks/useViewerPlayback.ts`, `ViewerOverlay.tsx`, `FeedViewerOverlay.tsx` | `src-tauri/src/media_server.rs` |
| Parent/child post relations strip | `src/components/RelatedPostsStrip.tsx` | `src-tauri/src/commands/relations.rs` |
| Discover (e621 feeds CRUD, live search, pagination, favs, artist subscriptions) | `src/hooks/useFeedsState.ts`, `useFollowedArtists.ts`, `FeedsPanel.tsx`, `FeedPostItem.tsx` | `src-tauri/src/commands/sync/e621_api.rs` |
| Comics / Pools grid, reader, bookmarks, scroll restore | `src/hooks/useComicsState.ts`, `ComicsPanel.tsx`, `PoolCover.tsx`, `ComicPage.tsx` | `src-tauri/src/commands/pools.rs` |
| Right-click menu, clipboard copy, open/reveal, ZIP export | `src/hooks/useItemActions.ts`, `ImageContextMenu.tsx` | `src-tauri/src/commands/export.rs` |
| Local file import & drag-and-drop | `src/hooks/useImportFiles.ts`, `ImportModal.tsx` | `src-tauri/src/commands/library_ops/import.rs` |
| Trash bin, restore, 30-day auto-prune | `src/hooks/useItemActions.ts`, `TrashModal.tsx` | `src-tauri/src/commands/library_ops/trash.rs` |
| Settings modal & tabs (General/Accounts/Security/Maintenance/Stats) | `src/components/SettingsPanel.tsx`, `src/components/settings/*.tsx`, `StatsTab.tsx` | `src-tauri/src/commands/stats.rs`, `maintenance/*`, `security.rs` |
| e621 credentials, auth verification, favorites sync | `src/hooks/useSyncState.ts`, `CredentialsScreen.tsx` | `src-tauri/src/commands/sync/e621_api.rs`, `e621_sync.rs`, `e621.rs` |
| FurAffinity browser/cookie sign-in & favorites sync | `src/hooks/useSyncState.ts`, `AccountsSettingsTab.tsx`, `MaintenanceSettingsTab.tsx` | `src-tauri/src/fa/{mod,parser,webview,session,sync,db_ops}.rs`, `commands/sync/external_sync.rs` |
| Twitter / X browser sign-in & bookmarks sync | `src/hooks/useSyncState.ts`, `AccountsSettingsTab.tsx`, `MaintenanceSettingsTab.tsx` | `src-tauri/src/twitter/{mod,parser,webview,sync,db_ops}.rs`, `commands/sync/external_sync.rs` |
| Sequential maintenance queue & background workers | `src/components/settings/MaintenanceSettingsTab.tsx` | `src-tauri/src/commands/maintenance/{queue,deleted_check,metadata_update,enrich,thumb_backfill,health}.rs` |
| App Lock PIN, Safe Mode PIN, encrypted secrets | `src/hooks/useAppLock.ts`, `LockScreen.tsx` | `src-tauri/src/commands/security.rs`, `secrets.rs` |
| Safe window-close guard & task cancellation | `src/components/SafeShutdownModal.tsx`, `FavoritesViewer.tsx` | `src-tauri/src/commands/shutdown.rs`, `lib.rs` |
| In-app update check & SHA-256 download | `src/hooks/useUpdater.ts`, `FooterBar.tsx` | `src-tauri/src/commands/updater.rs` |
| Self-diagnosis Debug HUD & local diagnostics | `src/components/DebugOverlay.tsx` | `src-tauri/src/commands/diagnostics.rs` |
| Linux Wayland / GStreamer / hybrid-GPU startup tweaks | — | `src-tauri/src/lib.rs` |
| SQLite tables, indexes, WAL pool | — | `src-tauri/src/db.rs` |

---

## 3. Directory Architecture

### Frontend (`src/`)
- **Entry & Shell**: `main.tsx` → `App.tsx` → `FavoritesViewer.tsx` (wires domain hooks, tab panels, overlays, modals, and Tauri events).
- **Shared Modules**: `types.ts` (DTOs), `constants.ts` (`APP_VERSION`, extensions, tag styles), `helpers.ts` + `helpers.test.ts`.
- **State Hooks (`src/hooks/`)**:
  - `useLibraryData.ts` — paginated local library queries, tag autocomplete, selection, bulk ops
  - `useFeedsState.ts` — Discover feeds CRUD, default `search:subscriptions` feed, e621 search pagination, favorites, fullscreen video proxy
  - `useFollowedArtists.ts` — e621 artist-only follow/unfollow state synced with `/tag_subscriptions.json`
  - `useCollectionsState.ts` — SQLite local collections (albums) and saved searches state
  - `useLibraryLifecycle.ts` — app bootstrap, library switching, settings restore, and unloading
  - `useBackendEvents.ts` — global Tauri progress/lifecycle event listeners and progress dock derivation
  - `useMaintenancePolling.ts` — background maintenance and e621 sync polling
  - `useComicsState.ts` — pools grid, comic reader, bookmarks, scroll restoration
  - `useViewerPlayback.ts` — slideshows, HUD auto-hide, video refs, autoscroll, bounded image preloading
  - `useItemActions.ts` — metadata edit modal, trash modal, context menu, ZIP export
  - `useImportFiles.ts` — local file dialog + Tauri drag-and-drop import
  - `useSyncState.ts` — e621/FA/Twitter credentials, sync & maintenance polling
  - `useAppLock.ts` — App Lock & Safe Mode PIN state
  - `useKeyboardShortcuts.ts` — global shortcut router
  - `useUpdater.ts` — GitHub release check & verified download
  - `useToast.ts` — ephemeral toast queue
- **UI Components (`src/components/`)**:
  - Tab panels: `LibraryPanel.tsx`, `FeedsPanel.tsx`, `ComicsPanel.tsx`, `SettingsPanel.tsx` (+ `settings/{General,Accounts,Security,Maintenance}SettingsTab.tsx`, `StatsTab.tsx`)
  - Chrome & overlays: `TopNavHeader.tsx`, `FooterBar.tsx`, `ViewerOverlay.tsx`, `FeedViewerOverlay.tsx`, `TaskProgressDock.tsx`, `AutoscrollWidget.tsx`, `DebugOverlay.tsx`
  - Cards & detail widgets: `GridItem.tsx`, `Thumbnail.tsx`, `FeedPostItem.tsx`, `PoolCover.tsx`, `ComicPage.tsx`, `RelatedPostsStrip.tsx`, `SwfViewer.tsx`, `TagSection.tsx`
  - Modals & gates: `LockScreen.tsx`, `WelcomeScreen.tsx`, `CredentialsScreen.tsx`, `EditModal.tsx`, `ImportModal.tsx`, `TrashModal.tsx`, `BulkTagModal.tsx`, `UnavailableModal.tsx`, `ConfirmModal.tsx`, `SafeShutdownModal.tsx`, `ShortcutsModal.tsx`, `ImageContextMenu.tsx`

### Backend (`src-tauri/src/`)
- **Core Services**:
  - `lib.rs` — Tauri bootstrap, Linux Wayland/GStreamer config, `CloseRequested` guard, `generate_handler![]` (113 commands)
  - `db.rs` — SQLite schema, indexes, migrations, WAL `DbPool` & concurrent read-only `open_reader()`
  - `library.rs` — library layout (`media/`, `.cache/`, `library.db`), legacy DB migration, asset/FS scoping
  - `config.rs` — `.tailburrow-root`, `config.json`, and portable `tailburrow.config.json` library root pointer
  - `secrets.rs` — AES-256-GCM (`v2:`) per-library secrets vault (`.cache/secrets.json`)
  - `media_server.rs` — local `127.0.0.1` HTTP `Range` streaming server for smooth video seeking & remote media cache
  - `e621.rs` — e621 API v2 post normalization adapter
  - `fa/` — native Rust FurAffinity sync (`mod.rs`, `parser.rs`, `webview.rs`, `session.rs`, `sync.rs`, `db_ops.rs`) using a visible Tauri webview session
  - `twitter/` — native Rust Twitter/X bookmarks sync (`mod.rs`, `parser.rs`, `webview.rs`, `sync.rs`, `db_ops.rs`) using a visible Tauri webview + Bookmarks GraphQL hook
- **IPC Commands (`src-tauri/src/commands/`)**:
  - `mod.rs` — re-exports all submodules (`pub use ...::*`) + shared helpers (`get_root`, `with_db`, `open_reader_for_app`)
  - `library_ops/` — `mod.rs` (config, settings, item edits), `search.rs` (SQL query compiler, `list_items`, `search_tags`), `collections.rs` (local collections & saved searches), `thumbnails.rs` (atomic image/ffmpeg thumbs, Ruffle SWF), `import.rs` (streaming import), `trash.rs` (trash CRUD + 30-day prune)
  - `sync/` — `mod.rs`, `e621_api.rs` (creds, verify, fetch, favorite, single download), `e621_sync.rs` (background sync + auto pool discovery), `external_sync.rs` (FA/Twitter shims)
  - `maintenance/` — `mod.rs`, `queue.rs` (sequential FIFO scheduler + RAII guards), `deleted_check.rs`, `metadata_update.rs`, `enrich/{mod,lookup}.rs` (MD5/IQDB), `thumb_backfill.rs`, `health/{mod,repair,orphan_import}.rs` (integrity check, vacuum, repair missing, orphan import)
  - `pools/` — `mod.rs` (comic/pool sync, cache, page fetching), `media_proxy.rs` (`proxy_remote_media`), `progress.rs` (SQLite comic bookmarks/progress)
  - `relations.rs` — parent/child post lookup (`get_post_relations`) & `download_e621_post_by_id`
  - `stats.rs` — library analytics with SQLite `stats_cache` fingerprinting
  - `export.rs` — clipboard copy, OS open/reveal, cancellable streaming ZIP export
  - `security.rs` — Argon2id App Lock & Safe Mode PIN commands
  - `shutdown.rs` — active task tracking (`AtomicCounterGuard`) & `confirm_safe_shutdown`
  - `updater.rs` — GitHub release SemVer check & `SHA256SUMS.txt` verified download
  - `diagnostics.rs` — opt-in diagnostic ring buffer, system/WebKit metrics, `ffmpeg` probe
  - `tests.rs` — Rust unit/integration test suite + `#[ignore]` 30k-item `perf_benchmark_suite`

---

## 4. Tauri Events (Backend → Frontend)

| Event Name | Payload Type | Emitted From | Consumed In |
|---|---|---|---|
| `zip-export-progress` | `ZipExportProgress` | `commands/export.rs` | `FavoritesViewer.tsx` |
| `pool-sync-progress` | `PoolSyncProgress` | `commands/pools.rs` | `FavoritesViewer.tsx` |
| `pools-updated` | `PoolInfo[]` | `commands/pools.rs` | `FavoritesViewer.tsx` |
| `thumb-backfill-progress` | `MaintenanceProgress` | `commands/maintenance/thumb_backfill.rs` | `FavoritesViewer.tsx` |
| `health-repair-progress` | `MaintenanceProgress` | `commands/maintenance/health.rs` | `FavoritesViewer.tsx` |
| `maintenance-queue-changed` | `MaintenanceQueueSnapshot` | `commands/maintenance/queue.rs` | `MaintenanceSettingsTab.tsx` |
| `update-download-progress` | `UpdateDownloadProgress` | `commands/updater.rs` | `useUpdater.ts` |
| `fa-sync-progress` | `FASyncStatus` | `fa/sync.rs` | `useSyncState.ts` |
| `fa-auth-updated` | `string \| null` | `fa/sync.rs` | `useSyncState.ts` |
| `twitter-sync-progress` | `TwitterSyncStatus` | `twitter/sync.rs` | `useSyncState.ts` |
| `twitter-auth-updated` | `string \| null` | `twitter/sync.rs` | `useSyncState.ts` |
| `stats-storage-updated` | `StatsStorageUpdate` | `commands/stats.rs` | `StatsTab.tsx` |
| `app-close-requested` | `string[]` (task names) | `lib.rs` | `FavoritesViewer.tsx` |

---

## 5. SQLite Schema Quick Reference (`src-tauri/src/db.rs`)

- **`items`** — Core media table (`item_id`, `source`, `source_id`, `md5`, `file_rel`, `ext`, `rating`, `fav_count`, `score_total`, `created_at`, `added_at`, `primary_artist`, `trashed_at`, `deleted_at`, `parent_id`, `children_json`; `UNIQUE(source, source_id)`).
- **`tags` / `item_tags`** — Normalized tag vocabulary (`name`, `type`) and many-to-many join (`ON DELETE CASCADE`).
- **`sources` / `item_sources`** — Normalized source URLs and many-to-many join.
- **`post_pools` / `pool_scan_log` / `comic_progress`** — e621 post-to-pool links, scanned post tracking, and permanent comic bookmarks/reading progress.
- **`unavailable_posts`** — Posts that were deleted/blocked/failed during sync.
- **`settings`** — Key-value library settings (e.g. `diagnostics_enabled`).
- **`stats_cache`** — Cached `LibraryDetailedStats` JSON keyed by `safe_mode` + mutation fingerprint.

---

## 6. Key Invariants (Don't Break These)

1. **All IPC commands must be registered** in `src-tauri/src/lib.rs` (`tauri::generate_handler![]`) and re-exported in `src-tauri/src/commands/mod.rs` — verified automatically by `npm run check:ipc`.
2. **Never hold `DbPool` across heavy reads or filesystem I/O**: read commands use `async fn` + `spawn_blocking` + `open_reader_for_app(&app)` (SQLite WAL).
3. **Safe Mode is enforced in Rust SQL** (`AND i.rating = 's'`), never only on the frontend.
4. **Sequential maintenance queue**: background maintenance jobs run one at a time via `commands/maintenance/queue.rs` and must clean up state via RAII guards even on panic/cancellation.
5. **No idle `<video>` elements in grids**: always show cached thumbnails and tear down `<video>` pipelines on unmount to keep WebKitGTK memory flat.
