import { AnimatePresence, motion } from "motion/react";
import {
  ArrowRight,
  BookA,
  CircleHelp,
  CornerDownLeft,
  History,
  House,
  LoaderCircle,
  Search,
  Settings as Gear,
  ShieldCheck,
  Users,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent } from "react";
import type { ComponentsStatus, Settings } from "../lib/api";
import { excerpt, highlightWords, moveSelection, queryWords, rank, visibleItems, type Field } from "../lib/globalSearch";
import { library, useDebounced, type HistorySearch, type MeetingFocus, type MeetingSearch } from "../lib/library";
import { clock, meetingDate } from "../lib/meeting";
import { componentRowId, SETTING_ROWS } from "../lib/settingsIndex";
import type { DictionaryTab } from "../pages/Dictionary";
import { helpContext, type HelpTab } from "../pages/Help";
import { blockText, helpSections, privacySections } from "../pages/help/content";
import { Highlight } from "./search";

export type Page = "home" | "dictionary" | "meetings" | "settings" | "help";

/** Where a search result goes. */
export type SearchTarget =
  | { kind: "page"; page: Page; helpTab?: HelpTab }
  | { kind: "setting"; row: string }
  | { kind: "help"; tab: HelpTab; section: string; topic: string }
  | { kind: "dictionary"; tab: DictionaryTab; key: string }
  | { kind: "meeting"; id: number; focus: MeetingFocus }
  | { kind: "history"; query: string; entryId: number };

interface Item {
  key: string;
  title: string;
  /** A line under the title: a hint, a matching transcript line. */
  detail?: string;
  /** Where it is: "Settings · Dictation". */
  where?: string;
  target: SearchTarget;
}

type GroupId = "pages" | "settings" | "dictionary" | "help" | "meetings" | "history";

interface Group {
  id: GroupId;
  label: string;
  icon: LucideIcon;
  items: Item[];
  /** Words to mark in this group (the backend's own for meetings and history). */
  terms: string[];
  /** Still waiting for the backend. */
  pending?: boolean;
  /** More exist than were fetched ("200+"). */
  capped?: boolean;
}

const PAGES: { page: Page; label: string; icon: LucideIcon; keywords: string; helpTab?: HelpTab }[] = [
  { page: "home", label: "Home", icon: House, keywords: "history dictations stats start" },
  { page: "dictionary", label: "Dictionary", icon: BookA, keywords: "words replacements snippets vocabulary" },
  { page: "meetings", label: "Meetings", icon: Users, keywords: "transcripts notes recordings calls" },
  { page: "settings", label: "Settings", icon: Gear, keywords: "preferences options" },
  { page: "help", label: "Help", icon: CircleHelp, keywords: "guide how to faq" },
  { page: "help", label: "Privacy", icon: ShieldCheck, keywords: "data network cloud", helpTab: "privacy" },
];

const ICONS: Record<GroupId, LucideIcon> = {
  pages: ArrowRight,
  settings: Gear,
  dictionary: BookA,
  help: CircleHelp,
  meetings: Users,
  history: History,
};

/** History asks for this many; more than that shows as "200+". */
const HISTORY_LIMIT = 200;

const spring = { type: "spring", stiffness: 560, damping: 40 } as const;

/** Everything searched on this side: settings, components, Help and Privacy topics, the Dictionary. */
function useLocalIndex(settings: Settings, components: ComponentsStatus | null) {
  const help = useMemo(() => {
    const ctx = helpContext(settings);
    const topics = (tab: HelpTab, book: "Help" | "Privacy", sections: ReturnType<typeof helpSections>) =>
      sections.flatMap((s) =>
        s.topics.map((t) => ({ tab, book, section: s, topic: t, body: t.blocks.map(blockText).join(" ") })),
      );
    return [...topics("help", "Help", helpSections(ctx)), ...topics("privacy", "Privacy", privacySections(ctx))];
    // Only what the guide shows (shortcuts, cloud name) matters, not every setting.
  }, [settings.hotkey, settings.pasteLastHotkey, settings.commandHotkey, settings.cloudProvider]);

  const rows = useMemo(() => {
    const extra = (components?.items ?? []).map((c) => ({
      key: componentRowId(c.id),
      label: c.name,
      hint: c.purpose,
      keywords: "component download",
      section: "Components",
      when: undefined as string | undefined,
    }));
    return [
      ...SETTING_ROWS.map((r) => ({ key: r.key, label: r.label, hint: r.hint, keywords: r.keywords ?? "", section: r.section.title, when: r.when })),
      ...extra,
    ];
  }, [components]);

  return { help, rows };
}

/** The search in the sidebar (Ctrl+K): one box over every page, grouped by where things are. */
export function GlobalSearch({
  open,
  settings,
  components,
  onChoose,
  onClose,
}: {
  open: boolean;
  settings: Settings;
  components: ComponentsStatus | null;
  onChoose: (target: SearchTarget) => void;
  onClose: () => void;
}) {
  return (
    <AnimatePresence>
      {open && <Palette key="palette" settings={settings} components={components} onChoose={onChoose} onClose={onClose} />}
    </AnimatePresence>
  );
}

function Palette({
  settings,
  components,
  onChoose,
  onClose,
}: {
  settings: Settings;
  components: ComponentsStatus | null;
  onChoose: (target: SearchTarget) => void;
  onClose: () => void;
}) {
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const [expanded, setExpanded] = useState<Set<GroupId>>(new Set());
  const input = useRef<HTMLInputElement>(null);

  const id = useId();
  const { help, rows } = useLocalIndex(settings, components);

  const words = useMemo(() => queryWords(query), [query]);
  const trimmed = query.trim();

  // Meetings and history come from the backend's full-text index, once typing pauses.
  const settled = useDebounced(trimmed, 140);
  const [meetings, setMeetings] = useState<{ query: string; result: MeetingSearch } | null>(null);
  const [history, setHistory] = useState<{ query: string; result: HistorySearch } | null>(null);
  const [backendError, setBackendError] = useState<string | null>(null);
  useEffect(() => {
    if (!settled) {
      setMeetings(null);
      setHistory(null);
      return;
    }
    let current = true;
    library
      .searchMeetings(settled)
      .then((result) => current && setMeetings({ query: settled, result }))
      .catch((e) => current && setBackendError(String(e)));
    library
      .searchHistory(settled, HISTORY_LIMIT)
      .then((result) => current && setHistory({ query: settled, result }))
      .catch((e) => current && setBackendError(String(e)));
    return () => {
      current = false;
    };
  }, [settled]);

  useEffect(() => {
    setActive(0);
    setExpanded(new Set());
    setBackendError(null);
  }, [trimmed]);

  const groups = useMemo<Group[]>(() => {
    if (!words.length) return [];
    const marks = highlightWords(words);
    const out: Group[] = [];

    const pages = rank(PAGES, (p) => [{ text: p.label, weight: 5 }, { text: p.keywords, weight: 1 }], words);
    out.push({
      id: "pages",
      label: "Go to",
      icon: ICONS.pages,
      terms: marks,
      items: pages.map((p) => ({ key: `page-${p.label}`, title: p.label, target: { kind: "page", page: p.page, helpTab: p.helpTab } })),
    });

    const settingFields = (r: (typeof rows)[number]): Field[] => [
      { text: r.label, weight: 4 },
      { text: r.section, weight: 2 },
      { text: r.keywords, weight: 1.5 },
      { text: r.hint, weight: 1 },
    ];
    out.push({
      id: "settings",
      label: "Settings",
      icon: ICONS.settings,
      terms: marks,
      items: rank(rows, settingFields, words).map((r) => ({
        key: `setting-${r.key}`,
        title: r.label,
        detail: r.when ? `${r.when}. ${r.hint}` : r.hint,
        where: `Settings · ${r.section}`,
        target: { kind: "setting", row: r.key },
      })),
    });

    type DictItem = { tab: DictionaryTab; key: string; title: string; detail?: string; fields: Field[] };
    const dict: DictItem[] = [
      ...settings.dictionary.map((w) => ({ tab: "words" as const, key: w, title: w, fields: [{ text: w, weight: 4 }] })),
      ...settings.replacements.map((r) => ({
        tab: "replacements" as const,
        key: r.heard,
        title: `${r.heard} → ${r.write}`,
        fields: [
          { text: r.heard, weight: 4 },
          { text: r.write, weight: 4 },
        ],
      })),
      ...settings.snippets.map((r) => ({
        tab: "snippets" as const,
        key: r.heard,
        title: r.heard,
        detail: r.write,
        fields: [
          { text: r.heard, weight: 4 },
          { text: r.write, weight: 1 },
        ],
      })),
    ];
    const DICT_TAB = { words: "Words", replacements: "Replacements", snippets: "Snippets" } as const;
    out.push({
      id: "dictionary",
      label: "Dictionary",
      icon: ICONS.dictionary,
      terms: marks,
      items: rank(dict, (d) => d.fields, words).map((d) => ({
        key: `dict-${d.tab}-${d.key}`,
        title: d.title,
        detail: d.detail && excerpt(d.detail, words),
        where: `Dictionary · ${DICT_TAB[d.tab]}`,
        target: { kind: "dictionary", tab: d.tab, key: d.key },
      })),
    });

    out.push({
      id: "help",
      label: "Help",
      icon: ICONS.help,
      terms: marks,
      items: rank(
        help,
        (h) => [
          { text: h.topic.title, weight: 4 },
          { text: h.section.title, weight: 2 },
          { text: h.body, weight: 1 },
        ],
        words,
      ).map((h) => ({
        key: `help-${h.tab}-${h.section.id}-${h.topic.id}`,
        title: h.topic.title,
        detail: excerpt(h.body, words),
        where: `${h.book} · ${h.section.title}`,
        target: { kind: "help", tab: h.tab, section: h.section.id, topic: h.topic.id },
      })),
    });

    const meetingsNow = meetings && meetings.query === settled ? meetings : null;
    const meetingItems: Item[] = (meetingsNow?.result.hits ?? []).map((hit) => {
      const m = hit.matches.find((x) => x.kind !== "title");
      const focus: MeetingFocus =
        m?.kind === "line" && m.lineId !== null ? { query: settled, lineId: m.lineId } : m?.kind === "notes" ? { query: settled, tab: "notes" } : { query: settled };
      const when = m?.kind === "line" ? `${clock(m.startMs ?? 0)} ${m.speaker ? `${m.speaker}: ` : ""}` : m?.kind === "notes" ? "Notes: " : "";
      return {
        key: `meeting-${hit.meeting.id}`,
        title: hit.meeting.title || "Untitled meeting",
        detail: m ? `${when}${m.snippet}` : undefined,
        where: `${meetingDate(hit.meeting.startedAt)} · ${hit.total} ${hit.total === 1 ? "match" : "matches"}`,
        target: { kind: "meeting", id: hit.meeting.id, focus },
      };
    });
    out.push({
      id: "meetings",
      label: "Meetings",
      icon: ICONS.meetings,
      terms: meetingsNow?.result.terms ?? marks,
      items: meetingItems,
      pending: !meetingsNow,
    });

    const historyNow = history && history.query === settled ? history : null;
    const entries = historyNow?.result.entries ?? [];
    out.push({
      id: "history",
      label: "Home · History",
      icon: ICONS.history,
      terms: historyNow?.result.terms ?? marks,
      capped: entries.length >= HISTORY_LIMIT,
      pending: !historyNow,
      items: entries.map((e) => ({
        key: `history-${e.id}`,
        title: excerpt(e.text, historyNow!.result.terms.map((t) => t.toLowerCase()), 120),
        where: [
          new Date(e.createdAt).toLocaleString(undefined, { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" }),
          e.app,
        ]
          .filter(Boolean)
          .join(" · "),
        target: { kind: "history", query: settled, entryId: e.id },
      })),
    });
    return out;
  }, [words, rows, help, settings.dictionary, settings.replacements, settings.snippets, meetings, history, settled]);

  // The rows the arrow keys move through: results, plus "Show all" where a group is cut short.
  type Row = { type: "item"; item: Item; group: Group } | { type: "more"; group: Group; hidden: number };
  const shownGroups = groups.filter((g) => g.items.length > 0);
  const flat: Row[] = [];
  const sections = shownGroups.map((g) => {
    const { shown, hidden } = visibleItems(g.items, expanded.has(g.id) || g.id === "pages");
    const start = flat.length;
    for (const item of shown) flat.push({ type: "item", item, group: g });
    if (hidden) flat.push({ type: "more", group: g, hidden });
    return { group: g, start, end: flat.length };
  });
  const emptyQuery = !words.length;
  const pending = !emptyQuery && (settled !== trimmed || groups.some((g) => g.pending));
  const total = shownGroups.reduce((n, g) => n + g.items.length, 0);
  const current = flat.length ? Math.min(active, flat.length - 1) : -1;

  // Without a query, the pages are listed to jump to.
  const startRows = PAGES.map((p) => ({ page: p }));

  const choose = (row: Row | undefined) => {
    if (!row) return;
    if (row.type === "more") {
      setExpanded((s) => new Set(s).add(row.group.id));
      return;
    }
    onChoose(row.item.target);
  };

  useEffect(() => {
    input.current?.focus();
  }, []);

  // Keep the selected row in view.
  useEffect(() => {
    if (current < 0) return;
    document.getElementById(`${id}-opt-${current}`)?.scrollIntoView({ block: "nearest" });
  }, [current, id]);

  const count = emptyQuery ? startRows.length : flat.length;
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    // Keys typed here are the search's alone (the meeting page's Ctrl+F, Esc in other panels).
    e.stopPropagation();
    if (e.nativeEvent.isComposing) return;
    if (e.key === "Escape") {
      e.preventDefault();
      onClose();
    } else if (e.key === "Tab") {
      // Focus stays in the box; the list is chosen with the arrow keys.
      e.preventDefault();
      input.current?.focus();
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      setActive((a) => moveSelection(Math.min(a, count - 1), count, e.key === "ArrowDown" ? 1 : -1));
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (emptyQuery) {
        const p = PAGES[Math.min(active, PAGES.length - 1)];
        if (p) onChoose({ kind: "page", page: p.page, helpTab: p.helpTab });
      } else choose(flat[current]);
    } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
      e.preventDefault();
      onClose();
    }
  };

  const status = emptyQuery
    ? ""
    : pending && total === 0
      ? "Searching…"
      : total === 0
        ? `Nothing matches ${trimmed}`
        : `${total} ${total === 1 ? "result" : "results"}`;

  return (
    <motion.div
      className="gs-backdrop"
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0, transition: { duration: 0.12 } }}
      transition={{ duration: 0.16 }}
      onMouseDown={(e) => e.target === e.currentTarget && onClose()}
    >
      <motion.div
        className="gs-panel"
        role="dialog"
        aria-modal="true"
        aria-label="Search Murmur"
        initial={{ opacity: 0, y: -10, scale: 0.98 }}
        animate={{ opacity: 1, y: 0, scale: 1 }}
        exit={{ opacity: 0, y: -6, scale: 0.985, transition: { duration: 0.12 } }}
        transition={spring}
        onKeyDown={onKeyDown}
      >
        <div className="gs-input-row">
          <Search size={17} className="gs-input-icon" aria-hidden />
          <input
            ref={input}
            className="gs-input"
            value={query}
            placeholder="Search settings, help, meetings, dictionary and history"
            spellCheck={false}
            role="combobox"
            aria-expanded={count > 0}
            aria-controls={`${id}-list`}
            aria-activedescendant={count > 0 && (emptyQuery || current >= 0) ? `${id}-opt-${emptyQuery ? Math.min(active, count - 1) : current}` : undefined}
            aria-autocomplete="list"
            aria-label="Search everything"
            onChange={(e) => setQuery(e.target.value)}
          />
          <AnimatePresence>
            {pending && (
              <motion.span
                className="gs-spinner"
                initial={{ opacity: 0 }}
                animate={{ opacity: 1, transition: { delay: 0.15 } }}
                exit={{ opacity: 0 }}
                aria-hidden
              >
                <LoaderCircle size={15} />
              </motion.span>
            )}
          </AnimatePresence>
          <kbd className="gs-esc">Esc</kbd>
        </div>

        <div className="gs-list" id={`${id}-list`} role="listbox" aria-label="Results">
          {emptyQuery ? (
            <div role="group" aria-labelledby={`${id}-start`}>
              <div className="gs-group-head" id={`${id}-start`}>
                Go to
              </div>
              {startRows.map(({ page }, i) => (
                <ResultRow
                  key={page.label}
                  id={`${id}-opt-${i}`}
                  selected={i === Math.min(active, count - 1)}
                  icon={page.icon}
                  title={page.label}
                  terms={[]}
                  onHover={() => setActive(i)}
                  onChoose={() => onChoose({ kind: "page", page: page.page, helpTab: page.helpTab })}
                />
              ))}
              <div className="gs-tip">
                Type to search every page: settings, Help and Privacy, your Dictionary, meetings and dictation history.
              </div>
            </div>
          ) : total === 0 && !pending ? (
            <div className="gs-empty">
              <div className="empty-title">Nothing matches “{trimmed}”</div>
              <div style={{ marginTop: 6 }}>
                {backendError ?? "Try fewer or shorter words, like \"shortcut\", \"notes\" or a name from a meeting."}
              </div>
            </div>
          ) : (
            sections.map(({ group, start, end }) => (
              <div key={group.id} role="group" aria-labelledby={`${id}-g-${group.id}`} className="gs-group">
                <div className="gs-group-head" id={`${id}-g-${group.id}`}>
                  {group.label}
                  {group.id !== "pages" && (
                    <span className="gs-group-count tabular">
                      {group.items.length}
                      {group.capped ? "+" : ""}
                    </span>
                  )}
                </div>
                {flat.slice(start, end).map((row, j) => {
                  const i = start + j;
                  return row.type === "item" ? (
                    <ResultRow
                      key={row.item.key}
                      id={`${id}-opt-${i}`}
                      selected={i === current}
                      icon={group.id === "pages" ? (PAGES.find((p) => p.label === row.item.title)?.icon ?? group.icon) : group.icon}
                      title={row.item.title}
                      detail={row.item.detail}
                      where={row.item.where}
                      terms={group.terms}
                      onHover={() => setActive(i)}
                      onChoose={() => choose(row)}
                    />
                  ) : (
                    <div
                      key="more"
                      id={`${id}-opt-${i}`}
                      role="option"
                      aria-selected={i === current}
                      className="gs-more"
                      onMouseMove={() => i !== current && setActive(i)}
                      onMouseDown={(e) => e.preventDefault()}
                      onClick={() => choose(row)}
                    >
                      Show all {group.items.length}
                      {group.capped ? "+" : ""}
                    </div>
                  );
                })}
              </div>
            ))
          )}
        </div>

        <div className="gs-footer">
          <span className="gs-status tabular" aria-live="polite">
            {status}
          </span>
          <span className="gs-keys" aria-hidden>
            <span>
              <kbd>↑</kbd>
              <kbd>↓</kbd> to move
            </span>
            <span>
              <kbd>
                <CornerDownLeft size={11} />
              </kbd>{" "}
              to open
            </span>
            <span>
              <kbd>Esc</kbd> to close
            </span>
          </span>
        </div>
      </motion.div>
    </motion.div>
  );
}

function ResultRow({
  id,
  selected,
  icon: Icon,
  title,
  detail,
  where,
  terms,
  onHover,
  onChoose,
}: {
  id: string;
  selected: boolean;
  icon: LucideIcon;
  title: string;
  detail?: string;
  where?: string;
  terms: string[];
  onHover: () => void;
  onChoose: () => void;
}) {
  return (
    <div
      id={id}
      role="option"
      aria-selected={selected}
      className="gs-item"
      onMouseMove={() => !selected && onHover()}
      // Keep focus in the search box; the click still chooses.
      onMouseDown={(e) => e.preventDefault()}
      onClick={onChoose}
    >
      <span className="gs-item-icon" aria-hidden>
        <Icon size={15} />
      </span>
      <span className="gs-item-main">
        <span className="gs-item-title">
          <Highlight text={title} terms={terms} />
        </span>
        {detail && (
          <span className="gs-item-detail">
            <Highlight text={detail} terms={terms} />
          </span>
        )}
      </span>
      {where && <span className="gs-item-where">{where}</span>}
      <CornerDownLeft size={13} className="gs-item-enter" aria-hidden />
    </div>
  );
}

/** The search box at the top of the sidebar; it opens the search, like Ctrl+K. */
export function SearchTrigger({ onOpen }: { onOpen: () => void }) {
  return (
    <button
      className="gs-trigger"
      onClick={onOpen}
      aria-haspopup="dialog"
      aria-keyshortcuts="Control+K"
      aria-label="Search everything (Ctrl+K)"
    >
      <Search size={14} aria-hidden />
      <span className="gs-trigger-text">Search</span>
      <kbd className="gs-trigger-kbd">Ctrl K</kbd>
    </button>
  );
}
