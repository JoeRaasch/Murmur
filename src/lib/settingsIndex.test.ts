// Keeps the search index and the Settings page in step: every Row on the page names a row
// in settingsIndex.ts, and every row there is on the page. Run with `npm test`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { SETTING_ROWS, SETTINGS_SECTIONS } from "./settingsIndex.ts";

const page = readFileSync(new URL("../pages/Settings.tsx", import.meta.url), "utf8");

/** Every `<Row id="…">` and `<RevealRow id="…">` on the page (the id comes first, by convention). */
const rowIds = [...page.matchAll(/<(?:Row|RevealRow)\s+id="([^"]+)"/g)].map((m) => m[1]);

test("every Row on the Settings page has an id", () => {
  // Not counting RevealRow's own `<Row {...row} />`.
  const all = [...page.matchAll(/<(Row|RevealRow)\b(?!\s*\{\.\.\.)/g)].length;
  assert.equal(rowIds.length, all, "a <Row> or <RevealRow> without id=\"…\" as its first prop isn't searchable");
});

test("every Row on the page is in the search index", () => {
  const indexed = new Set(SETTING_ROWS.map((r) => r.key));
  for (const id of rowIds) assert.ok(indexed.has(id), `${id} is on the Settings page but not in settingsIndex.ts`);
});

test("every row in the index is on the page, once", () => {
  for (const r of SETTING_ROWS) {
    const n = rowIds.filter((id) => id === r.key).length;
    assert.equal(n, 1, `${r.key} ("${r.label}") is in settingsIndex.ts but on the Settings page ${n} times`);
  }
});

test("every section is on the page", () => {
  const sections = [...page.matchAll(/<(?:SectionTitle|Disclosure)\s+id="([^"]+)"/g)].map((m) => m[1]);
  assert.deepEqual(sections, SETTINGS_SECTIONS.map((s) => s.id), "section titles on the page, in order");
});

test("ids are unique, rows have labels and hints, and `under` points at a real row", () => {
  const keys = SETTING_ROWS.map((r) => r.key);
  assert.equal(new Set(keys).size, keys.length);
  for (const r of SETTING_ROWS) {
    assert.ok(r.label.trim(), r.key);
    assert.ok(r.hint.trim(), r.key);
    if (r.under) assert.ok(keys.includes(r.under), `${r.key} is under ${r.under}, which isn't a row`);
    if (r.under) assert.ok(r.when, `${r.key} can be hidden, so it needs "when"`);
  }
});
