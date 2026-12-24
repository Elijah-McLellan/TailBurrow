#!/usr/bin/env node
import fs from "node:fs";
import path from "node:path";
import { execSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const arg = process.argv[2];

if (!arg) {
  console.error("Usage: npm run version:bump -- <X.Y.Z | patch | minor | major>");
  process.exit(1);
}

const pkgPath = path.join(root, "package.json");
const pkg = JSON.parse(fs.readFileSync(pkgPath, "utf8"));
const [curMaj, curMin, curPat] = pkg.version.split(".").map((n) => Number.parseInt(n, 10));

let nextVersion = arg.replace(/^v/i, "");
if (arg === "patch") nextVersion = `${curMaj}.${curMin}.${curPat + 1}`;
else if (arg === "minor") nextVersion = `${curMaj}.${curMin + 1}.0`;
else if (arg === "major") nextVersion = `${curMaj + 1}.0.0`;

if (!/^\d+\.\d+\.\d+$/.test(nextVersion)) {
  console.error(`Invalid target version "${arg}". Expected X.Y.Z, patch, minor, or major.`);
  process.exit(1);
}

// 1. package.json
pkg.version = nextVersion;
fs.writeFileSync(pkgPath, `${JSON.stringify(pkg, null, 2)}\n`);

// 2. package-lock.json
const lockPath = path.join(root, "package-lock.json");
if (fs.existsSync(lockPath)) {
  const lock = JSON.parse(fs.readFileSync(lockPath, "utf8"));
  lock.version = nextVersion;
  if (lock.packages?.[""]) lock.packages[""].version = nextVersion;
  fs.writeFileSync(lockPath, `${JSON.stringify(lock, null, 2)}\n`);
}

// 3. src/constants.ts
const constantsPath = path.join(root, "src/constants.ts");
const constantsSrc = fs.readFileSync(constantsPath, "utf8");
fs.writeFileSync(
  constantsPath,
  constantsSrc.replace(/APP_VERSION\s*=\s*"[^"]+"/, `APP_VERSION = "${nextVersion}"`),
);

// 4. src-tauri/Cargo.toml
const cargoPath = path.join(root, "src-tauri/Cargo.toml");
const cargoSrc = fs.readFileSync(cargoPath, "utf8");
fs.writeFileSync(
  cargoPath,
  cargoSrc.replace(/^version\s*=\s*"[^"]+"/m, `version = "${nextVersion}"`),
);

// 5. src-tauri/tauri.conf.json
const tauriConfPath = path.join(root, "src-tauri/tauri.conf.json");
const tauriConf = JSON.parse(fs.readFileSync(tauriConfPath, "utf8"));
tauriConf.version = nextVersion;
fs.writeFileSync(tauriConfPath, `${JSON.stringify(tauriConf, null, 2)}\n`);

// 6. Refresh Cargo.lock package entry without touching dependency versions
try {
  execSync("cargo update --workspace --offline", {
    cwd: path.join(root, "src-tauri"),
    stdio: "ignore",
  });
} catch {
  // Cargo.lock will refresh automatically on next cargo build/test
}

execSync("node scripts/check-version.mjs", { cwd: root, stdio: "inherit" });
console.log(`Bumped TailBurrow to v${nextVersion}`);
