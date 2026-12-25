#!/usr/bin/env node
/**
 * Verifies frontend <-> Rust Tauri IPC command alignment and checks for oversized source files.
 * Run with: npm run check:ipc
 */
import fs from "node:fs";
import path from "node:path";

const ROOT = process.cwd();
const LIB_RS = path.join(ROOT, "src-tauri", "src", "lib.rs");
const FRONTEND_DIR = path.join(ROOT, "src");
const RUST_SRC_DIR = path.join(ROOT, "src-tauri", "src");
const MAX_PROD_LINES = 950;

function walk(dir, exts, out = []) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) walk(full, exts, out);
    else if (exts.some((ext) => full.endsWith(ext))) out.push(full);
  }
  return out.sort();
}

// 1. Parse registered commands from tauri::generate_handler![...] in src-tauri/src/lib.rs
const libSrc = fs.readFileSync(LIB_RS, "utf8");
const handlerMatch = libSrc.match(/tauri::generate_handler!\s*\[([\s\S]*?)\]/);
if (!handlerMatch) {
  console.error("ERROR: Could not find tauri::generate_handler![...] in src-tauri/src/lib.rs");
  process.exit(1);
}
const registered = new Set();
for (const line of handlerMatch[1].split("\n")) {
  const cleaned = line.replace(/\/\/.*$/, "").trim();
  const m = cleaned.match(/commands::([a-zA-Z0-9_]+)/);
  if (m) registered.add(m[1]);
}

// 2. Scan all frontend invoke("command_name") calls
const frontendFiles = walk(FRONTEND_DIR, [".ts", ".tsx"]);
const invokeUsages = new Map(); // cmd -> [{ file, line }]
const invokeRe = /\binvoke(?:<[\s\S]*?>)?\(\s*["'`]([a-zA-Z0-9_]+)["'`]/g;

for (const file of frontendFiles) {
  if (file.endsWith(".test.ts") || file.endsWith(".test.tsx")) continue;
  const rel = path.relative(ROOT, file);
  const src = fs.readFileSync(file, "utf8");
  let m;
  while ((m = invokeRe.exec(src)) !== null) {
    const cmd = m[1];
    const lineNum = src.slice(0, m.index).split("\n").length;
    if (!invokeUsages.has(cmd)) invokeUsages.set(cmd, []);
    invokeUsages.get(cmd).push(`${rel}:${lineNum}`);
  }
}

// 3. Scan Rust #[tauri::command] definitions
const rustFiles = walk(RUST_SRC_DIR, [".rs"]);
const definedCommands = new Map(); // fn_name -> rel_path
const cmdDefRe = /#\[tauri::command[^\]]*\]\s*(?:#\[[^\]]*\]\s*)*pub(?:\([^)]*\))?\s*(?:async\s+)?fn\s+([a-zA-Z0-9_]+)/g;
for (const file of rustFiles) {
  const rel = path.relative(ROOT, file);
  const src = fs.readFileSync(file, "utf8");
  let m;
  while ((m = cmdDefRe.exec(src)) !== null) {
    definedCommands.set(m[1], rel);
  }
}

let errors = 0;

// Check every frontend invoke target is registered in generate_handler![]
for (const [cmd, locs] of invokeUsages.entries()) {
  if (!registered.has(cmd)) {
    console.error(`ERROR: Frontend invokes unregistered command "${cmd}" at ${locs.join(", ")}`);
    errors++;
  }
}

// Check every registered command actually has a #[tauri::command] definition
for (const cmd of registered) {
  if (!definedCommands.has(cmd)) {
    console.error(`ERROR: lib.rs registers "${cmd}" but no #[tauri::command] fn was found`);
    errors++;
  }
}

// Soft warnings for unregistered #[tauri::command] functions
const unregisteredDefs = [...definedCommands.entries()].filter(([name]) => !registered.has(name));
for (const [name, rel] of unregisteredDefs) {
  console.warn(`WARN: #[tauri::command] fn ${name} in ${rel} is not in generate_handler![]`);
}

// Soft warnings for oversized production source files
const oversized = [];
for (const file of [...frontendFiles, ...rustFiles]) {
  const rel = path.relative(ROOT, file);
  if (rel.endsWith(".test.ts") || rel.endsWith("tests.rs")) continue;
  const lines = fs.readFileSync(file, "utf8").split("\n").length;
  if (lines > MAX_PROD_LINES) oversized.push({ rel, lines });
}
for (const { rel, lines } of oversized) {
  console.warn(`WARN: ${rel} has ${lines} lines (soft limit ${MAX_PROD_LINES} — consider splitting)`);
}

if (errors > 0) {
  console.error(`\nIPC check failed with ${errors} error(s).`);
  process.exit(1);
}

console.log(
  `IPC check passed: ${registered.size} registered Rust commands, ${invokeUsages.size} invoked from frontend, 0 mismatches` +
    (oversized.length > 0 ? `, ${oversized.length} oversized file warning(s)` : "") +
    ".",
);
