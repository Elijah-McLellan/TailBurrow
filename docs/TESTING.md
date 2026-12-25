# Testing Guide

This document defines the **canonical test suites, verification commands, and engineering invariants** for TailBurrow. Every contributor (human or AI) should run these exact suites before committing or opening a pull request so testing stays consistent across tools and sessions.

For architecture, setup, on-disk layout, and release workflows, see [`docs/DEVELOPMENT.md`](DEVELOPMENT.md).

---

## Quick Verification Commands

Run all three checks from the repository root before every commit or PR:

```bash
# 0. Version alignment & IPC contract verification
npm run version:check
npm run check:ipc

# 1. Frontend unit tests (Vitest)
npm test

# 2. TypeScript typecheck + production bundle
npm run build

# 3. Rust Clippy lints + unit tests (must compile with 0 warnings)
cd src-tauri && cargo clippy --all-targets -- -D warnings && cargo test
```

All three checks also run automatically on every push and pull request via [`.github/workflows/ci.yml`](../.github/workflows/ci.yml) on Ubuntu and Windows.

---

## Test Suites Overview

### 1. Frontend Unit Tests (`npm test`)

Powered by **Vitest** (`vitest.config.ts`).

| File | What It Tests |
|---|---|
| [`src/helpers.test.ts`](../src/helpers.test.ts) | `mapItemDto` (asset URLs, local HTTP video `media_url` priority, missing thumbnails), `getDisplayArtists` (pseudo-artist deny list), `getSocialMediaName` (platform recognition), `getItemSourceLinks` (stacked deduplicated HTTP source links), `parsePositiveInt`, `formatETA`. |

### 2. Rust Backend Unit Tests (`cd src-tauri && cargo test`)

| Module | Test | What It Guards |
|---|---|---|
| `config::tests` | `writes_to_persistent_by_default` | Library pointer persists to `app_config_dir` (never `/tmp`). |
| `config::tests` | `prefers_portable_pointer_when_present` | Portable `tailburrow.config.json` next to the binary takes precedence. |
| `config::tests` | `migrates_legacy_temp_pointer_to_persistent` | Automatic migration from legacy temp-dir pointer files. |
| `secrets::tests` | `v2_uses_fresh_random_nonce_per_write` | AES-256-GCM (`v2:`) uses random 96-bit nonces per write (no nonce reuse). |
| `secrets::tests` | `migrates_legacy_v1_and_plaintext_files_to_v2` | Backward-compatible migration of legacy encrypted/plaintext secrets. |
| `e621::tests` | `maps_v2_post_to_legacy_layout` / `passes_legacy_envelope_through` | e621 API v2 response normalization. |
| `fa::parser::tests` | Cookie parsing, username/filename sanitization, ext cleanup, rating mapping, challenge detection, media payload validation | FurAffinity parser & safety invariants (rejects HTML error pages, strips query params). |
| `fa::db_ops::tests` | `inserts_fa_item_tags_and_source_and_detects_trashed_duplicates`, `md5_dedup_attaches_fa_source_url_to_existing_e621_item` | Transactional FA insert, trashed-row duplicate protection, and cross-source MD5 source linking. |
| `media_server::tests` | `serves_full_range_and_blocks_traversal` | Local HTTP `Range` streaming, token validation, and path traversal protection. |
| `commands::tests` | `safe_mode_cannot_be_bypassed_by_rating_tokens` | Server-side SQL enforcement of Safe Mode even when search contains `rating:e`/`rating:q`. |
| `commands::tests` | `rich_local_search_operators_and_or_groups_work` | Local search `score:`, `favcount:`/`favs:`, `~or` groups, `has:pool`, `pool:id`, typed tag prefixes, and Safe Mode enforcement inside `~` groups. |
| `commands::tests` | `updater_semver_assets_and_sha256sums_work` | Update SemVer comparison, OS release asset selection, `SHA256SUMS.txt` parsing, and trusted GitHub URL validation. |
| `commands::tests` | `library_health_check_detects_missing_orphans_duplicates_and_thumbs` | SQLite integrity check, missing media detection, orphaned file scan, missing thumbnail count, and duplicate MD5 detection. |
| `commands::tests` | `random_shuffle_pagination_has_no_duplicates_or_gaps` | Deterministic paginated random shuffle without duplicates across pages. |
| `commands::tests` | `argon2_pin_hashing_and_legacy_migration_work` | Argon2id PIN hashing + cross-prefix isolation + legacy SHA-256/MD5 verification. |
| `commands::tests` | `exports_files_to_zip_and_deduplicates_names` | Atomic ZIP export, filename deduplication, progress callbacks, empty-input rejection. |
| `commands::tests` | `zip_export_respects_cancel_and_cleans_up_temp_file` | Safe shutdown cancellation removes `.tmp` files and never leaves partial archives. |
| `commands::tests` | `merges_pools_preserving_exact_counts` | Auto-synced comic pools preserve verified page counts and sorted order. |
| `commands::tests` | `computes_detailed_stats_and_respects_safe_mode` | Library statistics accuracy, artist deny-list filtering, unusual tags, and Safe Mode filtering. |
| `commands::tests` | `detailed_stats_scales_cleanly_on_large_library` | Multi-thousand-item SQLite scaling for detailed stats and bounded unusual/one-off tag queries. |
| `commands::tests` | `sleep_interruptible_wakes_immediately_on_cancel` | e621 sync cancellation wakes rate-limit waits promptly instead of stalling. |

---

## Architectural Invariants to Preserve

When modifying code or adding features, keep these invariants intact and add a regression test whenever fixing a bug:

1. **Zero compiler / TypeScript warnings**: `cargo test` and `npm run build` must finish cleanly with zero warnings.
2. **Never block Tauri's main IPC thread or hold `DbPool` across heavy I/O**:
   - Frequent read commands (`list_items`, `get_library_stats`, `get_trash_count`, `get_trashed_items`, `search_tags`, `get_post_pools`, `get_library_detailed_stats`) must remain `async fn` using `spawn_blocking` + a dedicated WAL reader (`db::open_reader`), never holding the global `DbPool` mutex across large aggregations or filesystem walks.
3. **Interruptible background jobs & safe shutdown**:
   - Long-running background tasks (sync, ZIP export, pool sync, maintenance) must check atomic cancel flags in tight loops, clean up `.part`/`.tmp` files on cancel/error, and register themselves in `commands::active_background_tasks` so closing the window prompts for safe shutdown.
4. **Safe Mode enforcement in SQL**:
   - Safe Mode filtering (`rating = 's'`) must always be enforced in Rust SQL queries (`list_items`, `get_library_stats`, `get_library_detailed_stats`, `get_trashed_items`), never only in frontend filters.
5. **Linux performance & desktop behavior**:
   - Never mount idle `<video>` elements in the grid; always render cached static thumbnails (`Thumbnail.tsx`) and play video/animation only on hover with explicit `<video>` pipeline teardown on unmount.
   - Keep `configure_linux_media_env()` in `src-tauri/src/lib.rs` (disabling GStreamer `nvcodec` on hybrid iGPU + NVIDIA laptops) and Wayland-only borderless decorations (`is_wayland_session()`), both gated behind `#[cfg(target_os = "linux")]`.

---

## Adding New Tests

- **Pure TypeScript helpers** (`src/helpers.ts`, formatting, parsing, URL/source utilities): add unit tests in `src/helpers.test.ts` (or a sibling `*.test.ts` file) and run `npm test`.
- **Rust business logic** (SQL queries, sync helpers, file/archive operations, auth/crypto): extract pure functions testable with in-memory SQLite (`Connection::open_in_memory()`) or temp directories and add tests under `#[cfg(test)] mod tests` in the relevant `src-tauri/src/*.rs` module.
- **Avoid live network calls** in unit tests so the suite stays fast, deterministic, and offline-capable in CI.
