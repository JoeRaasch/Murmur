// Writes docs/USER_GUIDE.md from the in-app Help and Privacy pages
// (src/pages/help/content.tsx), so people and their coding agents can read
// how Murmur works without running it. The app's Help stays the source:
// change a topic there, then run `npm run user-guide`. `--check` only
// compares, and fails when the file is out of date (npm test runs it).

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { isValidElement } from "react";
import { build } from "rolldown";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const out = join(root, "docs", "USER_GUIDE.md");
const check = process.argv.includes("--check");

// The guide shows the default shortcuts; the app shows each person's own.
const context = {
  talk: ["Ctrl", "Win"],
  pasteLast: ["Alt", "Shift", "Z"],
  cloud: "the cloud model",
  command: ["Ctrl", "Win", "Alt"],
};

// Bundle content.tsx (TSX) into a module Node can import; React and the icons stay external.
const cache = join(root, "node_modules", ".cache", "murmur-user-guide");
mkdirSync(cache, { recursive: true });
await build({
  input: join(root, "src", "pages", "help", "content.tsx"),
  external: [/^react($|\/)/, "lucide-react"],
  platform: "node",
  logLevel: "silent",
  output: { dir: cache, format: "esm", entryFileNames: "content.mjs" },
});
const { helpSections, privacySections } = await import(`${pathToFileURL(join(cache, "content.mjs")).href}?t=${Date.now()}`);

const keys = (k) => `**${k.join(" + ")}**`;

/** Markdown for a piece of Help text: bold, code, keys and the small Say/Where/Path helpers. */
function md(node) {
  if (node === null || node === undefined || typeof node === "boolean") return "";
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (Array.isArray(node)) return node.map(md).join("");
  if (!isValidElement(node)) return "";
  const { type, props } = node;
  if (Array.isArray(props.keys)) return keys(props.keys);
  if (typeof type === "function") return md(type(props));
  const inner = md(props.children);
  if (type === "b" || type === "strong") return inner.trim() ? `**${inner}**` : inner;
  if (type === "code" || type === "kbd") return `\`${inner}\``;
  if (props.className === "help-where") return `*${inner}*`;
  return inner;
}

const cell = (node) => md(node).replace(/\|/g, "\\|").replace(/\n+/g, " ");

function block(b) {
  switch (b.kind) {
    case "p":
      return md(b.body);
    case "note":
      return `> ${md(b.body)}`;
    case "steps":
      return b.items.map((item, i) => `${i + 1}. ${md(item)}`).join("\n");
    case "list":
      return b.items.map((item) => `- ${md(item)}`).join("\n");
    case "keys":
      return b.rows.map((r) => `- ${keys(r.keys)}: ${md(r.text)}`).join("\n");
    case "table": {
      const head = b.head ?? ["", ""];
      return [`| ${head[0]} | ${head[1]} |`, "|---|---|", ...b.rows.map(([a, c]) => `| ${cell(a)} | ${cell(c)} |`)].join("\n");
    }
  }
  return "";
}

function book(title, sections) {
  const parts = [`# ${title}`];
  for (const s of sections) {
    parts.push(`## ${s.title}${s.soon ? " (coming soon)" : ""}`);
    for (const t of s.topics) {
      parts.push(`### ${t.title}`);
      for (const b of t.blocks) parts.push(block(b));
    }
  }
  return parts.join("\n\n");
}

const text = `<!-- Generated from src/pages/help/content.tsx by \`npm run user-guide\`. Don't edit by hand. -->

# Murmur user guide

This is the same text as Murmur's Help and Privacy pages, in one file. It describes the default
shortcuts (hold **Ctrl + Win** to dictate); if someone changed theirs, Murmur's own Help shows
theirs. Where it says "the cloud model", that's whichever of Claude, ChatGPT or Gemini they
picked in Settings → Cloud AI.

${book("Help", helpSections(context))}

${book("Privacy", privacySections(context))}
`
  // "the cloud model" stands in for a name; capitalise it where a name would start a line or sentence.
  .replace(/(^|^- \*\*|^\| |[.!?] )the cloud model/gm, "$1The cloud model")
  .replace(/[ \t]+\n/g, "\n")
  .replace(/\n{3,}/g, "\n\n");

if (check) {
  let current = "";
  try {
    current = readFileSync(out, "utf8").replace(/\r\n/g, "\n");
  } catch {}
  if (current !== text) {
    console.error("docs/USER_GUIDE.md is out of date with the in-app Help. Run: npm run user-guide");
    process.exit(1);
  }
} else {
  writeFileSync(out, text);
  console.log(`wrote ${out}`);
}
