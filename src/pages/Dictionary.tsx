import { AnimatePresence, motion } from "motion/react";
import { ArrowRight, Plus, Sparkles, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Segmented } from "../components/controls";
import type { Rule, Settings } from "../lib/api";
import { reveal } from "../lib/reveal";

export type DictionaryTab = "words" | "replacements" | "snippets";
type Tab = DictionaryTab;

const spring = { type: "spring", stiffness: 520, damping: 34 } as const;

const sameText = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();

function Words({ words, onChange }: { words: string[]; onChange: (words: string[]) => void }) {
  const [draft, setDraft] = useState("");

  const add = () => {
    const parts = draft
      .split(",")
      .map((w) => w.trim())
      .filter((w) => w && !words.some((x) => sameText(x, w)));
    if (parts.length) onChange([...parts.reverse(), ...words]);
    setDraft("");
  };

  return (
    <>
      <p className="subtitle">
        Names, products and jargon you use often. Murmur hands them to the speech model so they're more likely to come out
        spelled your way.
      </p>
      <div className="add-row">
        <input
          className="input"
          placeholder="Add a word or name — separate several with commas"
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && add()}
        />
        <button className="btn btn-primary" onClick={add} disabled={!draft.trim()}>
          <Plus size={16} /> Add
        </button>
      </div>

      {words.length === 0 && (
        <div className="card empty">
          <div className="empty-title">Your dictionary is empty</div>
          <div style={{ marginTop: 6 }}>Good first entries: people you email often, your company, product names and acronyms.</div>
        </div>
      )}

      <motion.div className="chips" layout>
        <AnimatePresence initial={false}>
          {words.map((w) => (
            <motion.span
              key={w}
              layout
              className="word"
              data-jump={`words:${w}`}
              initial={{ opacity: 0, scale: 0.85 }}
              animate={{ opacity: 1, scale: 1 }}
              exit={{ opacity: 0, scale: 0.85, transition: { duration: 0.14 } }}
              transition={spring}
            >
              {w}
              <button className="icon-btn" aria-label={`Remove ${w}`} onClick={() => onChange(words.filter((x) => x !== w))}>
                <X size={13} />
              </button>
            </motion.span>
          ))}
        </AnimatePresence>
      </motion.div>
    </>
  );
}

/** Replacements and snippets: the same pairs, worded for what each is for. */
function Rules({
  rules,
  onChange,
  kind,
}: {
  rules: Rule[];
  onChange: (rules: Rule[]) => void;
  kind: "replacements" | "snippets";
}) {
  const snippets = kind === "snippets";
  const [heard, setHeard] = useState("");
  const [write, setWrite] = useState("");
  // The rule being edited, by what it matches. Not by position: the list can
  // change underneath (a row deleted, a suggestion added) while editing.
  const [editing, setEditing] = useState<string | null>(null);
  const isEdited = (r: Rule) => editing !== null && r.heard === editing;
  const clash = rules.some((r) => !isEdited(r) && sameText(r.heard, heard));
  // A one-word trigger like "address" would fire in ordinary speech.
  const shortTrigger = snippets && heard.trim() !== "" && heard.trim().split(/\s+/).length < 2;
  const ready = heard.trim() && write.trim() && !clash;

  const reset = () => {
    setHeard("");
    setWrite("");
    setEditing(null);
  };
  const save = () => {
    if (!ready) return;
    const rule = { heard: heard.trim(), write: snippets ? write.replace(/\s+$/, "") : write.trim() };
    // If the rule was deleted meanwhile, saving adds it back rather than overwriting another.
    const stillThere = rules.some(isEdited);
    onChange(stillThere ? rules.map((r) => (isEdited(r) ? rule : r)) : [rule, ...rules]);
    reset();
  };
  const edit = (r: Rule) => {
    setEditing(r.heard);
    setHeard(r.heard);
    setWrite(r.write);
  };

  return (
    <>
      <p className="subtitle">
        {snippets
          ? "Say a trigger phrase and Murmur types the saved text: an address, a sign-off, a link. Pick a phrase you wouldn't say otherwise, like \"insert my address\". Works in dictation, not in meetings."
          : "Fixes for mistakes the speech model keeps making. When it writes the left side, Murmur always writes the right side instead, in dictation and meeting transcripts. Short ones without numbers are also given to the cloud model as spelling hints when polish is on."}
      </p>
      <div className="card rule-form" data-kind={kind}>
        <input
          className="input"
          placeholder={snippets ? 'Trigger, e.g. "insert my address"' : 'Heard, e.g. "git hub"'}
          value={heard}
          spellCheck={false}
          onChange={(e) => setHeard(e.target.value)}
          onKeyDown={(e) => !snippets && e.key === "Enter" && save()}
        />
        <ArrowRight size={16} className="rule-arrow" />
        {snippets ? (
          <textarea className="input rule-text" placeholder="The text to type" rows={3} value={write} onChange={(e) => setWrite(e.target.value)} />
        ) : (
          <input
            className="input"
            placeholder='Write, e.g. "GitHub"'
            value={write}
            spellCheck={false}
            onChange={(e) => setWrite(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && save()}
          />
        )}
        <div className="row-stack">
          {editing !== null && (
            <button className="btn" onClick={reset}>
              Cancel
            </button>
          )}
          <button className="btn btn-primary" onClick={save} disabled={!ready}>
            {editing === null ? (
              <>
                <Plus size={16} /> Add
              </>
            ) : (
              "Save"
            )}
          </button>
        </div>
        {clash && <div className="row-hint rule-note">There's already one for "{heard.trim()}".</div>}
        {!clash && shortTrigger && (
          <div className="row-hint rule-note">One word fires whenever you say it. Two or three words you'd only say on purpose work best.</div>
        )}
      </div>

      {rules.length === 0 ? (
        <div className="card empty">
          <div className="empty-title">{snippets ? "No snippets yet" : "No replacements yet"}</div>
          <div style={{ marginTop: 6 }}>
            {snippets
              ? "Good first ones: your address, your email signature, a meeting link you share often."
              : 'Add one whenever a name comes out wrong, or select the word in your history on Home and choose "Always write as…".'}
          </div>
        </div>
      ) : (
        <div className="card">
          <AnimatePresence initial={false}>
            {rules.map((r) => (
              <motion.div
                key={r.heard}
                className="row rule-row"
                data-jump={`${kind}:${r.heard}`}
                initial={{ opacity: 0, height: 0 }}
                animate={{ opacity: 1, height: "auto" }}
                exit={{ opacity: 0, height: 0, transition: { duration: 0.14 } }}
                transition={spring}
              >
                <button className="rule-pair" data-editing={isEdited(r)} onClick={() => edit(r)} title="Edit">
                  <span className="rule-heard">{r.heard}</span>
                  <ArrowRight size={14} className="rule-arrow" />
                  <span className="rule-write">{r.write}</span>
                </button>
                <button className="icon-btn" aria-label={`Remove ${r.heard}`} onClick={() => onChange(rules.filter((x) => x !== r))}>
                  <X size={14} />
                </button>
              </motion.div>
            ))}
          </AnimatePresence>
        </div>
      )}
    </>
  );
}

/** Corrections noticed after pastes, waiting for an answer. */
export function Suggestions({ pending, onAnswer }: { pending: Rule[]; onAnswer: (rule: Rule, add: boolean) => void }) {
  return (
    <AnimatePresence initial={false}>
      {pending.length > 0 && (
        <motion.div
          className="card suggestions"
          initial={{ opacity: 0, height: 0 }}
          animate={{ opacity: 1, height: "auto" }}
          exit={{ opacity: 0, height: 0 }}
          transition={spring}
        >
          {pending.map((r) => (
            <div key={`${r.heard}→${r.write}`} className="row">
              <span className="call-icon">
                <Sparkles size={15} />
              </span>
              <div className="row-main">
                <div className="row-label">
                  Always write <strong>{r.write}</strong> instead of <strong>{r.heard}</strong>?
                </div>
                <div className="row-hint">You corrected this after Murmur typed it.</div>
              </div>
              <div className="row-stack">
                <button className="btn" onClick={() => onAnswer(r, false)}>
                  No thanks
                </button>
                <button className="btn btn-primary" onClick={() => onAnswer(r, true)}>
                  Add
                </button>
              </div>
            </div>
          ))}
        </motion.div>
      )}
    </AnimatePresence>
  );
}

export function Dictionary({
  settings,
  onChange,
  pending,
  onAnswer,
  jump,
}: {
  settings: Settings;
  onChange: (s: Settings) => void;
  pending: Rule[];
  onAnswer: (rule: Rule, add: boolean) => void;
  /** An entry chosen in search: its tab opens and it lights up. `key` is the word, or what a rule matches. */
  jump?: { tab: DictionaryTab; key: string; seq: number } | null;
}) {
  const [tab, setTab] = useState<Tab>(jump?.tab ?? "words");
  const root = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!jump) return;
    setTab(jump.tab);
    const want = `${jump.tab}:${jump.key}`;
    return reveal(() => [...(root.current?.querySelectorAll<HTMLElement>("[data-jump]") ?? [])].find((el) => el.dataset.jump === want) ?? null);
  }, [jump]);
  const counts = { words: settings.dictionary.length, replacements: settings.replacements.length, snippets: settings.snippets.length };
  const noun = { words: ["word", "words"], replacements: ["replacement", "replacements"], snippets: ["snippet", "snippets"] }[tab];

  return (
    <div className="page-inner" ref={root}>
      <div className="eyebrow tabular">
        {counts[tab]} {counts[tab] === 1 ? noun[0] : noun[1]}
      </div>
      <div className="title-row">
        <h1 className="title">Dictionary</h1>
        <Segmented<Tab>
          value={tab}
          onChange={setTab}
          options={[
            { value: "words", label: "Words" },
            { value: "replacements", label: "Replacements" },
            { value: "snippets", label: "Snippets" },
          ]}
        />
      </div>

      <Suggestions pending={pending} onAnswer={onAnswer} />

      {tab === "words" && <Words words={settings.dictionary} onChange={(dictionary) => onChange({ ...settings, dictionary })} />}
      {tab === "replacements" && (
        <Rules kind="replacements" rules={settings.replacements} onChange={(replacements) => onChange({ ...settings, replacements })} />
      )}
      {tab === "snippets" && <Rules kind="snippets" rules={settings.snippets} onChange={(snippets) => onChange({ ...settings, snippets })} />}
    </div>
  );
}
