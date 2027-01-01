# TailBurrow Agent Guide

## Orientation (Low-Token Navigation)
- Read `docs/ARCHITECTURE.md` (or run `npm run map`) before broad searches. It maps every feature to its frontend/backend files, Tauri events, and SQLite tables.
- See `docs/TESTING.md` for test patterns and `docs/DEVELOPMENT.md` for build/packaging setup.

## Mandatory Verification Before Finishing Code Changes
Run the full local CI suite before committing (never invent ad-hoc test sets to replace it):
```bash
npm run check:ipc && npm run version:check && npm run lint && npm run check:tests && npm test && npm run build && (cd src-tauri && cargo clippy --all-targets -- -D warnings && cargo test)
```

## Non-Negotiable Architecture & Safety Invariants
0. **No Test or Lint Tampering**: Never delete, skip (`.skip`, `.only`, `#[ignore]`), weaken assertions, lower test-count floors in `scripts/check-tests.mjs`, or add `@ts-ignore` / `#[allow(...)]` just to make a failing check pass. Fix the underlying bug; if an existing test genuinely contradicts a newly requested spec change, explain why explicitly in your response and update the test cleanly.
1. **IPC & Events**: Register every `#[tauri::command]` in `src-tauri/src/lib.rs` (`generate_handler![]`), re-export in `src-tauri/src/commands/mod.rs`, and document new Tauri events in `docs/ARCHITECTURE.md`.
2. **Safe Mode is enforced in Rust SQL, never frontend-only**: Every query, count, stats metric, health check, unavailable list, or diagnostic report must accept `safe_mode` and filter `AND rating = 's'`. Locking or switching libraries must immediately clear visible/cached NSFW state and re-check `has_app_lock`.
3. **Never hold `DbPool` across heavy reads or filesystem I/O**: Use `async fn` + `spawn_blocking` + `open_reader_for_app(&app)` (SQLite WAL). Background maintenance jobs must run through `commands/maintenance/queue.rs` with RAII guards so state resets even on panic or cancellation.
4. **Database & Media Integrity**:
   - Account for trashed rows (`trashed_at IS NOT NULL`) when checking `UNIQUE(source, source_id)` in sync, re-downloads, and imports.
   - Never delete local files on approximate IQDB matches — only exact MD5 duplicates whose canonical library file exists on disk.
   - Normalize external timestamps (e.g. FurAffinity) to ISO-8601 before storing in `created_at`.
5. **WebKitGTK / Linux & Cross-Platform Rules**:
   - Never mount idle `<video>` elements in grids; always tear down `<video>` pipelines on unmount/switch (`pause(); removeAttribute("src"); load()`).
   - Use fractional sub-pixel accumulators in `requestAnimationFrame` autoscroll loops (never `Math.round(speed * delta)`).
   - Do not warn Windows users about missing `ffmpeg`; always set `CREATE_NO_WINDOW` when spawning CLI probes on Windows; preserve Wayland frameless behavior without breaking Windows titlebar chrome.
6. **e621 Tag Subscriptions**: Exposed for **artists only** in TailBurrow (`GET /tag_subscriptions.json`, `POST /tag_subscriptions.json` with `tag_name`, `DELETE /tag_subscriptions/{id}.json`, Discover feed query `search:subscriptions`).
7. **Versioning**: Always bump versions with `npm run version:bump <ver>` and verify with `npm run version:check` — never hardcode version strings in `User-Agent` headers.
