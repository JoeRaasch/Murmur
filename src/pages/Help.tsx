import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { Info, Search, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { Keys, Segmented } from "../components/controls";
import type { Settings } from "../lib/api";
import { cloudName } from "../lib/cloud";
import { hotkeyLabels, sameHotkey } from "../lib/hotkey";
import { reveal } from "../lib/reveal";
import { blockText, helpSections, privacySections, type Block, type HelpContext, type Section } from "./help/content";
import { ReportCard } from "../components/ReportCard";
import "../styles/help.css";

export type HelpTab = "help" | "privacy";
type Tab = HelpTab;

const spring = { type: "spring", stiffness: 520, damping: 40 } as const;

const anchor = (id: string) => `help-${id}`;

/** Lowercase words of a search, so "Paste  Last" finds "paste last dictation". */
const words = (query: string) => query.toLowerCase().split(/\s+/).filter(Boolean);

/** A section with only the topics every search word appears in (anywhere in the topic or its section's title). */
function filter(sections: Section[], haystacks: Map<string, string>, terms: string[]): Section[] {
  if (terms.length === 0) return sections;
  return sections
    .map((s) => ({ ...s, topics: s.topics.filter((t) => terms.every((w) => haystacks.get(`${s.id}/${t.id}`)!.includes(w))) }))
    .filter((s) => s.topics.length > 0);
}

/** The user's own shortcuts and cloud model, which the guide shows. */
export function helpContext(settings: Settings): HelpContext {
  const paste = settings.pasteLastHotkey;
  // Paste-last with the dictation shortcut's keys is off (see Settings).
  const pasteOn = paste.length > 0 && !sameHotkey(paste, settings.hotkey);
  return {
    talk: hotkeyLabels(settings.hotkey),
    pasteLast: pasteOn ? hotkeyLabels(paste) : null,
    cloud: cloudName(settings),
    command: hotkeyLabels(settings.commandHotkey),
  };
}

/** Search text per topic, "section/topic" → lowercase text. */
function haystacksOf(sections: Section[]) {
  const map = new Map<string, string>();
  for (const s of sections)
    for (const t of s.topics) map.set(`${s.id}/${t.id}`, [s.title, t.title, ...t.blocks.map(blockText)].join(" ").toLowerCase());
  return map;
}

function BlockView({ block }: { block: Block }) {
  switch (block.kind) {
    case "p":
      return <p className="help-p">{block.body}</p>;
    case "steps":
      return (
        <ol className="help-steps">
          {block.items.map((item, i) => (
            <li key={i}>{item}</li>
          ))}
        </ol>
      );
    case "list":
      return (
        <ul className="help-list">
          {block.items.map((item, i) => (
            <li key={i}>{item}</li>
          ))}
        </ul>
      );
    case "keys":
      return (
        <div className="help-keys">
          {block.rows.map((r, i) => (
            <div key={i} className="help-key-row">
              <Keys keys={r.keys} />
              <span>{r.text}</span>
            </div>
          ))}
        </div>
      );
    case "table":
      return (
        <div className="help-table" role="table">
          {block.head && (
            <div className="help-table-row help-table-head" role="row">
              <span role="columnheader">{block.head[0]}</span>
              <span role="columnheader">{block.head[1]}</span>
            </div>
          )}
          {block.rows.map(([a, b], i) => (
            <div key={i} className="help-table-row" role="row">
              <span role="cell">{a}</span>
              <span role="cell">{b}</span>
            </div>
          ))}
        </div>
      );
    case "note":
      return (
        <div className="help-note">
          <Info size={15} />
          <span>{block.body}</span>
        </div>
      );
  }
}

function SectionView({ section }: { section: Section }) {
  const Icon = section.icon;
  return (
    <section id={anchor(section.id)} className="help-section">
      <h2 className="help-section-title">
        <span className="help-section-icon">
          <Icon size={15} strokeWidth={2} />
        </span>
        {section.title}
        {section.soon && <span className="tag">Coming soon</span>}
      </h2>
      <div className="card help-card">
        {section.topics.map((t) => (
          <article key={t.id} className="help-topic" data-help-topic={`${section.id}/${t.id}`}>
            <h3 className="help-topic-title">{t.title}</h3>
            {t.blocks.map((b, i) => (
              <BlockView key={i} block={b} />
            ))}
          </article>
        ))}
      </div>
    </section>
  );
}

/** Plain-language guides for every part of Murmur, and exactly what it sends over the network. */
export function Help({
  settings,
  jump: goTo,
}: {
  settings: Settings;
  /** A topic chosen in search: open its tab, scroll to it and light it up. */
  jump?: { tab: HelpTab; section: string; topic: string; seq: number } | null;
}) {
  const [tab, setTab] = useState<Tab>(goTo?.tab ?? "help");
  const [query, setQuery] = useState("");
  const [active, setActive] = useState<string | null>(null);
  const root = useRef<HTMLDivElement>(null);
  const reduceMotion = useReducedMotion();

  const ctx = useMemo(() => helpContext(settings), [settings]);

  const books = useMemo(() => {
    const help = helpSections(ctx);
    const privacy = privacySections(ctx);
    return { help: { sections: help, text: haystacksOf(help) }, privacy: { sections: privacy, text: haystacksOf(privacy) } };
  }, [ctx]);

  const terms = useMemo(() => words(query), [query]);
  const shown = useMemo(() => filter(books[tab].sections, books[tab].text, terms), [books, tab, terms]);
  const other: Tab = tab === "help" ? "privacy" : "help";
  const otherMatches = useMemo(
    () => (terms.length ? filter(books[other].sections, books[other].text, terms).reduce((n, s) => n + s.topics.length, 0) : 0),
    [books, other, terms],
  );
  const matches = shown.reduce((n, s) => n + s.topics.length, 0);

  const scroller = () => root.current?.closest<HTMLElement>(".page") ?? null;

  // The index follows the section at the top of the page.
  useEffect(() => {
    const page = scroller();
    if (!page) return;
    let frame = 0;
    const update = () => {
      frame = 0;
      const line = page.getBoundingClientRect().top + 96;
      let current = shown[0]?.id ?? null;
      for (const s of shown) {
        const el = document.getElementById(anchor(s.id));
        if (el && el.getBoundingClientRect().top <= line) current = s.id;
      }
      // Short last sections can never reach the top: at the bottom, the last one is current.
      if (page.scrollTop > 0 && page.scrollTop + page.clientHeight >= page.scrollHeight - 4) current = shown.at(-1)?.id ?? current;
      setActive(current);
    };
    const onScroll = () => {
      if (!frame) frame = requestAnimationFrame(update);
    };
    update();
    page.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      page.removeEventListener("scroll", onScroll);
      cancelAnimationFrame(frame);
    };
  }, [shown]);

  const jump = (id: string) => {
    setActive(id);
    document.getElementById(anchor(id))?.scrollIntoView({ behavior: reduceMotion ? "auto" : "smooth", block: "start" });
  };

  const switchTab = (next: Tab) => {
    setTab(next);
    scroller()?.scrollTo({ top: 0 });
  };

  // A topic chosen in search. The page's own search is cleared so the topic is there to land on.
  useEffect(() => {
    if (!goTo) return;
    setTab(goTo.tab);
    setQuery("");
    if (!goTo.topic) return void scroller()?.scrollTo({ top: 0 });
    const key = `${goTo.section}/${goTo.topic}`;
    return reveal(() => root.current?.querySelector<HTMLElement>(`[data-help-topic="${CSS.escape(key)}"]`) ?? null, { block: "start" });
  }, [goTo]);

  return (
    <div className="page-inner help" ref={root}>
      <div className="eyebrow">{tab === "help" ? "Guides and answers" : "What leaves this PC, and when"}</div>
      <div className="title-row">
        <h1 className="title">{tab === "help" ? "Help" : "Privacy"}</h1>
        <Segmented<Tab>
          value={tab}
          onChange={switchTab}
          options={[
            { value: "help", label: "Help" },
            { value: "privacy", label: "Privacy" },
          ]}
        />
      </div>

      <div className="help-search">
        <Search size={15} className="help-search-icon" />
        <input
          className="input"
          type="search"
          placeholder={tab === "help" ? "Search help, e.g. \"scratch that\" or \"speaker\"" : "Search privacy, e.g. \"API key\""}
          aria-label="Search"
          spellCheck={false}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => e.key === "Escape" && query && (e.stopPropagation(), setQuery(""))}
        />
        <AnimatePresence>
          {query && (
            <motion.button
              className="icon-btn help-search-clear"
              aria-label="Clear search"
              onClick={() => setQuery("")}
              initial={{ opacity: 0, scale: 0.8 }}
              animate={{ opacity: 1, scale: 1 }}
              exit={{ opacity: 0, scale: 0.8 }}
              transition={{ duration: 0.12 }}
            >
              <X size={14} />
            </motion.button>
          )}
        </AnimatePresence>
      </div>
      <AnimatePresence initial={false}>
        {terms.length > 0 && (
          <motion.div
            className="help-results tabular"
            initial={{ opacity: 0, height: 0 }}
            animate={{ opacity: 1, height: "auto" }}
            exit={{ opacity: 0, height: 0 }}
            transition={spring}
          >
            {matches === 1 ? "1 topic" : `${matches} topics`}
            {otherMatches > 0 && (
              <>
                {" · "}
                <button className="help-link" onClick={() => switchTab(other)}>
                  {otherMatches} in {other === "help" ? "Help" : "Privacy"}
                </button>
              </>
            )}
          </motion.div>
        )}
      </AnimatePresence>

      <div className="help-layout">
        <nav className="help-index" aria-label="Sections">
          {shown.map((s) => (
            <button key={s.id} className="help-index-item" data-active={active === s.id} onClick={() => jump(s.id)}>
              {active === s.id && <motion.span layoutId={`help-index-${tab}`} className="help-index-pill" transition={spring} />}
              <s.icon size={14} strokeWidth={active === s.id ? 2.2 : 1.9} />
              <span className="truncate">{s.title}</span>
            </button>
          ))}
        </nav>

        <AnimatePresence mode="wait" initial={false}>
          <motion.div
            key={tab}
            className="help-body"
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, transition: { duration: 0.1 } }}
            transition={{ type: "spring", stiffness: 420, damping: 38 }}
          >
            {shown.length === 0 ? (
              <div className="card empty">
                <div className="empty-title">Nothing matches "{query.trim()}"</div>
                <div style={{ marginTop: 6 }}>Try fewer or simpler words, like "shortcut", "notes" or "cloud".</div>
              </div>
            ) : (
              shown.map((s) => <SectionView key={s.id} section={s} />)
            )}
            {tab === "help" && <ReportCard />}
          </motion.div>
        </AnimatePresence>
      </div>
    </div>
  );
}
