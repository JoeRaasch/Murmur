// Run with `npm test` (Node's own test runner; Node 24 runs TypeScript directly).
import assert from "node:assert/strict";
import { test } from "node:test";
import { excerpt, highlightWords, matchScore, moveSelection, queryWords, rank, visibleItems, type Field } from "./globalSearch.ts";

const row = (label: string, hint = ""): Field[] => [
  { text: label, weight: 4 },
  { text: hint, weight: 1 },
];

test("query words: lowercase, no repeats, at most 8", () => {
  assert.deepEqual(queryWords("  Paste  LAST paste "), ["paste", "last"]);
  assert.deepEqual(queryWords(""), []);
  assert.deepEqual(queryWords("a b c d e f g h i j"), ["a", "b", "c", "d", "e", "f", "g", "h"]);
  assert.deepEqual(queryWords("会議 メモ"), ["会議", "メモ"]);
});

test("every word must match somewhere", () => {
  assert.equal(matchScore(row("Polish", "Removes filler words"), ["polish", "filler"]) !== null, true);
  assert.equal(matchScore(row("Polish", "Removes filler words"), ["polish", "zebra"]), null);
  assert.equal(matchScore(row("Polish"), []), null);
});

test("a label match beats a hint match", () => {
  const label = matchScore(row("Sounds", "A soft chime"), ["sound"])!;
  const hint = matchScore(row("Restore clipboard", "No sound at all"), ["sound"])!;
  assert.ok(label > hint);
});

test("the start of a word beats the middle of one", () => {
  const start = matchScore(row("Translation"), ["trans"])!;
  const middle = matchScore(row("Speech server", "Untranslated"), ["trans"])!;
  assert.ok(start > middle);
  assert.ok(matchScore(row("whisper-server"), ["server"])! > matchScore(row("observer"), ["server"])!);
});

test("the whole query as the title ranks first", () => {
  const ranked = rank(
    [
      { label: "Translator model", hint: "" },
      { label: "Translate to English", hint: "" },
      { label: "Translation", hint: "" },
    ],
    (r) => row(r.label, r.hint),
    queryWords("translation"),
  );
  assert.equal(ranked[0].label, "Translation");
});

test("ranking keeps the original order on a tie and drops non-matches", () => {
  const items = ["Notes", "Notes model", "Sounds", "Notes"];
  const ranked = rank(items, (t) => [{ text: t, weight: 1 }], ["model"]);
  assert.deepEqual(ranked, ["Notes model"]);
  const tie = rank(["b note", "a note"], (t) => [{ text: t, weight: 1 }], ["note"]);
  assert.deepEqual(tie, ["b note", "a note"]);
  assert.deepEqual(rank(items, (t) => [{ text: t, weight: 1 }], []), []);
});

test("matching ignores case and works without word breaks (Japanese)", () => {
  assert.notEqual(matchScore(row("API KEY"), ["api", "key"]), null);
  assert.notEqual(matchScore(row("会議のメモ"), ["メモ"]), null);
});

test("excerpt: short text as is, long text around the match", () => {
  assert.equal(excerpt("Short  text\nhere", ["text"]), "Short text here");
  const long = `${"lorem ipsum ".repeat(20)}the budget for next year ${"dolor sit ".repeat(20)}`;
  const cut = excerpt(long, ["budget"], 60);
  assert.ok(cut.startsWith("…"));
  assert.ok(cut.endsWith("…"));
  assert.ok(cut.includes("budget"));
  assert.ok([...cut].length <= 62);
  assert.ok(excerpt(long, ["nothing"], 40).startsWith("lorem"));
});

test("excerpt never splits an emoji", () => {
  const text = `${"😀".repeat(80)} budget ${"😀".repeat(80)}`;
  const cut = excerpt(text, ["budget"], 30);
  assert.ok(cut.includes("budget"));
  assert.ok(!/[\uD800-\uDBFF](?![\uDC00-\uDFFF])/.test(cut), "no lone high surrogate");
});

test("groups show four, or all of five", () => {
  assert.deepEqual(visibleItems([1, 2, 3, 4, 5], false), { shown: [1, 2, 3, 4, 5], hidden: 0 });
  assert.deepEqual(visibleItems([1, 2, 3, 4, 5, 6], false), { shown: [1, 2, 3, 4], hidden: 2 });
  assert.deepEqual(visibleItems([1, 2, 3, 4, 5, 6], true).hidden, 0);
});

test("arrow keys wrap around", () => {
  assert.equal(moveSelection(-1, 3, 1), 0);
  assert.equal(moveSelection(-1, 3, -1), 2);
  assert.equal(moveSelection(2, 3, 1), 0);
  assert.equal(moveSelection(0, 3, -1), 2);
  assert.equal(moveSelection(0, 0, 1), -1);
});

test("a lone letter only matches the start of a word, and isn't highlighted", () => {
  assert.equal(matchScore(row("Speaking"), ["k"]), null);
  assert.notEqual(matchScore(row("Ctrl K opens search"), ["ctrl", "k"]), null);
  assert.notEqual(matchScore(row("会議"), ["会"]), null);
  assert.deepEqual(highlightWords(["ctrl", "k"]), ["ctrl"]);
  assert.deepEqual(highlightWords(["k"]), ["k"]);
});
