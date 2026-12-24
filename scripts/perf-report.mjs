#!/usr/bin/env node
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { execSync } from "node:child_process";
import { performance } from "node:perf_hooks";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const outPath = path.join(root, "perf-report.md");

function runRustBench() {
  console.log("[perf] Running Rust 30,000-post release benchmark suite...");
  const stdout = execSync(
    "cargo test --release perf_benchmark_suite -- --ignored --nocapture",
    {
      cwd: path.join(root, "src-tauri"),
      encoding: "utf8",
      stdio: ["ignore", "pipe", "inherit"],
    },
  );
  const line = stdout
    .split(/\r?\n/)
    .find((l) => l.trim().startsWith("PERF_JSON:"));
  if (!line) {
    throw new Error("Rust benchmark did not emit PERF_JSON output.");
  }
  return JSON.parse(line.trim().slice("PERF_JSON:".length));
}

function runFrontendBench() {
  console.log("[perf] Running frontend 30,000-item DTO mapping & filter benchmark...");
  const count = 30_000;
  const sampleDtos = Array.from({ length: count }, (_, i) => ({
    item_id: i + 1,
    source: "e621",
    source_id: String(100_000 + i),
    remote_url: `https://static1.e621.net/data/${i}.png`,
    file_abs: `/tmp/media/item_${i}.png`,
    file_rel: `media/item_${i}.png`,
    thumb_abs: `/tmp/.cache/thumbs/hash_${i}.jpg`,
    media_url: null,
    ext: i % 7 === 0 ? "webm" : "png",
    sources: [
      `https://twitter.com/artist_${i % 50}/status/${i}`,
      `https://www.furaffinity.net/view/${i}`,
    ],
    rating: i % 4 === 0 ? "e" : "s",
    fav_count: (i * 7) % 500,
    score_total: (i * 13) % 300,
    timestamp: "2026-01-01T00:00:00Z",
    added_at: "2026-01-01T00:00:00Z",
    tags_general: ["anthro", "solo", `tag_${i % 100}`],
    tags_artist: [`artist_${i % 80}`],
    tags_copyright: [],
    tags_character: [],
    tags_species: ["fox"],
    tags_meta: ["hi_res"],
    tags_lore: [],
  }));

  const t0 = performance.now();
  const mapped = sampleDtos.map((r) => ({
    item_id: r.item_id,
    source: r.source,
    source_id: r.source_id,
    url: r.file_abs,
    thumbUrl: r.thumb_abs,
    ext: r.ext,
    tags: [
      ...r.tags_general,
      ...r.tags_artist,
      ...r.tags_copyright,
      ...r.tags_character,
      ...r.tags_species,
      ...r.tags_meta,
      ...r.tags_lore,
    ],
    artist: r.tags_artist,
    sources: r.sources,
    score: { total: r.score_total },
  }));
  const mapMs = performance.now() - t0;

  // Pool filter benchmark over 2,500 comic pools
  const pools = Array.from({ length: 2500 }, (_, i) => ({
    pool_id: i + 1,
    name: `Comic Series Volume ${i + 1}`,
    bookmarked: i % 9 === 0,
  }));
  const t1 = performance.now();
  let hits = 0;
  for (let iter = 0; iter < 50; iter++) {
    hits += pools.filter((p) => p.bookmarked && p.name.toLowerCase().includes("series")).length;
  }
  const poolFilterMs = (performance.now() - t1) / 50;

  return {
    frontend_map_30k_ms: Math.round(mapMs * 100) / 100,
    frontend_pool_filter_2500_ms: Math.round(poolFilterMs * 1000) / 1000,
    mapped_count: mapped.length,
    pool_hits: hits,
  };
}

function evaluate(value, good, warn, higherIsBetter = false) {
  if (higherIsBetter) {
    if (value >= good) return "PASS";
    if (value >= warn) return "WARN";
    return "FAIL";
  }
  if (value <= good) return "PASS";
  if (value <= warn) return "WARN";
  return "FAIL";
}

const pkg = JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8"));
const rust = runRustBench();
const fe = runFrontendBench();

const rows = [
  {
    name: "Seed 30,000-item SQLite DB + 90k tag links",
    value: `${rust.seed_30k_db_ms} ms`,
    budget: "<= 4,000 ms",
    status: evaluate(rust.seed_30k_db_ms, 4000, 8000),
  },
  {
    name: "Library page query (100 rows / 30k items)",
    value: `${rust.list_items_page100_ms} ms`,
    budget: "<= 25 ms",
    status: evaluate(rust.list_items_page100_ms, 25, 75),
  },
  {
    name: "Rich search (`score:>50 ~fox ~wolf artist:...` / 30k)",
    value: `${rust.rich_search_30k_ms} ms`,
    budget: "<= 150 ms",
    status: evaluate(rust.rich_search_30k_ms, 150, 400),
  },
  {
    name: "Deterministic random shuffle (5 pages × 100 / 30k)",
    value: `${rust.random_shuffle_5pages_ms} ms`,
    budget: "<= 250 ms",
    status: evaluate(rust.random_shuffle_5pages_ms, 250, 600),
  },
  {
    name: "Library Detailed Stats (cold / 30k items)",
    value: `${rust.detailed_stats_cold_ms} ms`,
    budget: "<= 1,200 ms",
    status: evaluate(rust.detailed_stats_cold_ms, 1200, 2500),
  },
  {
    name: "Library Detailed Stats (SQLite `stats_cache` hit)",
    value: `${rust.detailed_stats_db_cache_ms} ms`,
    budget: "<= 10 ms",
    status: evaluate(rust.detailed_stats_db_cache_ms, 10, 30),
  },
  {
    name: "Library Health Check (30k rows + PRAGMA integrity_check)",
    value: `${rust.health_check_30k_ms} ms`,
    budget: "<= 1,500 ms",
    status: evaluate(rust.health_check_30k_ms, 1500, 3000),
  },
  {
    name: `Parallel thumbnail generation (${rust.thumb_workers} workers, 1200×900 PNG)`,
    value: `${rust.parallel_thumbs_per_sec} img/s`,
    budget: ">= 15 img/s",
    status: evaluate(rust.parallel_thumbs_per_sec, 15, 8, true),
  },
  {
    name: "Local MediaServer HTTP Range streaming (8 MB)",
    value: `${rust.media_server_range_mb_per_sec} MB/s`,
    budget: ">= 200 MB/s",
    status: evaluate(rust.media_server_range_mb_per_sec, 200, 80, true),
  },
  {
    name: "Frontend DTO mapping (30,000 items)",
    value: `${fe.frontend_map_30k_ms} ms`,
    budget: "<= 150 ms",
    status: evaluate(fe.frontend_map_30k_ms, 150, 400),
  },
  {
    name: "Frontend bookmarked comic filter (2,500 pools)",
    value: `${fe.frontend_pool_filter_2500_ms} ms`,
    budget: "<= 5 ms",
    status: evaluate(fe.frontend_pool_filter_2500_ms, 5, 15),
  },
];

const md = [
  `# TailBurrow Performance Report (v${pkg.version})`,
  "",
  `- **Generated:** ${new Date().toISOString()}`,
  `- **Platform:** ${os.platform()} ${os.release()} (${os.arch()})`,
  `- **CPU:** ${os.cpus()[0]?.model || "Unknown"} (${os.cpus().length} threads)`,
  `- **Memory:** ${(os.totalmem() / (1024 ** 3)).toFixed(1)} GB`,
  `- **Node.js:** ${process.version}`,
  "",
  "| Benchmark | Result | Budget | Status |",
  "| :--- | ---: | ---: | :---: |",
  ...rows.map((r) => `| ${r.name} | **${r.value}** | ${r.budget} | ${r.status} |`),
  "",
  "## Raw JSON",
  "```json",
  JSON.stringify({ rust, frontend: fe }, null, 2),
  "```",
  "",
].join("\n");

fs.writeFileSync(outPath, md, "utf8");
console.log("\n" + md);
console.log(`[perf] Report written to ${outPath}`);

const failed = rows.filter((r) => r.status === "FAIL");
if (failed.length > 0) {
  console.error(`[perf] ${failed.length} benchmark(s) exceeded failure budget.`);
  process.exit(1);
}
