#!/usr/bin/env node
/**
 * Prints a compact, token-efficient map of the repository with line counts and 1-line module summaries.
 * Run with: npm run map
 */
import fs from "node:fs";
import path from "node:path";

const ROOT = process.cwd();

function walk(dir, exts, out = []) {
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) walk(full, exts, out);
    else if (exts.some((ext) => full.endsWith(ext))) out.push(full);
  }
  return out.sort();
}

function extractSummary(src) {
  const lines = src.split("\n").slice(0, 6);
  for (const raw of lines) {
    const line = raw.trim();
    if (line.startsWith("//!")) {
      const text = line.replace(/^\/\/!\s*/, "").trim();
      if (text) return text;
    }
    if (line.startsWith("/**")) {
      const text = line
        .replace(/^\/\*\*\s*/, "")
        .replace(/\*\/\s*$/, "")
        .trim();
      if (text) return text;
    }
  }
  return "";
}

function printSection(title, files) {
  console.log(`\n## ${title}`);
  let totalLines = 0;
  for (const file of files) {
    const rel = path.relative(ROOT, file);
    const src = fs.readFileSync(file, "utf8");
    const lines = src.split("\n").length;
    totalLines += lines;
    const summary = extractSummary(src);
    const pad = String(lines).padStart(4, " ");
    console.log(`  ${pad}  ${rel}${summary ? ` — ${summary}` : ""}`);
  }
  console.log(`  ----  (${files.length} files, ${totalLines} lines)`);
}

console.log("# TailBurrow Repository Map");
printSection("Frontend Core & Hooks (src/)", [
  ...walk(path.join(ROOT, "src"), [".ts", ".tsx"]).filter(
    (f) => !f.includes(`${path.sep}components${path.sep}`),
  ),
]);
printSection(
  "Frontend Components (src/components/)",
  walk(path.join(ROOT, "src", "components"), [".ts", ".tsx"]),
);
printSection("Rust Core (src-tauri/src/)", [
  ...walk(path.join(ROOT, "src-tauri", "src"), [".rs"]).filter(
    (f) => !f.includes(`${path.sep}commands${path.sep}`),
  ),
]);
printSection(
  "Rust IPC Commands (src-tauri/src/commands/)",
  walk(path.join(ROOT, "src-tauri", "src", "commands"), [".rs"]),
);
printSection("Scripts & Docs", [
  ...walk(path.join(ROOT, "scripts"), [".mjs", ".js"]),
  ...walk(path.join(ROOT, "docs"), [".md"]),
]);
