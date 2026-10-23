// Rebuilds the generated lists in THIRD_PARTY_NOTICES.md: the Rust crates
// compiled into murmur.exe (`cargo tree`, normal dependencies, Windows x64)
// and the npm packages bundled into the frontend (package-lock entries that
// aren't dev-only). Everything outside the generated markers is written by
// hand. Run it after changing dependencies:  node scripts/third-party-notices.mjs
// (needs cargo on PATH).

import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const file = join(root, "THIRD_PARTY_NOTICES.md");
const START = "<!-- generated:start -->";
const END = "<!-- generated:end -->";

/** The licence Murmur takes a package under: MIT where offered, else the first permissive choice. */
function elect(expr) {
  const e = expr.replace(/\s*\/\s*/g, " OR ").trim();
  if (/\bAND\b/.test(e)) return e.replace(/^\((.*)\)$/, "$1");
  const options = e.replace(/[()]/g, "").split(/\s+OR\s+/);
  for (const pick of ["MIT", "Apache-2.0", "BSD-3-Clause", "ISC", "Zlib"]) if (options.includes(pick)) return pick;
  return options[0];
}

const tree = execFileSync(
  "cargo",
  ["tree", "-e", "normal", "--target", "x86_64-pc-windows-msvc", "--prefix", "none", "-f", "{p}|{l}"],
  { cwd: join(root, "src-tauri"), encoding: "utf8" },
);
const crates = new Map();
for (const line of tree.split(/\r?\n/)) {
  const m = line.replace(/ \((\*|proc-macro)\)/g, "").match(/^(\S+) v(\S+)(?: \([^)]*\))?\|(.*)$/);
  if (!m || m[1] === "murmur") continue;
  crates.set(`${m[1]} ${m[2]}`, elect(m[3] || "UNKNOWN"));
}

const lock = JSON.parse(readFileSync(join(root, "package-lock.json"), "utf8"));
const npm = new Map();
for (const [path, p] of Object.entries(lock.packages)) {
  if (!path || p.dev || p.devOptional) continue;
  npm.set(`${path.replace(/^.*node_modules\//, "")} ${p.version}`, elect(p.license || "UNKNOWN"));
}

function groups(map) {
  const by = new Map();
  for (const [name, lic] of map) by.set(lic, [...(by.get(lic) ?? []), name]);
  return [...by.entries()]
    .sort((a, b) => b[1].length - a[1].length || a[0].localeCompare(b[0]))
    .map(([lic, names]) => `**${lic}** (${names.length}): ${names.sort().join(", ")}.`)
    .join("\n\n");
}

const body = [
  `### Rust crates compiled into murmur.exe (${crates.size})`,
  "",
  "Where a crate offers a choice of licences, Murmur uses it under the one shown. Each crate's copyright notice is in its source on [crates.io](https://crates.io/).",
  "",
  groups(crates),
  "",
  `### npm packages bundled into the interface (${npm.size})`,
  "",
  groups(npm),
].join("\n");

const text = readFileSync(file, "utf8");
const a = text.indexOf(START);
const b = text.indexOf(END);
if (a < 0 || b < a) throw new Error(`THIRD_PARTY_NOTICES.md is missing the ${START} / ${END} markers.`);
const next = `${text.slice(0, a + START.length)}\n${body}\n${text.slice(b)}`;
if (next.includes("UNKNOWN")) console.warn("Some packages have no licence field; check them by hand.");
writeFileSync(file, next);
console.log(`THIRD_PARTY_NOTICES.md: ${crates.size} crates, ${npm.size} npm packages.`);
