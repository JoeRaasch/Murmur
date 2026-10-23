// Matching and ranking for the search in the sidebar (Ctrl+K). Settings, Help, the Dictionary
// and page names are searched here, on the page; meetings and history go to the backend's
// full-text search. Pure functions, unit-tested in globalSearch.test.ts (no runtime imports,
// so Node can load the file directly).

/** Words of a query, lowercase, no repeats, at most 8 (the backend's limit too). */
export function queryWords(query: string): string[] {
  const out: string[] = [];
  for (const word of query.toLowerCase().split(/\s+/)) {
    if (word && !out.includes(word)) out.push(word);
    if (out.length === 8) break;
  }
  return out;
}

/** Some text to search, and how much a match in it counts (a title more than a hint). */
export interface Field {
  text: string;
  weight: number;
}

const WORD_CHAR = /[\p{L}\p{N}]/u;

const isLoneLatin = (word: string) => /^[a-z0-9]$/.test(word);

/** The words worth marking in results: a lone letter or digit would light up everywhere. */
export function highlightWords(words: string[]): string[] {
  const longer = words.filter((w) => !isLoneLatin(w));
  return longer.length ? longer : words;
}

/** Where `word` starts a word in `hay` (both lowercase), else where it appears at all, else -1. */
function find(hay: string, word: string): { at: number; start: boolean } | null {
  let first = -1;
  for (let at = hay.indexOf(word); at !== -1; at = hay.indexOf(word, at + 1)) {
    if (at === 0 || !WORD_CHAR.test(hay[at - 1])) return { at, start: true };
    if (first === -1) first = at;
  }
  return first === -1 ? null : { at: first, start: false };
}

/**
 * How well the fields match: null unless every word is in at least one field (words may be
 * spread over fields: "polish local" finds "Polish runs on" with "local" in its hint).
 * Each word counts its best field's weight, full for the start of a word, half inside one.
 * The first field is the title: the whole query as the title adds 3, as its start 1.5.
 */
export function matchScore(fields: Field[], words: string[]): number | null {
  if (words.length === 0) return null;
  const lower = fields.map((f) => ({ text: f.text.toLowerCase(), weight: f.weight }));
  let score = 0;
  for (const word of words) {
    let best = 0;
    for (const f of lower) {
      const hit = find(f.text, word);
      // A lone letter or digit ("ctrl k") only counts as the start of a word, or it matches nearly everything.
      if (hit && (hit.start || !isLoneLatin(word))) best = Math.max(best, f.weight * (hit.start ? 1 : 0.5));
    }
    if (best === 0) return null;
    score += best;
  }
  const title = lower[0]?.text.trim() ?? "";
  const phrase = words.join(" ");
  if (title === phrase) score += 3;
  else if (title.startsWith(phrase)) score += 1.5;
  return score;
}

/** The items that match, best first; equal scores keep their original order. */
export function rank<T>(items: readonly T[], fields: (item: T) => Field[], words: string[]): T[] {
  if (words.length === 0) return [];
  const scored: { item: T; score: number; i: number }[] = [];
  items.forEach((item, i) => {
    const score = matchScore(fields(item), words);
    if (score !== null) scored.push({ item, score, i });
  });
  return scored.sort((a, b) => b.score - a.score || a.i - b.i).map((s) => s.item);
}

/**
 * A piece of `text` around the first word found, at most about `max` characters, with "…" where
 * it was cut. Without a match, the start of the text. Whitespace runs become one space.
 * Cuts by character (code point), never inside a surrogate pair.
 */
export function excerpt(text: string, words: string[], max = 110): string {
  const chars = [...text.replace(/\s+/g, " ").trim()];
  if (chars.length <= max) return chars.join("");
  const lower = chars.map((c) => c.toLowerCase());
  let at = -1;
  for (const word of words) {
    const w = [...word];
    for (let i = 0; i + w.length <= lower.length; i++) {
      if (w.every((c, j) => lower[i + j] === c)) {
        if (at === -1 || i < at) at = i;
        break;
      }
    }
  }
  // Start a little before the match, at a word boundary when one is close.
  let start = at <= 0 ? 0 : Math.max(0, at - Math.floor(max / 4));
  if (start > 0) {
    const space = chars.lastIndexOf(" ", start + 12);
    if (space > start - 12 && space < at) start = space + 1;
  }
  const end = Math.min(chars.length, start + max);
  return (start > 0 ? "…" : "") + chars.slice(start, end).join("").trim() + (end < chars.length ? "…" : "");
}

/** How many of a group to show before "Show all". */
export const GROUP_PREVIEW = 4;

/** The first `GROUP_PREVIEW` items, or all when the group is expanded or only one more is hidden. */
export function visibleItems<T>(items: readonly T[], expanded: boolean): { shown: readonly T[]; hidden: number } {
  if (expanded || items.length <= GROUP_PREVIEW + 1) return { shown: items, hidden: 0 };
  return { shown: items.slice(0, GROUP_PREVIEW), hidden: items.length - GROUP_PREVIEW };
}

/** The next selectable index for ↑/↓, wrapping around; -1 when there's nothing. */
export function moveSelection(current: number, count: number, step: 1 | -1): number {
  if (count === 0) return -1;
  if (current < 0) return step === 1 ? 0 : count - 1;
  return (current + step + count) % count;
}
