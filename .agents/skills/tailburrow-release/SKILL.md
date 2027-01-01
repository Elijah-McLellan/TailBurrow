---
name: tailburrow-release
description: >-
  Guides bumping TailBurrow's version, running full pre-release checks, tagging
  a release for GitHub Actions (Windows portable .exe and Linux AppImage/deb/rpm),
  and populating structured GitHub release notes from commit history. Use when
  the user asks to cut, bump, tag, or publish a TailBurrow release or backfill
  release notes.
---

# TailBurrow Release Runbook

## Steps

1. **Bump version across all manifests & constants**
   ```bash
   npm run version:bump <X.Y.Z>
   npm run version:check
   ```
   Confirm `package.json`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, and `src/constants.ts` all report `<X.Y.Z>`.

2. **Run full verification suite**
   ```bash
   npm run check:ipc && npm run version:check && npm run lint && npm run check:tests && npm test && npm run build && (cd src-tauri && cargo clippy --all-targets -- -D warnings && cargo test)
   ```

3. **Commit, tag, and push**
   ```bash
   git add -A
   git commit -m "Release v<X.Y.Z>"
   git tag v<X.Y.Z>
   git push origin main --tags
   ```

4. **Draft structured release notes from commit history**
   Gather commits since the previous tag:
   ```bash
   git log <prev-tag>..v<X.Y.Z> --oneline --no-merges
   ```
   Group notes cleanly under:
   - **Highlights / New Features**
   - **Bug Fixes & Reliability**
   - **Performance & Maintenance** (if applicable)
   - **Downloads** (Windows portable `.exe`; Linux `.AppImage`, `.deb`, `.rpm`; `SHA256SUMS.txt`)

5. **Populate GitHub release notes**
   Once the GitHub Actions release workflow has created the `v<X.Y.Z>` release (check with `gh release view v<X.Y.Z>`), update its body:
   ```bash
   gh release edit v<X.Y.Z> --notes "<structured notes>"
   ```
