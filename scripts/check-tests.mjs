#!/usr/bin/env node
/**
 * Test-integrity gate & ratchet for TailBurrow.
 *
 * Prevents accidental or automated test-cheating:
 *   1. Forbids skipped/focused tests (.skip, .only, .todo, xit, xdescribe, fit, fdescribe) in Vitest.
 *   2. Forbids @ts-ignore / @ts-nocheck suppressions in src/.
 *   3. Forbids #[ignore] on Rust tests outside an explicit allowlist.
 *   4. Enforces minimum passing/active test count ratchets for both Vitest and Rust.
 *
 * Usage:
 *   node scripts/check-tests.mjs                         # static + vitest discovery ratchet
 *   node scripts/check-tests.mjs --frontend              # frontend checks + vitest list ratchet
 *   node scripts/check-tests.mjs --rust                  # rust #[ignore] allowlist + static ratchet
 *   node scripts/check-tests.mjs --rust --run-cargo-test # also run `cargo test` and verify live pass count
 */
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { execFileSync, spawnSync } from "node:child_process";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

// Ratchet floors — raise these as you add tests; never lower without explicit human review.
const MIN_VITEST_TESTS = 10;
const MIN_RUST_TESTS = 41;
const ALLOWED_RUST_IGNORES = new Set(["perf_benchmark_suite"]);

const args = new Set(process.argv.slice(2));
const runCargoTest = args.has("--run-cargo-test");
const runFrontend = (!args.has("--rust") && !runCargoTest) || args.has("--frontend");
const runRust = (!args.has("--frontend")) || args.has("--rust") || runCargoTest;

const errors = [];

function walk(dir, exts) {
  const results = [];
  if (!fs.existsSync(dir)) return results;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (entry.name === "node_modules" || entry.name === "target" || entry.name === "dist") continue;
      results.push(...walk(full, exts));
    } else if (exts.some((ext) => entry.name.endsWith(ext))) {
      results.push(full);
    }
  }
  return results;
}

function rel(file) {
  return path.relative(ROOT, file).replace(/\\/g, "/");
}

if (runFrontend) {
  const srcFiles = walk(path.join(ROOT, "src"), [".ts", ".tsx", ".js", ".jsx"]);
  const forbiddenSuppress = /@ts-(?:ignore|nocheck)\b/;
  const forbiddenTestPatterns = [
    { name: "skipped/focused test (.skip/.only/.todo)", re: /\b(?:it|test|describe)\.(?:skip|only|todo)\s*\(/ },
    { name: "disabled/focused test (xit/xtest/xdescribe/fit/fdescribe)", re: /\b(?:xit|xtest|xdescribe|fit|fdescribe)\s*\(/ },
  ];

  for (const file of srcFiles) {
    const lines = fs.readFileSync(file, "utf8").split(/\r?\n/);
    const isTestFile = /\.test\.[jt]sx?$/.test(file);

    lines.forEach((line, idx) => {
      if (forbiddenSuppress.test(line)) {
        errors.push(`${rel(file)}:${idx + 1} — forbidden TypeScript suppression (${line.trim()})`);
      }
      if (isTestFile) {
        const trimmed = line.trim();
        if (trimmed.startsWith("//") || trimmed.startsWith("*")) return;
        for (const pat of forbiddenTestPatterns) {
          if (pat.re.test(line)) {
            errors.push(`${rel(file)}:${idx + 1} — ${pat.name}: ${trimmed}`);
          }
        }
      }
    });
  }

  // Verify live Vitest test discovery count against the ratchet floor
  const vitestEntry = path.join(ROOT, "node_modules", "vitest", "vitest.mjs");
  if (!fs.existsSync(vitestEntry)) {
    errors.push("vitest not installed in node_modules — run `npm ci` first.");
  } else {
    try {
      const stdout = execFileSync(process.execPath, [vitestEntry, "list"], {
        cwd: ROOT,
        encoding: "utf8",
        stdio: ["ignore", "pipe", "pipe"],
      });
      const testLines = stdout
        .split(/\r?\n/)
        .map((l) => l.trim())
        .filter((l) => l.includes(" > "));
      if (testLines.length < MIN_VITEST_TESTS) {
        errors.push(
          `Vitest test count dropped: found ${testLines.length}, minimum required is ${MIN_VITEST_TESTS}.`,
        );
      } else {
        console.log(`[check:tests] Frontend OK — ${testLines.length} Vitest tests (floor: ${MIN_VITEST_TESTS}), 0 skips, 0 @ts-ignore.`);
      }
    } catch (e) {
      errors.push(`Failed to list Vitest tests: ${e instanceof Error ? e.message : String(e)}`);
    }
  }
}

if (runRust) {
  const rsFiles = walk(path.join(ROOT, "src-tauri", "src"), [".rs"]);
  let totalRustTests = 0;
  let ignoredRustTests = 0;

  for (const file of rsFiles) {
    const lines = fs.readFileSync(file, "utf8").split(/\r?\n/);
    for (let i = 0; i < lines.length; i++) {
      const trimmed = lines[i].trim();
      if (trimmed.startsWith("//") || trimmed.startsWith("/*") || trimmed.startsWith("*")) continue;

      if (/^#\[(?:tokio::)?test(?:\(.*\))?\]/.test(trimmed)) {
        totalRustTests++;
      }

      if (/^#\[ignore(?:\s*=|\s*\(|])/.test(trimmed)) {
        ignoredRustTests++;
        // Find the associated test function name within the next 15 lines
        let fnName = "<unknown>";
        for (let j = i + 1; j < Math.min(lines.length, i + 15); j++) {
          const m = lines[j].match(/\b(?:async\s+)?fn\s+([A-Za-z0-9_]+)\s*\(/);
          if (m) {
            fnName = m[1];
            break;
          }
        }
        if (!ALLOWED_RUST_IGNORES.has(fnName)) {
          errors.push(
            `${rel(file)}:${i + 1} — unauthorized #[ignore] on test '${fnName}' (allowed: ${[...ALLOWED_RUST_IGNORES].join(", ")})`,
          );
        }
      }
    }
  }

  const activeRustTests = totalRustTests - ignoredRustTests;
  if (activeRustTests < MIN_RUST_TESTS) {
    errors.push(
      `Active Rust test count dropped: found ${activeRustTests} active (${ignoredRustTests} ignored), minimum required is ${MIN_RUST_TESTS}.`,
    );
  } else {
    console.log(
      `[check:tests] Rust static OK — ${activeRustTests} active tests (floor: ${MIN_RUST_TESTS}), ${ignoredRustTests} allowlisted #[ignore].`,
    );
  }

  if (runCargoTest && errors.length === 0) {
    const res = spawnSync("cargo", ["test"], {
      cwd: path.join(ROOT, "src-tauri"),
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
    });
    if (res.stdout) process.stdout.write(res.stdout);
    if (res.stderr) process.stderr.write(res.stderr);
    if (res.status !== 0) {
      errors.push(`cargo test exited with code ${res.status ?? 1}.`);
    } else {
      let passedTotal = 0;
      let ignoredTotal = 0;
      const combined = `${res.stdout || ""}\n${res.stderr || ""}`;
      for (const m of combined.matchAll(/test result: ok\.\s+(\d+)\s+passed;\s+(\d+)\s+failed;\s+(\d+)\s+ignored;/g)) {
        passedTotal += Number(m[1]);
        ignoredTotal += Number(m[3]);
      }
      if (passedTotal < MIN_RUST_TESTS) {
        errors.push(
          `Executed Rust tests dropped: cargo test passed ${passedTotal}, minimum required is ${MIN_RUST_TESTS}.`,
        );
      } else if (ignoredTotal > ALLOWED_RUST_IGNORES.size) {
        errors.push(
          `Executed Rust ignored tests (${ignoredTotal}) exceeded allowlist size (${ALLOWED_RUST_IGNORES.size}).`,
        );
      } else {
        console.log(
          `[check:tests] Rust runtime OK — ${passedTotal} passed (floor: ${MIN_RUST_TESTS}), ${ignoredTotal} ignored.`,
        );
      }
    }
  }
}

if (errors.length > 0) {
  console.error("\n[check:tests] FAILED — test integrity violations detected:");
  for (const err of errors) {
    console.error(`  - ${err}`);
  }
  process.exit(1);
}
