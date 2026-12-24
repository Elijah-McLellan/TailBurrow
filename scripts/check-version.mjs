#!/usr/bin/env node
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

function readText(rel) {
  return fs.readFileSync(path.join(root, rel), "utf8");
}

function readJson(rel) {
  return JSON.parse(readText(rel));
}

const pkg = readJson("package.json");
const lock = readJson("package-lock.json");
const tauriConf = readJson("src-tauri/tauri.conf.json");

const cargoToml = readText("src-tauri/Cargo.toml");
const cargoMatch = cargoToml.match(/^version\s*=\s*"([^"]+)"/m);
const cargoVersion = cargoMatch ? cargoMatch[1] : null;

const constantsTs = readText("src/constants.ts");
const constantsMatch = constantsTs.match(/APP_VERSION\s*=\s*"([^"]+)"/);
const constantsVersion = constantsMatch ? constantsMatch[1] : null;

const versions = {
  "package.json": pkg.version,
  "package-lock.json (version)": lock.version,
  'package-lock.json (packages[""])': lock.packages?.[""]?.version,
  "src/constants.ts": constantsVersion,
  "src-tauri/Cargo.toml": cargoVersion,
  "src-tauri/tauri.conf.json": tauriConf.version,
};

const semverRe = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/;
let failed = false;

for (const [file, ver] of Object.entries(versions)) {
  if (!ver || !semverRe.test(ver)) {
    console.error(`[version:check] Invalid or missing version in ${file}: ${ver}`);
    failed = true;
  }
}

const unique = new Set(Object.values(versions));
if (unique.size !== 1) {
  console.error("[version:check] Version mismatch detected across project files:");
  for (const [file, ver] of Object.entries(versions)) {
    console.error(`  - ${file}: ${ver}`);
  }
  failed = true;
}

// Optional check against a release tag (e.g. EXPECTED_TAG=v0.5.0)
if (process.env.EXPECTED_TAG) {
  const tagVer = process.env.EXPECTED_TAG.replace(/^v/i, "");
  if (tagVer !== pkg.version) {
    console.error(
      `[version:check] Git tag ${process.env.EXPECTED_TAG} does not match package.json version ${pkg.version}`,
    );
    failed = true;
  }
}

// Guard against hardcoded TailBurrow/X.Y.Z User-Agent strings in Rust source
function walkRustFiles(dir, acc = []) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) walkRustFiles(full, acc);
    else if (entry.name.endsWith(".rs")) acc.push(full);
  }
  return acc;
}

const hardcodedUaRe = /TailBurrow\/\d+\.\d+\.\d+/;
for (const rsFile of walkRustFiles(path.join(root, "src-tauri/src"))) {
  const rel = path.relative(root, rsFile);
  const lines = fs.readFileSync(rsFile, "utf8").split(/\r?\n/);
  lines.forEach((line, idx) => {
    if (hardcodedUaRe.test(line)) {
      console.error(
        `[version:check] Hardcoded User-Agent version in ${rel}:${idx + 1}: use env!("CARGO_PKG_VERSION") instead.`,
      );
      failed = true;
    }
  });
}

if (failed) {
  process.exit(1);
}

console.log(`[version:check] OK — all files aligned at v${pkg.version} and no hardcoded User-Agent versions found.`);
